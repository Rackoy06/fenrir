//! SQLite schema and migrations. See docs/adr/0004 for the identity model.

use rusqlite::Connection;
use std::path::Path;

const MIGRATIONS: &[&str] = &[r#"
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
"#];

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
