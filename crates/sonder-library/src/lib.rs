//! Local music library: scans user-chosen folders into a SQLite index of tracks, albums,
//! artists and cover art, keeps it current with incremental rescans and a file watcher, and
//! answers the browse and search queries the UI needs.
//!
//! ```no_run
//! # fn main() -> Result<(), sonder_library::LibraryError> {
//! use sonder_library::{AlbumSort, Library};
//!
//! let mut library = Library::open("library.db", "art-cache")?;
//! library.add_root("D:/Music", false)?;
//! let report = library.scan()?;
//! println!("{} added, {} unchanged", report.added, report.unchanged);
//! for album in library.albums(AlbumSort::Artist)? {
//!     println!("{} - {}", album.artist.unwrap_or_default(), album.title);
//! }
//! # Ok(())
//! # }
//! ```

mod art;
mod favorites;
mod group;
mod history;
mod loudness;
mod m3u;
mod playlist;
mod quality;
mod query;
mod scan;
mod schema;
mod tags;
mod watch;

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

pub use art::{ArtCache, ArtImage, MAX_COVER_COLORS, THUMB_SIZES, cover_colors};
pub use history::{
    ListeningStats, RecentPlay, StatsBucket, StatsPeriod, TopAlbum, TopArtist, TopTrack,
};
pub use loudness::{
    Loudness, LoudnessMeter, LoudnessProgress, LoudnessReport, REPLAYGAIN_REFERENCE_LUFS,
    TrackLoudness,
};
pub use m3u::{M3uImport, format_m3u, parse_m3u};
pub use playlist::{PlaylistDetail, PlaylistEntry, PlaylistItem, PlaylistSummary};
pub use quality::{QualityResult, QualitySubject};
pub use query::{
    AlbumDetail, AlbumSort, AlbumSummary, ArtistDetail, ArtistSummary, Track, TrackQuality,
    TrackSource, is_track_hi_res,
};
pub use scan::{RemoteAudioFile, ScanFailure, ScanProgress, ScanReport};
pub use schema::SCHEMA_VERSION;
pub use tags::{
    AUDIO_EXTENSIONS, AudioInfo, Codec, CoverEdit, FileMeta, ReplayGain, TagEdit, TagError,
    TrackTags, cover_mime, fallback_meta, is_audio_file, read_file, read_file_tags, read_stream,
    write_file,
};
pub use watch::{LibraryWatcher, WatchEvent};

#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("library database is at schema version {found}, newer than this build ({supported})")]
    SchemaTooNew { found: u32, supported: u32 },
    #[error("cannot enable WAL journaling on the library database (mode is {0})")]
    NoWal(String),
    #[error("path is not valid UTF-8: {}", .0.display())]
    NonUtf8Path(PathBuf),
    #[error("not a folder: {}", .0.display())]
    NotADirectory(PathBuf),
    #[error("{} overlaps the library folder {}", .path.display(), .existing.display())]
    RootOverlaps { path: PathBuf, existing: PathBuf },
    #[error("a playlist needs a name")]
    EmptyPlaylistName,
    #[error("playlist {0} does not exist")]
    PlaylistNotFound(i64),
    #[error("file watcher error: {0}")]
    Watch(#[from] notify_debouncer_mini::notify::Error),
    #[error(transparent)]
    Tags(#[from] TagError),
}

/// A Google Drive folder or shared single file synced into the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRoot {
    pub id: i64,
    pub folder_id: String,
    pub name: String,
    /// `"public"` (zero-config or API key) or `"oauth"` (private Drive).
    pub auth_mode: String,
    /// `"folder"` or `"file"`.
    pub remote_kind: String,
    pub track_count: u32,
    pub added_at: i64,
}

/// A folder the library indexes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    pub id: i64,
    pub path: PathBuf,
    /// Follow symbolic links while scanning (they may lead outside the folder).
    pub follow_symlinks: bool,
}

/// One connection to the library database plus the art cache it fills.
///
/// Several `Library` values (for example the UI's and the watcher's) may share one database
/// file; SQLite's WAL mode lets them read concurrently and serialises writes.
pub struct Library {
    conn: Connection,
    art: ArtCache,
}

