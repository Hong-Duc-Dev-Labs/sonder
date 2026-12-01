//! Media routes: validated artwork, lyrics (respecting `lyrics_online`), and lossless audio
//! streaming (byte-exact RFC 9110 Range + `If-Range` for FLAC/WAV, lossless WAV/PCM decode
//! via `sonder-decode` for ALAC/AIFF, structured `415` for DSD, `501` for GDrive).

use std::io::SeekFrom;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::atomic::Ordering;
use std::time::UNIX_EPOCH;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use sonder_decode::{Decoder, SourceFormat};
use sonder_library::{ArtCache, Codec, TrackSource};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use crate::AppState;

static LYRICS_ONLINE: LazyLock<sonder_lyrics::Online> =
    LazyLock::new(|| sonder_lyrics::Online::new(&format!("Sonder/{}", env!("CARGO_PKG_VERSION"))));

const WAV_HEADER_LEN: u64 = 44;

#[derive(Debug, Deserialize)]
pub struct ArtQuery {
    pub size: Option<String>,
}

/// `GET /api/v1/art/{hash}?size=thumb|full`
pub(crate) async fn art(
    State(state): State<AppState>,
    Path(hash): Path<String>,
    Query(q): Query<ArtQuery>,
) -> Response {
    let size_px: u32 = match q.size.as_deref() {
        None | Some("thumb") => 300,
        Some("full") => 1000,
        Some(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "code": "invalid_art_size" })),
            )
                .into_response();
        }
    };

    let cache = ArtCache::new(state.art_dir.clone());
    let Some(path) = cache.validated_thumbnail_path(&hash, size_px) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "code": "invalid_art_hash" })),
        )
            .into_response();
    };

    match tokio::fs::read(&path).await {
        Ok(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/jpeg")
            .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
            .body(Body::from(bytes))
            .unwrap(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "code": "art_not_found" })),
        )
            .into_response(),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsLineDto {
    pub start_ms: u32,
    pub text: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsDto {
    pub source: String,
    pub synced: bool,
    pub instrumental: bool,
    pub lines: Vec<LyricsLineDto>,
}

impl From<sonder_lyrics::Lyrics> for LyricsDto {
    fn from(l: sonder_lyrics::Lyrics) -> Self {
        Self {
            source: l.source,
            synced: l.synced,
            instrumental: l.instrumental,
            lines: l
                .lines
                .into_iter()
                .map(|line| LyricsLineDto {
                    start_ms: line.start_ms,
                    text: line.text,
                })
                .collect(),
        }
    }
}

/// `GET /api/v1/lyrics/{track_id}`
pub(crate) async fn lyrics(State(state): State<AppState>, Path(track_id): Path<i64>) -> Response {
    let lib = state.library.clone();
    let cache_dir = state.lyrics_cache_dir.clone();
    let online = state.lyrics_online.load(Ordering::Relaxed);

    let res = tokio::task::spawn_blocking(
        move || -> Result<LyricsLookup, sonder_library::LibraryError> {
            let track = {
                let lib = lib.lock().unwrap();
                lib.track(track_id)?
            };
            let Some(track) = track else {
                return Ok(LyricsLookup::NotFound);
            };
            if track.source == TrackSource::Gdrive {
                return Ok(LyricsLookup::RemoteUnsupported);
            }

            let embedded = sonder_library::read_file(&track.path)
                .ok()
                .and_then(|m| m.tags.lyrics);
            let local = sonder_lyrics::local(&track.path, embedded.as_deref());
            let query = sonder_lyrics::Query {
                title: track.title,
                artist: track.artist.or(track.album_artist),
                album: Some(track.album).filter(|a| !a.is_empty()),
                duration_ms: track.audio.duration_ms,
            };
            let cache = sonder_lyrics::Cache::new(cache_dir);
            let found = sonder_lyrics::choose(local, || {
                if let Some(cached) = cache.get(&query) {
                    return cached;
                }
                if !online {
                    return None;
                }
                let fetched = LYRICS_ONLINE.find(&query);
                cache.put(&query, fetched.as_ref());
                fetched
            });
            Ok(match found {
                Some(l) => LyricsLookup::Found(LyricsDto::from(l)),
                None => LyricsLookup::NoLyrics,
            })
        },
    )
    .await;

    match res {
        Ok(Ok(LyricsLookup::Found(dto))) => (StatusCode::OK, Json(dto)).into_response(),
        Ok(Ok(LyricsLookup::NoLyrics)) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "code": "lyrics_not_found" })),
        )
            .into_response(),
        Ok(Ok(LyricsLookup::NotFound)) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "code": "track_not_found" })),
        )
            .into_response(),
        Ok(Ok(LyricsLookup::RemoteUnsupported)) => (
            StatusCode::NOT_IMPLEMENTED,
            Json(serde_json::json!({ "code": "remote_source_not_supported_v1" })),
        )
            .into_response(),
        Ok(Err(_)) | Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "code": "lyrics_error" })),
        )
            .into_response(),
    }
}

