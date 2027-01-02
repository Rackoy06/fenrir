//! SQLite schema and migrations. See docs/adr/0004 for the identity model.

use rusqlite::Connection;
use std::path::Path;

const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    username TEXT NOT NULL UNIQUE COLLATE NOCASE,
    password_hash TEXT NOT NULL,
    is_admin INTEGER NOT NULL
);
CREATE TABLE sessions (
    token_hash TEXT PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    expires_at INTEGER NOT NULL
);
CREATE TABLE libraries (id INTEGER PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE);
CREATE TABLE user_libraries (
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    library_id INTEGER NOT NULL REFERENCES libraries ON DELETE CASCADE,
    PRIMARY KEY (user_id, library_id)
);
CREATE TABLE items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    library_id INTEGER NOT NULL REFERENCES libraries ON DELETE CASCADE,
    title TEXT NOT NULL,
    series TEXT
);
CREATE INDEX items_library ON items (library_id, series, title);
CREATE TABLE editions (id INTEGER PRIMARY KEY AUTOINCREMENT);
CREATE TABLE edition_items (
    edition_id INTEGER NOT NULL REFERENCES editions ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES items ON DELETE CASCADE,
    PRIMARY KEY (edition_id, item_id)
);
CREATE INDEX edition_items_item ON edition_items (item_id);
CREATE TABLE files (
    id INTEGER PRIMARY KEY,
    library_id INTEGER NOT NULL REFERENCES libraries ON DELETE CASCADE,
    edition_id INTEGER NOT NULL REFERENCES editions,
    rel_path TEXT NOT NULL,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    fingerprint TEXT NOT NULL,
    present INTEGER NOT NULL,
    UNIQUE (library_id, rel_path)
);
CREATE INDEX files_edition ON files (edition_id);
CREATE TABLE watched (
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES items ON DELETE CASCADE,
    watched INTEGER NOT NULL,
    PRIMARY KEY (user_id, item_id)
);
CREATE TABLE resume (
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    edition_id INTEGER NOT NULL REFERENCES editions ON DELETE CASCADE,
    position_ms INTEGER NOT NULL,
    PRIMARY KEY (user_id, edition_id)
);
"#,
    // Movies, TV and Anime always exist. A path beginning with ':' means no folder
    // has been chosen yet (real paths are absolute), which avoids rebuilding the
    // table and cascading its rows away.
    r#"
ALTER TABLE libraries ADD COLUMN kind TEXT NOT NULL DEFAULT 'custom';
UPDATE libraries SET kind = 'movies', name = 'Movies'
    WHERE id = (SELECT MIN(id) FROM libraries WHERE lower(name) = 'movies');
UPDATE libraries SET kind = 'tv', name = 'TV'
    WHERE id = (SELECT MIN(id) FROM libraries WHERE lower(name) = 'tv');
UPDATE libraries SET kind = 'anime', name = 'Anime'
    WHERE id = (SELECT MIN(id) FROM libraries WHERE lower(name) = 'anime');
INSERT INTO libraries (name, path, kind) SELECT 'Movies', ':movies', 'movies'
    WHERE NOT EXISTS (SELECT 1 FROM libraries WHERE kind = 'movies');
INSERT INTO libraries (name, path, kind) SELECT 'TV', ':tv', 'tv'
    WHERE NOT EXISTS (SELECT 1 FROM libraries WHERE kind = 'tv');
INSERT INTO libraries (name, path, kind) SELECT 'Anime', ':anime', 'anime'
    WHERE NOT EXISTS (SELECT 1 FROM libraries WHERE kind = 'anime');
CREATE TABLE library_prefs (
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    library_id INTEGER NOT NULL REFERENCES libraries ON DELETE CASCADE,
    position INTEGER NOT NULL,
    hidden INTEGER NOT NULL,
    PRIMARY KEY (user_id, library_id)
);
"#,
    // A library can have several folders. `libraries.path` is no longer used.
    r#"
CREATE TABLE folders (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    library_id INTEGER NOT NULL REFERENCES libraries ON DELETE CASCADE,
    path TEXT NOT NULL UNIQUE
);
INSERT INTO folders (library_id, path)
    SELECT id, path FROM libraries WHERE substr(path, 1, 1) != ':';
CREATE TABLE files_new (
    id INTEGER PRIMARY KEY,
    library_id INTEGER NOT NULL REFERENCES libraries ON DELETE CASCADE,
    folder_id INTEGER NOT NULL REFERENCES folders ON DELETE CASCADE,
    edition_id INTEGER NOT NULL REFERENCES editions,
    rel_path TEXT NOT NULL,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    fingerprint TEXT NOT NULL,
    present INTEGER NOT NULL,
    UNIQUE (folder_id, rel_path)
);
INSERT INTO files_new
    SELECT f.id, f.library_id, fo.id, f.edition_id, f.rel_path, f.size, f.mtime, f.fingerprint, f.present
    FROM files f JOIN folders fo ON fo.library_id = f.library_id;