impl Library {
    /// Opens or creates the database at `db_path` (migrating it, with a backup, if it is
    /// older) and uses `art_dir` for cover thumbnails.
    pub fn open(
        db_path: impl AsRef<Path>,
        art_dir: impl Into<PathBuf>,
    ) -> Result<Self, LibraryError> {
        let db_path = db_path.as_ref();
        if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        Ok(Library {
            conn: schema::open(db_path)?,
            art: ArtCache::new(art_dir),
        })
    }

    /// Opens an existing database at `db_path` in read-only mode (never runs migrations or
    /// mutates WAL) and uses `art_dir` for cover thumbnails.
    pub fn open_read_only(
        db_path: impl AsRef<Path>,
        art_dir: impl Into<PathBuf>,
    ) -> Result<Self, LibraryError> {
        Ok(Library {
            conn: schema::open_read_only(db_path.as_ref())?,
            art: ArtCache::new(art_dir),
        })
    }

    pub fn art_cache(&self) -> &ArtCache {
        &self.art
    }

    /// Adds a folder to index; call [`scan`](Self::scan) afterwards. Adding a folder that is
    /// already a root updates its symlink setting. Nested roots are refused because every
    /// track must belong to exactly one root.
    pub fn add_root(
        &mut self,
        path: impl AsRef<Path>,
        follow_symlinks: bool,
    ) -> Result<Root, LibraryError> {
        let path = std::path::absolute(path.as_ref())?;
        if !path.is_dir() {
            return Err(LibraryError::NotADirectory(path));
        }
        let path_str = path_str(&path)?;
        for root in self.roots()? {
            if root.path != path && (root.path.starts_with(&path) || path.starts_with(&root.path)) {
                return Err(LibraryError::RootOverlaps {
                    path,
                    existing: root.path,
                });
            }
        }
        let id = self.conn.query_row(
            "INSERT INTO roots (path, follow_symlinks, added_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (path) DO UPDATE SET follow_symlinks = excluded.follow_symlinks
             RETURNING id",
            params![path_str, follow_symlinks, unix_now()],
            |row| row.get(0),
        )?;
        Ok(Root {
            id,
            path,
            follow_symlinks,
        })
    }