enum LyricsLookup {
    Found(LyricsDto),
    NoLyrics,
    NotFound,
    RemoteUnsupported,
}

/// `GET /api/v1/stream/{track_id}`
pub(crate) async fn stream(
    State(state): State<AppState>,
    Path(track_id): Path<i64>,
    headers: HeaderMap,
) -> Response {
    let lib = state.library.clone();
    let track = match tokio::task::spawn_blocking(move || lib.lock().unwrap().track(track_id)).await
    {
        Ok(Ok(Some(t))) => t,
        Ok(Ok(None)) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "code": "track_not_found" })),
            )
                .into_response();
        }
        Ok(Err(_)) | Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "code": "library_error" })),
            )
                .into_response();
        }
    };

    if track.source == TrackSource::Gdrive {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(serde_json::json!({ "code": "remote_source_not_supported_v1" })),
        )
            .into_response();
    }

    if track.audio.codec.is_dsd() {
        return (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Json(serde_json::json!({ "code": "dsd_not_supported_v1" })),
        )
            .into_response();
    }

    match track.audio.codec {
        Codec::Flac => stream_native_file(&track.path, "audio/flac", &headers).await,
        Codec::Wav => stream_native_file(&track.path, "audio/wav", &headers).await,
        Codec::Alac | Codec::Aiff => stream_decoded_wav(track.path, &headers).await,
        Codec::Dsf | Codec::Dff => (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Json(serde_json::json!({ "code": "dsd_not_supported_v1" })),
        )
            .into_response(),
    }
}

async fn stream_native_file(
    path: &PathBuf,
    content_type: &'static str,
    headers: &HeaderMap,
) -> Response {
    let mut file = match tokio::fs::File::open(path).await {
        Ok(f) => f,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "code": "file_not_found" })),
            )
                .into_response();
        }
    };
    let meta = match file.metadata().await {
        Ok(m) => m,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "code": "file_metadata_error" })),
            )
                .into_response();
        }
    };
    let total_size = meta.len();
    let etag = compute_etag(&meta);

    let range_header = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let if_range_ok = match headers.get(header::IF_RANGE).and_then(|v| v.to_str().ok()) {
        Some(if_range) => if_range.trim() == etag,
        None => true,
    };

    if let Some(range_str) = range_header
        && if_range_ok
    {
        let Some((start, end)) = parse_byte_range(range_str, total_size) else {
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{total_size}"))
                .body(Body::empty())
                .unwrap();
        };
        if file.seek(SeekFrom::Start(start)).await.is_err() {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "code": "seek_error" })),
            )
                .into_response();
        }
        let len = end - start + 1;
        let stream = ReaderStream::new(file.take(len));
        return Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, content_type)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::ETAG, etag)
            .header(header::CONTENT_LENGTH, len.to_string())
            .header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{total_size}"),
            )
            .body(Body::from_stream(stream))
            .unwrap();
    }

    let stream = ReaderStream::new(file);
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, etag)
        .header(header::CONTENT_LENGTH, total_size.to_string())
        .body(Body::from_stream(stream))
        .unwrap()
}

