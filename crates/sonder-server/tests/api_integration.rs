use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use reqwest::header::{AUTHORIZATION, CONTENT_RANGE, CONTENT_TYPE, ETAG, IF_RANGE, RANGE};
use reqwest::{Client, StatusCode};
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sonder_library::{
    AudioInfo, Codec, FileMeta, Library, RemoteAudioFile, TrackSource, TrackTags,
};
use sonder_server::{ServerConfig, ServerHandle};

struct TestHarness {
    _dir: tempfile::TempDir,
    tokens_path: PathBuf,
    art_dir: PathBuf,
    wav_path: PathBuf,
    wav_id: i64,
    aiff_id: i64,
    aiff_samples: Vec<i16>,
    dsf_id: i64,
    gdrive_id: i64,
    art_hash: String,
    handle: ServerHandle,
    client: Client,
}

impl TestHarness {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("library.db");
        let art_dir = dir.path().join("art");
        let tokens_path = dir.path().join("mobile_tokens.json");
        let cert_dir = dir.path().join("tls");
        let lyrics_cache_dir = dir.path().join("lyrics_cache");
        let music_dir = dir.path().join("music");
        fs::create_dir_all(&music_dir).unwrap();

        // 1. Local WAV track + sidecar .lrc
        let wav_path = music_dir.join("01 - Test Wave.wav");
        write_wav(&wav_path, 2048);
        fs::write(
            wav_path.with_extension("lrc"),
            "[00:01.00]Hello from mobile\n[00:02.50]Lossless streaming\n",
        )
        .unwrap();

        // 2. Local 16-bit stereo AIFF track with deterministic samples
        let aiff_path = music_dir.join("02 - Test Aiff.aiff");
        let aiff_samples: Vec<i16> = (0..2048)
            .map(|i| ((i * 137 - 10_000) % 30_000) as i16)
            .collect();
        write_aiff(&aiff_path, &aiff_samples);

        // 3. Local minimal DSF (DSD64) track
        let dsf_path = music_dir.join("03 - Test Dsd.dsf");
        write_minimal_dsf(&dsf_path);

        // 4. Populate library (local + GDrive)
        let mut lib = Library::open(&db_path, &art_dir).unwrap();
        lib.add_root(&music_dir, false).unwrap();
        let report = lib.scan().unwrap();
        assert!(
            report.added >= 3,
            "expected at least 3 scanned local tracks, got {report:?}"
        );

        // Add a GDrive track
        lib.add_gdrive_root("folder_1", "Cloud Drive").unwrap();
        let remote_file = RemoteAudioFile {
            virtual_path: PathBuf::from("gdrive://file_cloud/01 - Cloud Song.flac"),
            grouping_path: PathBuf::from(
                "gdrive://folder/folder_1/CloudAlbum/01 - Cloud Song.flac",
            ),
            remote_file_id: "file_cloud".into(),
            remote_folder_id: "folder_1".into(),
            remote_modified_time: 1_700_000_000,
            remote_size: 123_456,
        };
        lib.sync_gdrive_folder(
            "folder_1",
            &[remote_file],
            &|_| {
                Ok(FileMeta {
                    tags: TrackTags {
                        title: Some("Cloud Song".into()),
                        artists: vec!["Cloud Artist".into()],
                        album: Some("Cloud Album".into()),
                        album_artists: vec!["Cloud Artist".into()],
                        ..Default::default()
                    },
                    audio: AudioInfo {
                        codec: Codec::Flac,
                        rate: 96_000,
                        bits: Some(24),
                        channels: 2,
                        duration_ms: 180_000,
                    },
                })
            },
            &|_| {},
        )
        .unwrap();

        let all_tracks = lib.tracks().unwrap();
        let wav_track = all_tracks
            .iter()
            .find(|t| t.audio.codec == Codec::Wav)
            .expect("wav track indexed")
            .clone();
        let aiff_track = all_tracks
            .iter()
            .find(|t| t.audio.codec == Codec::Aiff)
            .expect("aiff track indexed")
            .clone();
        let dsf_track = all_tracks
            .iter()
            .find(|t| t.audio.codec == Codec::Dsf)
            .expect("dsf track indexed")
            .clone();
        let gdrive_track = all_tracks
            .iter()
            .find(|t| t.source == TrackSource::Gdrive)
            .expect("gdrive track indexed")
            .clone();