DROP TABLE files;
ALTER TABLE files_new RENAME TO files;
CREATE INDEX files_edition ON files (edition_id);
CREATE INDEX files_library ON files (library_id);
"#,
    r#"
CREATE TABLE settings (key TEXT PRIMARY KEY, value INTEGER NOT NULL);
"#,
    r#"
ALTER TABLE libraries ADD COLUMN media TEXT NOT NULL DEFAULT 'other';
UPDATE libraries SET media = kind WHERE kind != 'custom';
"#,
    r#"
CREATE TABLE item_meta (
    item_id INTEGER PRIMARY KEY REFERENCES items ON DELETE CASCADE,
    tmdb_id INTEGER,
    title TEXT,
    year INTEGER,
    overview TEXT,
    poster TEXT,
    season INTEGER,
    episode INTEGER,
    rating REAL,
    cast_json TEXT
);
CREATE TABLE show_meta (
    library_id INTEGER NOT NULL REFERENCES libraries ON DELETE CASCADE,
    series TEXT NOT NULL,
    tmdb_id INTEGER,
    title TEXT,
    year INTEGER,
    overview TEXT,
    poster TEXT,
    rating REAL,
    cast_json TEXT,
    PRIMARY KEY (library_id, series)
);
CREATE TABLE secrets (key TEXT PRIMARY KEY, value TEXT NOT NULL);
"#,
    // Shoko. `show` overrides the folder as what an item belongs to.
    r#"
CREATE TABLE shoko_links (
    library_id INTEGER PRIMARY KEY REFERENCES libraries ON DELETE CASCADE,
    url TEXT NOT NULL,
    api_key TEXT NOT NULL,
    use_groups INTEGER NOT NULL DEFAULT 1,
    error TEXT
);
ALTER TABLE item_meta ADD COLUMN source TEXT;
ALTER TABLE item_meta ADD COLUMN show TEXT;
ALTER TABLE item_meta ADD COLUMN season_title TEXT;
ALTER TABLE item_meta ADD COLUMN edited INTEGER NOT NULL DEFAULT 0;
ALTER TABLE show_meta ADD COLUMN edited INTEGER NOT NULL DEFAULT 0;
"#,
    // For recommendations. Both are comma-separated; NULL means never asked.
    r#"
ALTER TABLE item_meta ADD COLUMN genres TEXT;
ALTER TABLE item_meta ADD COLUMN similar TEXT;
ALTER TABLE show_meta ADD COLUMN genres TEXT;
ALTER TABLE show_meta ADD COLUMN similar TEXT;
"#,
    // Continue Watching needs to know when; Collections need the film series.
    r#"
ALTER TABLE resume ADD COLUMN updated_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE watched ADD COLUMN updated_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE item_meta ADD COLUMN collection TEXT;
ALTER TABLE item_meta ADD COLUMN collection_poster TEXT;
"#,
    // Audio and subtitles picked, per show or film.
    r#"
CREATE TABLE track_choice (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    scope TEXT NOT NULL,
    audio TEXT,
    subtitle TEXT,
    PRIMARY KEY (user_id, scope)
);
"#,
    // Each viewer's colours.
    r#"
CREATE TABLE appearance (
    user_id INTEGER PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    colours TEXT NOT NULL
);
"#,
    // Finding a show's episodes by the name Shoko or TMDB gave it.
    r#"
CREATE INDEX item_meta_show ON item_meta (show);
"#,
    // How long a part-watched film is, for its progress bar.
    r#"
ALTER TABLE resume ADD COLUMN duration_ms INTEGER NOT NULL DEFAULT 0;
"#,
    // A poster for each season of a show.
    r#"
CREATE TABLE season_meta (
    library_id INTEGER NOT NULL REFERENCES libraries ON DELETE CASCADE,
    series TEXT NOT NULL,
    season INTEGER NOT NULL,
    poster TEXT NOT NULL,
    PRIMARY KEY (library_id, series, season)
);
"#,
    // Hiding anime filler: which episodes it is, and who does not want it.
    r#"