/// Decodes ALAC or AIFF losslessly via `sonder-decode` and streams a standard PCM WAV.
/// When total frame count is known, also supports byte-exact HTTP Range / `If-Range`.
async fn stream_decoded_wav(path: PathBuf, headers: &HeaderMap) -> Response {
    let meta = match tokio::fs::metadata(&path).await {
        Ok(m) => m,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "code": "file_not_found" })),
            )
                .into_response();
        }
    };
    let etag = compute_etag(&meta);

    let probe_path = path.clone();
    let probe = tokio::task::spawn_blocking(move || {
        let dec = Decoder::open(&probe_path)?;
        Ok::<_, sonder_decode::DecodeError>((dec.format(), dec.total_frames()))
    })
    .await;

    let (format, total_frames) = match probe {
        Ok(Ok(info)) => info,
        _ => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "code": "decode_error" })),
            )
                .into_response();
        }
    };

    let bytes_per_sample = pcm_bytes_per_sample(format.bits);
    let frame_bytes = u64::from(format.channels) * u64::from(bytes_per_sample);
    let total_wav_size = total_frames.and_then(|frames| {
        frames
            .checked_mul(frame_bytes)
            .and_then(|pcm| pcm.checked_add(WAV_HEADER_LEN))
    });

    let range_header = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let if_range_ok = match headers.get(header::IF_RANGE).and_then(|v| v.to_str().ok()) {
        Some(if_range) => if_range.trim() == etag,
        None => true,
    };

    let byte_range = match (range_header, if_range_ok, total_wav_size) {
        (Some(range_str), true, Some(total_size)) => {
            let Some((start, end)) = parse_byte_range(range_str, total_size) else {
                return Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{total_size}"))
                    .body(Body::empty())
                    .unwrap();
            };
            Some((start, end, total_size))
        }
        _ => None,
    };

    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(16);
    let data_bytes_u32 = total_frames
        .and_then(|f| f.checked_mul(frame_bytes))
        .and_then(|n| u32::try_from(n).ok());
    let header_bytes = build_wav_header(format, bytes_per_sample, data_bytes_u32);

    let (start_byte, remaining_bytes) = match byte_range {
        Some((start, end, _)) => (start, Some(end - start + 1)),
        None => (0, total_wav_size),
    };

    tokio::task::spawn_blocking(move || {
        let mut decoder = match Decoder::open(&path) {
            Ok(d) => d,
            Err(e) => {
                let _ = tx.blocking_send(Err(std::io::Error::other(e.to_string())));
                return;
            }
        };

        let mut remaining = remaining_bytes.unwrap_or(u64::MAX);
        let mut skip_pcm_bytes: u64 = 0;

        // Emit header slice if requested range overlaps bytes 0..44.
        if start_byte < WAV_HEADER_LEN {
            let h_start = start_byte as usize;
            let h_end = (WAV_HEADER_LEN - start_byte).min(remaining) as usize + h_start;
            let slice = Bytes::copy_from_slice(&header_bytes[h_start..h_end]);
            remaining -= slice.len() as u64;
            if tx.blocking_send(Ok(slice)).is_err() {
                return;
            }
        } else {
            let pcm_offset = start_byte - WAV_HEADER_LEN;
            let start_frame = pcm_offset / frame_bytes;
            skip_pcm_bytes = pcm_offset % frame_bytes;
            if start_frame > 0 && decoder.seek(start_frame).is_err() {
                let _ = tx.blocking_send(Err(std::io::Error::other("seek failed")));
                return;
            }
        }

        let mut samples = Vec::new();
        let mut pcm_buf = Vec::new();
        while remaining > 0 {
            match decoder.next_i32(&mut samples) {
                Ok(0) => break,
                Ok(_) => {
                    pcm_buf.clear();
                    encode_pcm_i32(&samples, bytes_per_sample, &mut pcm_buf);
                    let mut slice = pcm_buf.as_slice();
                    if skip_pcm_bytes > 0 {
                        let skip = (skip_pcm_bytes as usize).min(slice.len());
                        slice = &slice[skip..];
                        skip_pcm_bytes -= skip as u64;
                    }
                    if slice.is_empty() {
                        continue;
                    }
                    let take = (remaining as usize).min(slice.len());
                    let chunk = Bytes::copy_from_slice(&slice[..take]);
                    remaining -= take as u64;
                    if tx.blocking_send(Ok(chunk)).is_err() {
                        return;
                    }
                }
                Err(e) => {
                    let _ = tx.blocking_send(Err(std::io::Error::other(e.to_string())));
                    return;
                }
            }
        }
    });

    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });

    let mut builder = Response::builder()
        .header(header::CONTENT_TYPE, "audio/wav")
        .header(header::ETAG, etag);

    if let Some((start, end, total_size)) = byte_range {
        let len = end - start + 1;
        builder = builder
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, len.to_string())
            .header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{total_size}"),
            );
    } else {
        builder = builder.status(StatusCode::OK);
        if let Some(total_size) = total_wav_size {
            builder = builder
                .header(header::ACCEPT_RANGES, "bytes")
                .header(header::CONTENT_LENGTH, total_size.to_string());
        } else {
            builder = builder.header(header::ACCEPT_RANGES, "none");
        }
    }

    builder.body(Body::from_stream(stream)).unwrap()
}