    /// Removes a root and everything indexed under it. Returns whether it existed.
    pub fn remove_root(&mut self, path: impl AsRef<Path>) -> Result<bool, LibraryError> {
        let path = std::path::absolute(path.as_ref())?;
        let path_str = path_str(&path)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(root_id): Option<i64> = tx
            .query_row("SELECT id FROM roots WHERE path = ?1", [path_str], |r| {
                r.get(0)
            })
            .optional()?
        else {
            return Ok(false);
        };
        let albums: Vec<i64> = {
            let mut stmt = tx.prepare("SELECT DISTINCT album_id FROM tracks WHERE root_id = ?1")?;
            stmt.query_map([root_id], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        };
        tx.execute("DELETE FROM roots WHERE id = ?1", [root_id])?;
        scan::refresh_albums(&tx, albums)?;
        let orphan_art = scan::delete_orphans(&tx)?;
        tx.commit()?;
        for hash in orphan_art {
            self.art.remove(&hash);
        }
        Ok(true)
    }

    pub fn roots(&self) -> Result<Vec<Root>, LibraryError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, path, follow_symlinks FROM roots
             WHERE source_kind = 'local'
             ORDER BY path",
        )?;
        let roots = stmt
            .query_map([], |row| {
                Ok(Root {
                    id: row.get(0)?,
                    path: PathBuf::from(row.get::<_, String>(1)?),
                    follow_symlinks: row.get(2)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(roots)
    }

    /// Adds an OAuth Google Drive folder to sync into the library. Adding an already-registered
    /// folder updates its display name.
    pub fn add_gdrive_root(
        &mut self,
        folder_id: &str,
        name: &str,
    ) -> Result<RemoteRoot, LibraryError> {
        self.add_gdrive_source(folder_id, name, "oauth", "folder")
    }

    /// Adds a Google Drive folder or shared single file with the specified auth mode
    /// (`"public"` or `"oauth"`) and remote kind (`"folder"` or `"file"`).
    pub fn add_gdrive_source(
        &mut self,
        remote_id: &str,
        name: &str,
        auth_mode: &str,
        remote_kind: &str,
    ) -> Result<RemoteRoot, LibraryError> {
        let virtual_root = format!("gdrive://folder/{remote_id}");
        let now = unix_now();
        let id: i64 = self.conn.query_row(
            "INSERT INTO roots (path, follow_symlinks, added_at, source_kind, remote_folder_id, display_name, auth_mode, remote_kind)
             VALUES (?1, 0, ?2, 'gdrive', ?3, ?4, ?5, ?6)
             ON CONFLICT (path) DO UPDATE SET
               display_name = excluded.display_name,
               auth_mode = excluded.auth_mode,
               remote_kind = excluded.remote_kind
             RETURNING id",
            params![virtual_root, now, remote_id, name, auth_mode, remote_kind],
            |row| row.get(0),
        )?;
        let track_count: u32 = self
            .conn
            .query_row(
                "SELECT count(*) FROM tracks WHERE root_id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        Ok(RemoteRoot {
            id,
            folder_id: remote_id.to_owned(),
            name: name.to_owned(),
            auth_mode: auth_mode.to_owned(),
            remote_kind: remote_kind.to_owned(),
            track_count,
            added_at: now,
        })
    }

    /// Removes a synced Google Drive folder and all tracks indexed under it.
    pub fn remove_gdrive_root(&mut self, folder_id: &str) -> Result<bool, LibraryError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(root_id): Option<i64> = tx
            .query_row(
                "SELECT id FROM roots WHERE source_kind = 'gdrive' AND remote_folder_id = ?1",
                [folder_id],
                |r| r.get(0),
            )
            .optional()?
        else {
            return Ok(false);
        };
        let albums: Vec<i64> = {
            let mut stmt = tx.prepare("SELECT DISTINCT album_id FROM tracks WHERE root_id = ?1")?;
            stmt.query_map([root_id], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        };
        tx.execute("DELETE FROM roots WHERE id = ?1", [root_id])?;
        scan::refresh_albums(&tx, albums)?;
        let orphan_art = scan::delete_orphans(&tx)?;
        tx.commit()?;
        for hash in orphan_art {
            self.art.remove(&hash);
        }
        Ok(true)
    }

    /// Lists all Google Drive folders/files registered in the library.
    pub fn gdrive_roots(&self) -> Result<Vec<RemoteRoot>, LibraryError> {
        let mut stmt = self.conn.prepare(
            "SELECT r.id, r.remote_folder_id, coalesce(r.display_name, r.remote_folder_id),
                    r.auth_mode, r.remote_kind,
                    (SELECT count(*) FROM tracks t WHERE t.root_id = r.id),
                    r.added_at
             FROM roots r
             WHERE r.source_kind = 'gdrive' AND r.remote_folder_id IS NOT NULL
             ORDER BY lower(coalesce(r.display_name, r.remote_folder_id))",
        )?;
        let roots = stmt
            .query_map([], |row| {
                Ok(RemoteRoot {
                    id: row.get(0)?,
                    folder_id: row.get(1)?,
                    name: row.get(2)?,
                    auth_mode: row.get(3)?,
                    remote_kind: row.get(4)?,
                    track_count: row.get(5)?,
                    added_at: row.get(6)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(roots)
    }

    /// Works out the colours of covers stored before colours were recorded, from their
    /// cached 300 px thumbnail. Covers whose thumbnail is missing or unreadable are left for
    /// the next rescan. Returns how many covers were updated.
    pub fn backfill_art_colors(&mut self) -> Result<usize, LibraryError> {
        let pending: Vec<String> = self
            .conn
            .prepare("SELECT hash FROM art WHERE colors IS NULL")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let mut updated = 0;
        for hash in pending {
            let path = self.art.thumbnail_path(&hash, THUMB_SIZES[0]);
            let Ok(image) = image::open(&path) else {
                continue;
            };
            self.conn.execute(
                "UPDATE art SET colors = ?1 WHERE hash = ?2",
                params![art::cover_colors(&image), hash],
            )?;
            updated += 1;
        }
        Ok(updated)
    }
}

pub(crate) fn path_str(path: &Path) -> Result<&str, LibraryError> {
    path.to_str()
        .ok_or_else(|| LibraryError::NonUtf8Path(path.to_path_buf()))
}

pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