ALTER TABLE item_meta ADD COLUMN filler INTEGER NOT NULL DEFAULT 0;
CREATE TABLE user_prefs (
    user_id INTEGER PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    hide_filler INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE filler_lists (
    path TEXT PRIMARY KEY,
    found TEXT NOT NULL,
    fetched_at INTEGER NOT NULL
);
"#,
    // The devices each person is signed in on.
    r#"
ALTER TABLE sessions ADD COLUMN device TEXT;
ALTER TABLE sessions ADD COLUMN seen INTEGER;
"#,
    // A name for each session that is never given to another.
    r#"
ALTER TABLE sessions ADD COLUMN public_id TEXT;
UPDATE sessions SET public_id = lower(hex(randomblob(8)));
"#,
    // Where intros and credits are, and which episodes have been listened to.
    r#"
CREATE TABLE segments (
    item_id INTEGER NOT NULL REFERENCES items ON DELETE CASCADE,
    source TEXT NOT NULL,
    kind TEXT NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    PRIMARY KEY (item_id, source, kind)
);
CREATE TABLE segment_done (
    item_id INTEGER PRIMARY KEY REFERENCES items ON DELETE CASCADE,
    size INTEGER NOT NULL,
    peers INTEGER NOT NULL
);
ALTER TABLE user_prefs ADD COLUMN skip_intro TEXT NOT NULL DEFAULT 'ask';
ALTER TABLE user_prefs ADD COLUMN skip_credits TEXT NOT NULL DEFAULT 'ask';
"#,
    // A replaced file of the same size still has to be listened to again.
    r#"
ALTER TABLE segment_done ADD COLUMN mtime INTEGER NOT NULL DEFAULT 0;
"#,
    // When something was unmarked in bulk, so older history is not brought back.
    r#"
CREATE TABLE unmarked (
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES items ON DELETE CASCADE,
    at INTEGER NOT NULL,
    PRIMARY KEY (user_id, item_id)
);
"#,
    // Playlists.
    r#"
CREATE TABLE playlists (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    name TEXT NOT NULL
);
CREATE TABLE playlist_items (
    playlist_id INTEGER NOT NULL REFERENCES playlists ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES items ON DELETE CASCADE,
    position INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, item_id)
);
"#,
    // Ratings by name. A NULL number has not been looked for; an empty one is none.
    r#"
ALTER TABLE item_meta ADD COLUMN imdb_id TEXT;
ALTER TABLE show_meta ADD COLUMN imdb_id TEXT;
-- A poster the administrator picked, which fetching leaves alone.
ALTER TABLE item_meta ADD COLUMN own_poster INTEGER NOT NULL DEFAULT 0;
ALTER TABLE show_meta ADD COLUMN own_poster INTEGER NOT NULL DEFAULT 0;
-- Ratings a viewer would rather not see.
ALTER TABLE user_prefs ADD COLUMN hide_imdb INTEGER NOT NULL DEFAULT 0;
ALTER TABLE user_prefs ADD COLUMN hide_tomatoes INTEGER NOT NULL DEFAULT 0;
ALTER TABLE user_prefs ADD COLUMN hide_other_ratings INTEGER NOT NULL DEFAULT 0;
CREATE TABLE scores (
    imdb_id TEXT PRIMARY KEY,
    imdb REAL,
    tomatoes INTEGER,
    imdb_at INTEGER NOT NULL DEFAULT 0,
    omdb_at INTEGER NOT NULL DEFAULT 0
);
"#,
];

/// How many changes of layout this version knows.
pub fn versions() -> usize {
    MIGRATIONS.len()
}

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    migrate(Connection::open(path)?)
}

fn migrate(mut conn: Connection) -> rusqlite::Result<Connection> {
    conn.execute_batch(
        "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 5000;",
    )?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > MIGRATIONS.len() as i64 {
        return Err(rusqlite::Error::InvalidParameterName(
            "database was written by a newer Fenrir; refusing to open it".into(),
        ));
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", index as i64 + 1)?;
        tx.commit()?;
    }
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrading_keeps_existing_libraries_and_history() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 1;
             INSERT INTO users VALUES (1, 'a', 'x', 1);
             INSERT INTO libraries VALUES (1, 'Library', '/media');
             INSERT INTO libraries VALUES (2, 'anime', '/anime');
             INSERT INTO items (id, library_id, title) VALUES (1, 1, 'Film');
             INSERT INTO watched VALUES (1, 1, 1);
             INSERT INTO editions VALUES (1);
             INSERT INTO edition_items VALUES (1, 1);
             INSERT INTO files VALUES (1, 1, 1, 'Film.mkv', 1, 1, 'f', 1);",
        )
        .unwrap();
        let conn = migrate(conn).unwrap();
        let all: String = conn
            .query_row(
                "SELECT group_concat(name || ':' || kind || ':' || path, ',')
                 FROM (SELECT * FROM libraries ORDER BY id)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            all,
            "Library:custom:/media,Anime:anime:/anime,Movies:movies::movies,TV:tv::tv"
        );
        let watched: i64 = conn
            .query_row("SELECT COUNT(*) FROM watched", [], |r| r.get(0))
            .unwrap();
        assert_eq!(watched, 1);
        let folder: String = conn
            .query_row(
                "SELECT fo.path FROM files f JOIN folders fo ON fo.id = f.folder_id",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(folder, "/media");
    }
}