fn pcm_bytes_per_sample(bits: u32) -> u16 {
    if bits <= 16 {
        2
    } else if bits <= 24 {
        3
    } else {
        4
    }
}

fn build_wav_header(
    format: SourceFormat,
    bytes_per_sample: u16,
    data_size: Option<u32>,
) -> [u8; 44] {
    let data_bytes = data_size.unwrap_or(0xFFFF_FFFF);
    let riff_size = data_size
        .and_then(|d| d.checked_add(36))
        .unwrap_or(0xFFFF_FFFF);
    let channels = format.channels;
    let sample_rate = format.rate;
    let block_align = channels * bytes_per_sample;
    let byte_rate = sample_rate * u32::from(block_align);
    let bits_per_sample = bytes_per_sample * 8;

    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&riff_size.to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM format tag
    h[22..24].copy_from_slice(&channels.to_le_bytes());
    h[24..28].copy_from_slice(&sample_rate.to_le_bytes());
    h[28..32].copy_from_slice(&byte_rate.to_le_bytes());
    h[32..34].copy_from_slice(&block_align.to_le_bytes());
    h[34..36].copy_from_slice(&bits_per_sample.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    h
}

/// Converts left-justified `i32` samples from `sonder_decode::Decoder::next_i32` into
/// little-endian integer PCM bytes (16-, 24-, or 32-bit).
fn encode_pcm_i32(samples: &[i32], bytes_per_sample: u16, out: &mut Vec<u8>) {
    out.reserve(samples.len() * usize::from(bytes_per_sample));
    match bytes_per_sample {
        2 => {
            for &s in samples {
                let s16 = (s >> 16) as i16;
                out.extend_from_slice(&s16.to_le_bytes());
            }
        }
        3 => {
            for &s in samples {
                let b = s.to_le_bytes();
                out.extend_from_slice(&b[1..4]);
            }
        }
        _ => {
            for &s in samples {
                out.extend_from_slice(&s.to_le_bytes());
            }
        }
    }
}

fn compute_etag(meta: &std::fs::Metadata) -> HeaderValue {
    let (secs, nanos) = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or((0, 0), |d| (d.as_secs(), d.subsec_nanos()));
    let tag = format!("\"{secs}-{nanos}-{}\"", meta.len());
    HeaderValue::from_str(&tag).expect("ascii etag")
}

/// Parses a single RFC 9110 byte range (`bytes=start-end`, `bytes=start-`, `bytes=-suffix`).
fn parse_byte_range(header_val: &str, total_size: u64) -> Option<(u64, u64)> {
    if total_size == 0 {
        return None;
    }
    let spec = header_val.trim().strip_prefix("bytes=")?;
    // Reject multi-range specs (not needed for audio streaming).
    if spec.contains(',') {
        return None;
    }
    let (start_str, end_str) = spec.split_once('-')?;
    let start_str = start_str.trim();
    let end_str = end_str.trim();

    if start_str.is_empty() {
        let suffix: u64 = end_str.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total_size.saturating_sub(suffix);
        return Some((start, total_size - 1));
    }

    let start: u64 = start_str.parse().ok()?;
    if start >= total_size {
        return None;
    }
    let end = if end_str.is_empty() {
        total_size - 1
    } else {
        let parsed: u64 = end_str.parse().ok()?;
        if parsed < start {
            return None;
        }
        parsed.min(total_size - 1)
    };
    Some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_range_parsing_covers_rfc9110_forms() {
        assert_eq!(parse_byte_range("bytes=0-1023", 4096), Some((0, 1023)));
        assert_eq!(parse_byte_range("bytes=100-", 4096), Some((100, 4095)));
        assert_eq!(parse_byte_range("bytes=-500", 4096), Some((3596, 4095)));
        assert_eq!(parse_byte_range("bytes=0-99999", 4096), Some((0, 4095)));
        assert_eq!(parse_byte_range("bytes=4096-", 4096), None);
        assert_eq!(parse_byte_range("bytes=500-100", 4096), None);
        assert_eq!(parse_byte_range("bytes=0-10, 20-30", 4096), None);
        assert_eq!(parse_byte_range("bytes=0-0", 0), None);
    }
}
