//! Read-only library API routes (`/api/v1/health` and `/api/v1/library/*`).
//!
//! All SQLite queries run inside `tokio::task::spawn_blocking` and filter strictly to
//! `TrackSource::Local` (excluding `TrackSource::Gdrive` in v1).

use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use sonder_library::{
    AlbumSort, AlbumSummary, ArtistSummary, Library, PlaylistSummary, Track, TrackSource,
    is_track_hi_res,
};

use crate::AppState;

const DEFAULT_ALBUM_LIMIT: usize = 50;
const MAX_ALBUM_LIMIT: usize = 200;
const DEFAULT_TRACK_LIMIT: usize = 100;
const MAX_TRACK_LIMIT: usize = 500;
const DEFAULT_SEARCH_LIMIT: usize = 50;
const MAX_SEARCH_LIMIT: usize = 200;
const HOME_SHELF_LIMIT: usize = 12;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthDto {
    pub server_name: String,
    pub version: String,
    pub api_version: u32,
    pub dsd_supported: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageDto<T> {
    pub items: Vec<T>,
    pub total: usize,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackDto {
    pub id: i64,
    pub title: String,
    pub artist: Option<String>,
    pub album: String,
    pub album_id: i64,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub duration_ms: u64,
    pub format: String,
    pub sample_rate: u32,
    pub bit_depth: Option<u32>,
    pub channels: u16,
    pub is_dsd: bool,
    pub art_hash: Option<String>,
    pub art_colors: Vec<String>,
    pub is_favorite: bool,
    pub is_hi_res: bool,
}

impl From<Track> for TrackDto {
    fn from(t: Track) -> Self {
        let is_hi_res = sonder_library::is_track_hi_res(&t.audio, t.quality.as_ref());
        Self {
            id: t.id,
            title: t.title,
            artist: t.artist,
            album: t.album,
            album_id: t.album_id,
            track_no: t.track_no,
            disc_no: t.disc_no,
            duration_ms: t.audio.duration_ms,
            format: t.audio.codec.as_str().to_string(),
            sample_rate: t.audio.rate,
            bit_depth: t.audio.bits,
            channels: t.audio.channels,
            is_dsd: t.audio.codec.is_dsd(),
            art_hash: t.art,
            art_colors: t.art_colors,
            is_favorite: t.favorite,
            is_hi_res,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDto {
    pub id: i64,
    pub title: String,
    pub artist: Option<String>,
    pub artist_id: Option<i64>,
    pub year: Option<i32>,
    pub track_count: u32,
    pub duration_ms: u64,
    pub art_hash: Option<String>,
    pub art_colors: Vec<String>,
    pub added_at: i64,
    pub is_hi_res: bool,
}

impl From<AlbumSummary> for AlbumDto {
    fn from(a: AlbumSummary) -> Self {
        Self {
            id: a.id,
            title: a.title,
            artist: a.artist,
            artist_id: a.artist_id,
            year: a.year,
            track_count: a.track_count,
            duration_ms: a.duration_ms,
            art_hash: a.art,
            art_colors: a.art_colors,
            added_at: a.added_at,
            is_hi_res: a.is_hi_res,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDetailDto {
    pub album: AlbumDto,
    pub tracks: Vec<TrackDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistDto {
    pub id: i64,
    pub name: String,
    pub album_count: u32,
    pub track_count: u32,
    pub art_hash: Option<String>,
}

impl From<ArtistSummary> for ArtistDto {
    fn from(a: ArtistSummary) -> Self {
        Self {
            id: a.id,
            name: a.name,
            album_count: a.album_count,
            track_count: a.track_count,
            art_hash: a.art,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistDetailDto {
    pub artist: ArtistDto,
    pub albums: Vec<AlbumDto>,
    pub appears_on: Vec<AlbumDto>,
    pub tracks: Vec<TrackDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistDto {
    pub id: i64,
    pub name: String,
    pub item_count: u32,
    pub duration_ms: u64,
    pub art_hash: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl From<PlaylistSummary> for PlaylistDto {
    fn from(p: PlaylistSummary) -> Self {
        Self {
            id: p.id,
            name: p.name,
            item_count: p.item_count,
            duration_ms: p.duration_ms,
            art_hash: p.art,
            created_at: p.created_at,
            updated_at: p.updated_at,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistItemDto {
    pub position: u32,
    pub track: TrackDto,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistDetailDto {
    pub playlist: PlaylistDto,
    pub items: Vec<PlaylistItemDto>,
    pub missing: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeDto {
    pub recent_albums: Vec<AlbumDto>,
    pub recently_added_albums: Vec<AlbumDto>,
    pub favorite_tracks: Vec<TrackDto>,
    pub playlists: Vec<PlaylistDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResultDto {
    pub tracks: Vec<TrackDto>,
}

#[derive(Debug, Deserialize)]
pub struct AlbumsQuery {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub sort: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PageQuery {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub q: Option<String>,
    pub limit: Option<usize>,
}

/// `GET /api/v1/health`
pub(crate) async fn health(State(state): State<AppState>) -> Json<HealthDto> {
    Json(HealthDto {
        server_name: state.server_name.clone(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        api_version: crate::API_VERSION,
        dsd_supported: false,
    })
}

/// `GET /api/v1/library/home`
pub(crate) async fn home(State(state): State<AppState>) -> Response {
    let lib = state.library.clone();
    run_blocking_json(move || {
        let lib = lib.lock().unwrap();
        let local_stats = local_album_stats(&lib)?;

        let recent_albums: Vec<AlbumDto> = lib
            .recent_albums((HOME_SHELF_LIMIT * 2) as u32)?
            .into_iter()
            .filter_map(|a| apply_local_album_stats(a, &local_stats))
            .take(HOME_SHELF_LIMIT)
            .collect();

        let recently_added_albums: Vec<AlbumDto> = lib
            .albums(AlbumSort::Added)?
            .into_iter()
            .filter_map(|a| apply_local_album_stats(a, &local_stats))
            .take(HOME_SHELF_LIMIT)
            .collect();

        let favorite_tracks: Vec<TrackDto> = lib
            .favorite_tracks()?
            .into_iter()
            .filter(|t| t.source == TrackSource::Local)
            .take(HOME_SHELF_LIMIT)
            .map(TrackDto::from)
            .collect();

        let playlists = local_playlists(&lib)?;

        Ok(HomeDto {
            recent_albums,
            recently_added_albums,
            favorite_tracks,
            playlists,
        })
    })
    .await
}

/// `GET /api/v1/library/albums?limit=&offset=&sort=`
pub(crate) async fn albums(
    State(state): State<AppState>,
    Query(q): Query<AlbumsQuery>,
) -> Response {
    let limit = q
        .limit
        .unwrap_or(DEFAULT_ALBUM_LIMIT)
        .clamp(1, MAX_ALBUM_LIMIT);
    let offset = q.offset.unwrap_or(0);
    let sort = match q.sort.as_deref() {
        Some("title") => AlbumSort::Title,
        Some("added") => AlbumSort::Added,
        Some("year") => AlbumSort::Year,
        _ => AlbumSort::Artist,
    };
    let lib = state.library.clone();
    run_blocking_json(move || {
        let lib = lib.lock().unwrap();
        let local_stats = local_album_stats(&lib)?;
        let all: Vec<AlbumDto> = lib
            .albums(sort)?
            .into_iter()
            .filter_map(|a| apply_local_album_stats(a, &local_stats))
            .collect();
        let total = all.len();
        let items: Vec<AlbumDto> = all.into_iter().skip(offset).take(limit).collect();
        Ok(PageDto {
            items,
            total,
            limit,
            offset,
        })
    })
    .await
}

/// `GET /api/v1/library/albums/{id}`
pub(crate) async fn album_detail(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let lib = state.library.clone();
    run_blocking_opt_json(move || {
        let lib = lib.lock().unwrap();
        let Some(detail) = lib.album(id)? else {
            return Ok(None);
        };
        let local_tracks: Vec<Track> = detail
            .tracks
            .into_iter()
            .filter(|t| t.source == TrackSource::Local)
            .collect();
        if local_tracks.is_empty() {
            return Ok(None);
        }
        let mut album = AlbumDto::from(detail.album);
        album.track_count = local_tracks.len() as u32;
        album.duration_ms = local_tracks.iter().map(|t| t.audio.duration_ms).sum();
        album.is_hi_res = local_tracks
            .iter()
            .any(|t| is_track_hi_res(&t.audio, t.quality.as_ref()));
        let tracks: Vec<TrackDto> = local_tracks.into_iter().map(TrackDto::from).collect();
        Ok(Some(AlbumDetailDto { album, tracks }))
    })
    .await
}

/// `GET /api/v1/library/artists`
pub(crate) async fn artists(State(state): State<AppState>) -> Response {
    let lib = state.library.clone();
    run_blocking_json(move || {
        let lib = lib.lock().unwrap();
        let local_stats = local_album_stats(&lib)?;
        let local_album_ids: HashSet<i64> = local_stats.keys().copied().collect();
        let mut out = Vec::new();
        for artist in lib.artists()? {
            let local_tracks: Vec<Track> = lib
                .artist_tracks(artist.id)?
                .into_iter()
                .filter(|t| t.source == TrackSource::Local)
                .collect();
            if local_tracks.is_empty() {
                continue;
            }
            let detail = lib.artist(artist.id)?;
            let album_count = detail.map_or(0, |d| {
                d.albums
                    .iter()
                    .filter(|a| local_album_ids.contains(&a.id))
                    .count() as u32
            });
            let mut dto = ArtistDto::from(artist);
            dto.album_count = album_count;
            dto.track_count = local_tracks.len() as u32;
            out.push(dto);
        }
        Ok(out)
    })
    .await
}

/// `GET /api/v1/library/artists/{id}`
pub(crate) async fn artist_detail(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let lib = state.library.clone();
    run_blocking_opt_json(move || {
        let lib = lib.lock().unwrap();
        let Some(detail) = lib.artist(id)? else {
            return Ok(None);
        };
        let local_stats = local_album_stats(&lib)?;
        let albums: Vec<AlbumDto> = detail
            .albums
            .into_iter()
            .filter_map(|a| apply_local_album_stats(a, &local_stats))
            .collect();
        let appears_on: Vec<AlbumDto> = detail
            .appears_on
            .into_iter()
            .filter_map(|a| apply_local_album_stats(a, &local_stats))
            .collect();
        let tracks: Vec<TrackDto> = lib
            .artist_tracks(id)?
            .into_iter()
            .filter(|t| t.source == TrackSource::Local)
            .map(TrackDto::from)
            .collect();
        if albums.is_empty() && appears_on.is_empty() && tracks.is_empty() {
            return Ok(None);
        }
        let mut artist = ArtistDto::from(detail.artist);
        artist.album_count = albums.len() as u32;
        artist.track_count = tracks.len() as u32;
        Ok(Some(ArtistDetailDto {
            artist,
            albums,
            appears_on,
            tracks,
        }))
    })
    .await
}

/// `GET /api/v1/library/tracks?limit=&offset=`
pub(crate) async fn tracks(State(state): State<AppState>, Query(q): Query<PageQuery>) -> Response {
    let limit = q
        .limit
        .unwrap_or(DEFAULT_TRACK_LIMIT)
        .clamp(1, MAX_TRACK_LIMIT);
    let offset = q.offset.unwrap_or(0);
    let lib = state.library.clone();
    run_blocking_json(move || {
        let lib = lib.lock().unwrap();
        let local: Vec<TrackDto> = lib
            .tracks()?
            .into_iter()
            .filter(|t| t.source == TrackSource::Local)
            .map(TrackDto::from)
            .collect();
        let total = local.len();
        let items: Vec<TrackDto> = local.into_iter().skip(offset).take(limit).collect();
        Ok(PageDto {
            items,
            total,
            limit,
            offset,
        })
    })
    .await
}

/// `GET /api/v1/library/playlists`
pub(crate) async fn playlists(State(state): State<AppState>) -> Response {
    let lib = state.library.clone();
    run_blocking_json(move || {
        let lib = lib.lock().unwrap();
        local_playlists(&lib)
    })
    .await
}

/// `GET /api/v1/library/playlists/{id}`
pub(crate) async fn playlist_detail(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Response {
    let lib = state.library.clone();
    run_blocking_opt_json(move || {
        let lib = lib.lock().unwrap();
        let Some(detail) = lib.playlist(id)? else {
            return Ok(None);
        };
        let items: Vec<PlaylistItemDto> = detail
            .items
            .into_iter()
            .filter(|i| i.track.source == TrackSource::Local)
            .map(|i| PlaylistItemDto {
                position: i.position,
                track: TrackDto::from(i.track),
            })
            .collect();
        let mut playlist = PlaylistDto::from(detail.playlist);
        playlist.item_count = items.len() as u32;
        playlist.duration_ms = items.iter().map(|i| i.track.duration_ms).sum();
        playlist.art_hash = items.iter().find_map(|i| i.track.art_hash.clone());
        Ok(Some(PlaylistDetailDto {
            playlist,
            items,
            missing: detail.missing,
        }))
    })
    .await
}

/// `GET /api/v1/library/favorites`
pub(crate) async fn favorites(State(state): State<AppState>) -> Response {
    let lib = state.library.clone();
    run_blocking_json(move || {
        let lib = lib.lock().unwrap();
        let tracks: Vec<TrackDto> = lib
            .favorite_tracks()?
            .into_iter()
            .filter(|t| t.source == TrackSource::Local)
            .map(TrackDto::from)
            .collect();
        Ok(tracks)
    })
    .await
}

/// `GET /api/v1/library/search?q=&limit=`
pub(crate) async fn search(
    State(state): State<AppState>,
    Query(q): Query<SearchQuery>,
) -> Response {
    let query = q.q.unwrap_or_default();
    let limit = q
        .limit
        .unwrap_or(DEFAULT_SEARCH_LIMIT)
        .clamp(1, MAX_SEARCH_LIMIT);
    let lib = state.library.clone();
    run_blocking_json(move || {
        let lib = lib.lock().unwrap();
        // Over-fetch slightly so GDrive rows filtered out do not starve the requested limit.
        let fetch_limit = limit.saturating_mul(2).min(MAX_SEARCH_LIMIT * 2);
        let tracks: Vec<TrackDto> = lib
            .search(&query, fetch_limit)?
            .into_iter()
            .filter(|t| t.source == TrackSource::Local)
            .take(limit)
            .map(TrackDto::from)
            .collect();
        Ok(SearchResultDto { tracks })
    })
    .await
}

fn local_album_stats(
    lib: &Library,
) -> Result<HashMap<i64, (u32, u64, bool)>, sonder_library::LibraryError> {
    let mut stats: HashMap<i64, (u32, u64, bool)> = HashMap::new();
    for track in lib.tracks()? {
        if track.source != TrackSource::Local {
            continue;
        }
        let entry = stats.entry(track.album_id).or_insert((0, 0, false));
        entry.0 += 1;
        entry.1 += track.audio.duration_ms;
        entry.2 |= is_track_hi_res(&track.audio, track.quality.as_ref());
    }
    Ok(stats)
}

fn apply_local_album_stats(
    album: AlbumSummary,
    stats: &HashMap<i64, (u32, u64, bool)>,
) -> Option<AlbumDto> {
    let &(count, duration_ms, is_hi_res) = stats.get(&album.id)?;
    let mut dto = AlbumDto::from(album);
    dto.track_count = count;
    dto.duration_ms = duration_ms;
    dto.is_hi_res = is_hi_res;
    Some(dto)
}

fn local_playlists(lib: &Library) -> Result<Vec<PlaylistDto>, sonder_library::LibraryError> {
    let mut out = Vec::new();
    for summary in lib.playlists()? {
        if let Some(detail) = lib.playlist(summary.id)? {
            let local_items: Vec<_> = detail
                .items
                .into_iter()
                .filter(|i| i.track.source == TrackSource::Local)
                .collect();
            let mut dto = PlaylistDto::from(summary);
            dto.item_count = local_items.len() as u32;
            dto.duration_ms = local_items.iter().map(|i| i.track.audio.duration_ms).sum();
            dto.art_hash = local_items.iter().find_map(|i| i.track.art.clone());
            out.push(dto);
        }
    }
    Ok(out)
}

async fn run_blocking_json<T, F>(f: F) -> Response
where
    T: Serialize + Send + 'static,
    F: FnOnce() -> Result<T, sonder_library::LibraryError> + Send + 'static,
{
    match tokio::task::spawn_blocking(f).await {
        Ok(Ok(val)) => (StatusCode::OK, Json(val)).into_response(),
        Ok(Err(_)) | Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "code": "library_error" })),
        )
            .into_response(),
    }
}

async fn run_blocking_opt_json<T, F>(f: F) -> Response
where
    T: Serialize + Send + 'static,
    F: FnOnce() -> Result<Option<T>, sonder_library::LibraryError> + Send + 'static,
{
    match tokio::task::spawn_blocking(f).await {
        Ok(Ok(Some(val))) => (StatusCode::OK, Json(val)).into_response(),
        Ok(Ok(None)) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "code": "not_found" })),
        )
            .into_response(),
        Ok(Err(_)) | Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "code": "library_error" })),
        )
            .into_response(),
    }
}