        // Favorite both local WAV and GDrive track to verify GDrive is filtered from /favorites
        lib.set_favorite(&wav_track.path, true).unwrap();
        lib.set_favorite(&gdrive_track.path, true).unwrap();

        // Create a playlist containing both local WAV and GDrive track
        let pl = lib.create_playlist("Mixed").unwrap();
        lib.add_paths_to_playlist(pl.id, &[wav_track.path.clone(), gdrive_track.path.clone()])
            .unwrap();

        drop(lib);

        // Seed cached art thumbnails (300 and 1000)
        let art_hash =
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_string();
        let shard_dir = art_dir.join(&art_hash[..2]);
        fs::create_dir_all(&shard_dir).unwrap();
        fs::write(
            shard_dir.join(format!("{art_hash}-300.jpg")),
            b"JPEG_THUMB_300",
        )
        .unwrap();
        fs::write(
            shard_dir.join(format!("{art_hash}-1000.jpg")),
            b"JPEG_FULL_1000",
        )
        .unwrap();

        // Start server on ephemeral port (from sync context, outside Tokio!)
        let handle = ServerHandle::start(ServerConfig {
            db_path,
            art_dir: art_dir.clone(),
            tokens_path: tokens_path.clone(),
            cert_dir,
            lyrics_cache_dir,
            lyrics_online: Arc::new(AtomicBool::new(false)),
            port: 0,
            server_name: "Sonder Test PC".into(),
        })
        .unwrap();

        let client = build_pinned_https_client(handle.cert_pem());

        Self {
            _dir: dir,
            tokens_path,
            art_dir,
            wav_path,
            wav_id: wav_track.id,
            aiff_id: aiff_track.id,
            aiff_samples,
            dsf_id: dsf_track.id,
            gdrive_id: gdrive_track.id,
            art_hash,
            handle,
            client,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("https://127.0.0.1:{}{path}", self.handle.port())
    }

    async fn pair_device(&self, name: &str) -> (String, String) {
        let code = self.handle.generate_pairing_code().unwrap().code;
        let resp = self
            .client
            .post(self.url("/api/v1/pair"))
            .json(&serde_json::json!({
                "code": code,
                "deviceName": name,
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body: Value = resp.json().await.unwrap();
        let device_id = body["deviceId"].as_str().unwrap().to_string();
        let token = body["token"].as_str().unwrap().to_string();
        (device_id, token)
    }
}

fn build_pinned_https_client(cert_pem: &str) -> Client {
    let mut roots = rustls::RootCertStore::empty();
    for cert in CertificateDer::pem_slice_iter(cert_pem.as_bytes()) {
        roots.add(cert.unwrap()).unwrap();
    }
    let tls_config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_root_certificates(roots)
    .with_no_client_auth();

    Client::builder()
        .no_proxy()
        .use_preconfigured_tls(tls_config)
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap()
}

fn write_wav(path: &Path, frames: usize) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 44_100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..frames {
        let sample = ((i as i32 * 53) % 20_000) as i16;
        writer.write_sample(sample).unwrap();
        writer.write_sample(-sample).unwrap();
    }
    writer.finalize().unwrap();
}

/// Writes a valid 16-bit stereo 44.1 kHz AIFF file with exact big-endian PCM samples.
fn write_aiff(path: &Path, interleaved_samples: &[i16]) {
    let channels: u16 = 2;
    let num_frames = (interleaved_samples.len() / usize::from(channels)) as u32;
    let sound_data_bytes = (interleaved_samples.len() * 2) as u32;
    let ssnd_chunk_size = 8 + sound_data_bytes;
    let comm_chunk_size: u32 = 18;
    let form_size: u32 = 4 + (8 + comm_chunk_size) + (8 + ssnd_chunk_size);

    let mut buf = Vec::with_capacity((8 + form_size) as usize);
    buf.extend_from_slice(b"FORM");
    buf.extend_from_slice(&form_size.to_be_bytes());
    buf.extend_from_slice(b"AIFF");

    // COMM chunk
    buf.extend_from_slice(b"COMM");
    buf.extend_from_slice(&comm_chunk_size.to_be_bytes());
    buf.extend_from_slice(&channels.to_be_bytes());
    buf.extend_from_slice(&num_frames.to_be_bytes());
    buf.extend_from_slice(&16u16.to_be_bytes()); // bits per sample
    // 44100.0 in 80-bit IEEE 754 extended float
    buf.extend_from_slice(&[0x40, 0x0E, 0xAC, 0x44, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);

    // SSND chunk
    buf.extend_from_slice(b"SSND");
    buf.extend_from_slice(&ssnd_chunk_size.to_be_bytes());
    buf.extend_from_slice(&0u32.to_be_bytes()); // offset
    buf.extend_from_slice(&0u32.to_be_bytes()); // blockSize
    for &s in interleaved_samples {
        buf.extend_from_slice(&s.to_be_bytes());
    }

    fs::write(path, buf).unwrap();
}

/// Writes a valid minimal DSD64 stereo DSF file so `sonder-library` indexes it as `Codec::Dsf`.
fn write_minimal_dsf(path: &Path) {
    let data_bytes: u64 = 8192; // 2 channels * 4096-byte block
    let dsd_chunk_size: u64 = 28;
    let fmt_chunk_size: u64 = 52;
    let data_chunk_size: u64 = 12 + data_bytes;
    let total_size: u64 = dsd_chunk_size + fmt_chunk_size + data_chunk_size;

    let mut buf = Vec::with_capacity(total_size as usize);
    // DSD chunk (28 bytes)
    buf.extend_from_slice(b"DSD ");
    buf.extend_from_slice(&dsd_chunk_size.to_le_bytes());
    buf.extend_from_slice(&total_size.to_le_bytes());
    buf.extend_from_slice(&0u64.to_le_bytes()); // metadata offset = 0

    // fmt chunk (52 bytes)
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&fmt_chunk_size.to_le_bytes());
    buf.extend_from_slice(&1u32.to_le_bytes()); // format version
    buf.extend_from_slice(&0u32.to_le_bytes()); // format id = DSD raw
    buf.extend_from_slice(&2u32.to_le_bytes()); // channel type = stereo
    buf.extend_from_slice(&2u32.to_le_bytes()); // channel num = 2
    buf.extend_from_slice(&2_822_400u32.to_le_bytes()); // sampling frequency (DSD64)
    buf.extend_from_slice(&1u32.to_le_bytes()); // bits per sample = 1
    buf.extend_from_slice(&(4096u64 * 8).to_le_bytes()); // sample count per channel
    buf.extend_from_slice(&4096u32.to_le_bytes()); // block size per channel
    buf.extend_from_slice(&0u32.to_le_bytes()); // reserved

    // data chunk
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_chunk_size.to_le_bytes());
    buf.resize(total_size as usize, 0x69);

    fs::write(path, buf).unwrap();
}

#[test]
fn auth_lockout_revocation_and_hashed_tokens() {
    let h = TestHarness::new();
    let rt = tokio::runtime::Runtime::new().unwrap();

    rt.block_on(async {
        // 1. Unauthenticated requests return 401
        let resp = h.client.get(h.url("/api/v1/health")).send().await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        let resp = h
            .client
            .get(h.url("/api/v1/library/tracks"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        let resp = h
            .client
            .get(h.url(&format!("/api/v1/stream/{}", h.wav_id)))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // 2. 5 bad pairing attempts invalidate the active code immediately
        let code = h.handle.generate_pairing_code().unwrap().code;
        for _ in 0..5 {
            let r = h
                .client
                .post(h.url("/api/v1/pair"))
                .json(&serde_json::json!({
                    "code": "wrong-code",
                    "deviceName": "Pixel 9"
                }))
                .send()
                .await
                .unwrap();
            assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        }
        // Now even the real code must fail because it was invalidated after 5 attempts
        let r = h
            .client
            .post(h.url("/api/v1/pair"))
            .json(&serde_json::json!({
                "code": code,
                "deviceName": "Pixel 9"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);

        // 3. Oversized deviceName and oversized body rejected
        let fresh_code = h.handle.generate_pairing_code().unwrap().code;
        let long_name = "a".repeat(65);
        let r = h
            .client
            .post(h.url("/api/v1/pair"))
            .json(&serde_json::json!({
                "code": fresh_code,
                "deviceName": long_name
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);

        let huge_body = "x".repeat(5000);
        let r = h
            .client
            .post(h.url("/api/v1/pair"))
            .header(CONTENT_TYPE, "application/json")
            .body(huge_body)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::PAYLOAD_TOO_LARGE);

        // 4. Valid pairing succeeds and stores ONLY SHA-256 digest in mobile_tokens.json
        let (device_id, token) = h.pair_device("Pixel 9 Pro").await;
        let disk_json = fs::read_to_string(&h.tokens_path).unwrap();
        assert!(
            !disk_json.contains(&token),
            "raw token must never be persisted in mobile_tokens.json"
        );
        let expected_hash: String = Sha256::digest(token.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert!(
            disk_json.contains(&expected_hash),
            "SHA-256 digest must be persisted in mobile_tokens.json"
        );

        // 5. Query-string tokens are forbidden even when valid
        let r = h
            .client
            .get(h.url(&format!("/api/v1/health?token={token}")))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);

        // 6. Bearer header succeeds
        let r = h
            .client
            .get(h.url("/api/v1/health"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        let health: Value = r.json().await.unwrap();
        assert_eq!(health["apiVersion"], 1);
        assert_eq!(health["dsdSupported"], false);
        assert_eq!(health["serverName"], "Sonder Test PC");

        // 7. Token revocation takes effect immediately
        assert!(h.handle.revoke_device(&device_id).unwrap());
        let r = h
            .client
            .get(h.url("/api/v1/health"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    });

    h.handle.stop(Duration::from_secs(1));
}

#[test]
fn library_filters_gdrive_and_media_routes_work() {
    let h = TestHarness::new();
    let rt = tokio::runtime::Runtime::new().unwrap();

    rt.block_on(async {
        let (_dev_id, token) = h.pair_device("Galaxy S25").await;
        let auth = format!("Bearer {token}");

        // 1. Library tracks exclude GDrive and paginate cleanly
        let resp = h
            .client
            .get(h.url("/api/v1/library/tracks?limit=10&offset=0"))
            .header(AUTHORIZATION, &auth)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let page: Value = resp.json().await.unwrap();
        let items = page["items"].as_array().unwrap();
        assert_eq!(page["total"], 3);
        assert_eq!(items.len(), 3);
        assert!(
            items.iter().all(|t| t["id"].as_i64() != Some(h.gdrive_id)),
            "GDrive tracks must be excluded from /library/tracks"
        );
        assert!(
            items
                .iter()
                .any(|t| t["id"].as_i64() == Some(h.dsf_id) && t["isDsd"] == true),
            "DSF track must report isDsd: true"
        );

        // Favorites & search also exclude GDrive
        let favs: Value = h
            .client
            .get(h.url("/api/v1/library/favorites"))
            .header(AUTHORIZATION, &auth)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let fav_arr = favs.as_array().unwrap();
        assert_eq!(fav_arr.len(), 1);
        assert_eq!(fav_arr[0]["id"], h.wav_id);

        let search: Value = h
            .client
            .get(h.url("/api/v1/library/search?q=Cloud"))
            .header(AUTHORIZATION, &auth)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(search["tracks"].as_array().unwrap().is_empty());

        // 2. Art path traversal blocked; valid thumb & full served
        let secret_file = h.art_dir.join("secret.txt");
        fs::write(&secret_file, b"TOP_SECRET").unwrap();

        let trav = h
            .client
            .get(h.url("/api/v1/art/..%2F..%2Fsecret0000000000?size=thumb"))
            .header(AUTHORIZATION, &auth)
            .send()
            .await
            .unwrap();
        assert!(trav.status() == StatusCode::BAD_REQUEST || trav.status() == StatusCode::NOT_FOUND);

        let upper = h
            .client
            .get(h.url("/api/v1/art/0123456789ABCDEF0123456789ABCDEF?size=thumb"))
            .header(AUTHORIZATION, &auth)
            .send()
            .await
            .unwrap();
        assert_eq!(upper.status(), StatusCode::BAD_REQUEST);

        let thumb = h
            .client
            .get(h.url(&format!("/api/v1/art/{}?size=thumb", h.art_hash)))
            .header(AUTHORIZATION, &auth)
            .send()
            .await
            .unwrap();
        assert_eq!(thumb.status(), StatusCode::OK);
        assert_eq!(thumb.headers()[CONTENT_TYPE], "image/jpeg");
        assert_eq!(thumb.bytes().await.unwrap().as_ref(), b"JPEG_THUMB_300");

        let full = h
            .client
            .get(h.url(&format!("/api/v1/art/{}?size=full", h.art_hash)))
            .header(AUTHORIZATION, &auth)
            .send()
            .await
            .unwrap();
        assert_eq!(full.status(), StatusCode::OK);
        assert_eq!(full.bytes().await.unwrap().as_ref(), b"JPEG_FULL_1000");

        // 3. Lyrics: local sidecar returned, GDrive rejected with 501
        let lyr_resp = h
            .client
            .get(h.url(&format!("/api/v1/lyrics/{}", h.wav_id)))
            .header(AUTHORIZATION, &auth)
            .send()
            .await
            .unwrap();
        assert_eq!(lyr_resp.status(), StatusCode::OK);
        let lyr: Value = lyr_resp.json().await.unwrap();
        assert_eq!(lyr["synced"], true);
        assert_eq!(lyr["source"], "LRC file");
        assert_eq!(lyr["lines"].as_array().unwrap().len(), 2);

        let gdrive_lyr = h
            .client
            .get(h.url(&format!("/api/v1/lyrics/{}", h.gdrive_id)))
            .header(AUTHORIZATION, &auth)
            .send()
            .await
            .unwrap();
        assert_eq!(gdrive_lyr.status(), StatusCode::NOT_IMPLEMENTED);
        let body: Value = gdrive_lyr.json().await.unwrap();
        assert_eq!(body["code"], "remote_source_not_supported_v1");

        // 4. Stream: GDrive -> 501, DSD -> 415
        let gdrive_stream = h
            .client
            .get(h.url(&format!("/api/v1/stream/{}", h.gdrive_id)))
            .header(AUTHORIZATION, &auth)
            .send()
            .await
            .unwrap();
        assert_eq!(gdrive_stream.status(), StatusCode::NOT_IMPLEMENTED);
        assert_eq!(
            gdrive_stream.json::<Value>().await.unwrap()["code"],
            "remote_source_not_supported_v1"
        );

        let dsd_stream = h
            .client
            .get(h.url(&format!("/api/v1/stream/{}", h.dsf_id)))
            .header(AUTHORIZATION, &auth)
            .send()
            .await
            .unwrap();
        assert_eq!(dsd_stream.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
        assert_eq!(
            dsd_stream.json::<Value>().await.unwrap()["code"],
            "dsd_not_supported_v1"
        );

        // 5. Stream: WAV Range 206 + matching If-Range 206 + mismatched If-Range 200
        let raw_wav = fs::read(&h.wav_path).unwrap();
        let range_resp = h
            .client
            .get(h.url(&format!("/api/v1/stream/{}", h.wav_id)))
            .header(AUTHORIZATION, &auth)
            .header(RANGE, "bytes=0-1023")
            .send()
            .await
            .unwrap();
        assert_eq!(range_resp.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            range_resp.headers()[CONTENT_RANGE],
            format!("bytes 0-1023/{}", raw_wav.len())
        );
        let etag = range_resp.headers()[ETAG].to_str().unwrap().to_string();
        let slice = range_resp.bytes().await.unwrap();
        assert_eq!(slice.as_ref(), &raw_wav[..1024]);

        let if_range_match = h
            .client
            .get(h.url(&format!("/api/v1/stream/{}", h.wav_id)))
            .header(AUTHORIZATION, &auth)
            .header(RANGE, "bytes=0-1023")
            .header(IF_RANGE, &etag)
            .send()
            .await
            .unwrap();
        assert_eq!(if_range_match.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            if_range_match.bytes().await.unwrap().as_ref(),
            &raw_wav[..1024]
        );

        let if_range_mismatch = h
            .client
            .get(h.url(&format!("/api/v1/stream/{}", h.wav_id)))
            .header(AUTHORIZATION, &auth)
            .header(RANGE, "bytes=0-1023")
            .header(IF_RANGE, "\"stale-etag\"")
            .send()
            .await
            .unwrap();
        assert_eq!(if_range_mismatch.status(), StatusCode::OK);
        assert_eq!(
            if_range_mismatch.bytes().await.unwrap().as_ref(),
            raw_wav.as_slice()
        );

        // 6. Stream: AIFF decoded losslessly to WAV/PCM via sonder-decode
        let aiff_resp = h
            .client
            .get(h.url(&format!("/api/v1/stream/{}", h.aiff_id)))
            .header(AUTHORIZATION, &auth)
            .send()
            .await
            .unwrap();
        assert_eq!(aiff_resp.status(), StatusCode::OK);
        assert_eq!(aiff_resp.headers()[CONTENT_TYPE], "audio/wav");
        let wav_bytes = aiff_resp.bytes().await.unwrap();
        assert_eq!(&wav_bytes[0..4], b"RIFF");
        assert_eq!(&wav_bytes[8..12], b"WAVE");

        let mut reader = hound::WavReader::new(Cursor::new(&wav_bytes)).unwrap();
        let decoded: Vec<i16> = reader.samples::<i16>().map(|s| s.unwrap()).collect();
        assert_eq!(decoded, h.aiff_samples);

        // Range request on decoded AIFF WAV stream also returns exact 206 slice
        let aiff_range = h
            .client
            .get(h.url(&format!("/api/v1/stream/{}", h.aiff_id)))
            .header(AUTHORIZATION, &auth)
            .header(RANGE, "bytes=0-1023")
            .send()
            .await
            .unwrap();
        assert_eq!(aiff_range.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            aiff_range.bytes().await.unwrap().as_ref(),
            &wav_bytes[..1024]
        );
    });

    h.handle.stop(Duration::from_secs(1));
}

#[test]
fn albums_is_hi_res_excludes_gdrive_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("library.db");
    let art_dir = dir.path().join("art");
    let tokens_path = dir.path().join("mobile_tokens.json");
    let cert_dir = dir.path().join("tls");
    let lyrics_cache_dir = dir.path().join("lyrics_cache");
    let music_dir = dir.path().join("music");
    let album_dir = music_dir.join("Mixed Cloud");
    fs::create_dir_all(&album_dir).unwrap();

    // Local 16-bit / 44.1 kHz WAV track in "Mixed Cloud"
    let wav_path = album_dir.join("01 - Local CD.wav");
    write_wav(&wav_path, 2048);

    let mut lib = Library::open(&db_path, &art_dir).unwrap();
    lib.add_root(&music_dir, false).unwrap();
    lib.scan().unwrap();
    let local_album_id = lib.tracks().unwrap()[0].album_id;
    let local_album_title = lib.tracks().unwrap()[0].album.clone();

    // Add a GDrive 24-bit / 96 kHz track to the exact same album title/grouping
    lib.add_gdrive_root("folder_mix", "Cloud Drive").unwrap();
    let remote_file = RemoteAudioFile {
        virtual_path: PathBuf::from("gdrive://file_hr/02 - Cloud HiRes.flac"),
        grouping_path: PathBuf::from("gdrive://folder/folder_mix/Mixed Cloud/02 - Cloud HiRes.flac"),
        remote_file_id: "file_hr".into(),
        remote_folder_id: "folder_mix".into(),
        remote_modified_time: 1_700_000_000,
        remote_size: 123_456,
    };
    lib.sync_gdrive_folder(
        "folder_mix",
        &[remote_file],
        &|_| {
            Ok(FileMeta {
                tags: TrackTags {
                    title: Some("Cloud HiRes".into()),
                    artists: vec!["Cloud Artist".into()],
                    album: Some(local_album_title.clone()),
                    album_artists: vec![],
                    ..Default::default()
                },
                audio: AudioInfo {
                    codec: Codec::Flac,
                    rate: 96_000,
                    bits: Some(24),
                    channels: 2,
                    duration_ms: 180_000,
                },
            })
        },
        &|_| {},
    )
    .unwrap();
    drop(lib);

    let handle = ServerHandle::start(ServerConfig {
        db_path,
        art_dir,
        tokens_path,
        cert_dir,
        lyrics_cache_dir,
        port: 0,
        server_name: "Test".into(),
        lyrics_online: Arc::new(AtomicBool::new(false)),
    })
    .unwrap();

    let client = build_pinned_https_client(handle.cert_pem());
    let rt = tokio::runtime::Runtime::new().unwrap();

    rt.block_on(async {
        let code = handle.generate_pairing_code().unwrap().code;
        let pair: Value = client
            .post(format!("https://127.0.0.1:{}/api/v1/pair", handle.port()))
            .json(&serde_json::json!({ "code": code, "deviceName": "Test" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let auth = format!("Bearer {}", pair["token"].as_str().unwrap());

        let albums: Value = client
            .get(format!("https://127.0.0.1:{}/api/v1/library/albums", handle.port()))
            .header(AUTHORIZATION, &auth)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let item = albums["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == local_album_id)
            .unwrap();
        assert_eq!(item["isHiRes"], false);

        let detail: Value = client
            .get(format!(
                "https://127.0.0.1:{}/api/v1/library/albums/{}",
                handle.port(),
                local_album_id
            ))
            .header(AUTHORIZATION, &auth)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(detail["album"]["isHiRes"], false);
        assert_eq!(detail["tracks"][0]["isHiRes"], false);
    });

    handle.stop(Duration::from_secs(1));
}
