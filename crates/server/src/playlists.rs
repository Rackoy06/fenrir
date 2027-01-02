//! Each person's own lists of films and episodes, in the order they want them.
//! What is in one is read through the ordinary item list (`?playlist=`), so it
//! shows nothing the person may no longer see.

use crate::api::{Failure, NOT_FOUND, Reply, Shared, User, require_item};
use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use fenrir_domain::api::{Marks, Playlist, PlaylistEdit};
use rusqlite::{Connection, OptionalExtension, params};

/// Longer than anyone plays through; a limit on what one request can store.
const LONGEST: usize = 500;

const TOO_LONG: Failure = Failure(StatusCode::BAD_REQUEST, "that playlist would be too long");

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/playlists", get(list).post(create))
        .route("/api/playlists/{id}", put(edit).delete(remove))
        .route("/api/playlists/{id}/items", post(add))
}

fn named(name: &str) -> Reply<&str> {
    let name = name.trim();
    match (1..=100).contains(&name.chars().count()) {
        true => Ok(name),
        false => Err(Failure(
            StatusCode::BAD_REQUEST,
            "give the playlist a name of up to 100 characters",
        )),
    }
}

fn owned(db: &Connection, user: &User, id: i64) -> Reply<()> {
    db.query_row(
        "SELECT 1 FROM playlists WHERE id = ?1 AND user_id = ?2",
        [id, user.id],
        |_| Ok(()),
    )
    .optional()?
    .ok_or(NOT_FOUND)
}

/// The items and whole shows picked, as items in playing order.
fn chosen(db: &Connection, user: &User, what: &Marks) -> Reply<Vec<i64>> {
    if what.items.len() + what.shows.len() > LONGEST {
        return Err(TOO_LONG);
    }
    let mut found = Vec::new();
    for item in &what.items {
        require_item(db, user, *item)?;
        found.push(*item);
    }
    let mut episodes = db.prepare(
        "SELECT i.id FROM items i LEFT JOIN item_meta m ON m.item_id = i.id
         WHERE i.library_id = ?1 AND COALESCE(m.show, i.series) = ?2
         ORDER BY m.season IS NULL, m.season = 0, m.season, m.episode,
             i.title COLLATE NOCASE, i.id
         LIMIT ?3",
    )?;
    for show in &what.shows {
        let ids = episodes
            .query_map(
                params![show.library, show.series, LONGEST as i64 + 1],
                |r| r.get::<_, i64>(0),
            )?
            .collect::<Result<Vec<_>, _>>()?;
        // Stop as soon as it is clear the whole would not fit.
        if found.len() + ids.len() > LONGEST {
            return Err(TOO_LONG);
        }
        for item in ids {
            require_item(db, user, item)?;
            found.push(item);
        }
    }
    Ok(found)
}

/// Adds to the end, leaving what is already there where it is.
fn append(db: &Connection, playlist: i64, items: &[i64]) -> Reply<()> {
    let mut add = db.prepare(
        "INSERT OR IGNORE INTO playlist_items (playlist_id, item_id, position)
         SELECT ?1, ?2, COALESCE(MAX(position), 0) + 1 FROM playlist_items
         WHERE playlist_id = ?1",
    )?;
    for item in items {
        add.execute([playlist, *item])?;
    }
    let length: usize = db.query_row(
        "SELECT COUNT(*) FROM playlist_items WHERE playlist_id = ?1",
        [playlist],
        |r| r.get::<_, i64>(0).map(|n| n as usize),
    )?;
    match length <= LONGEST {
        true => Ok(()),
        false => Err(TOO_LONG),
    }
}

async fn list(State(app): State<Shared>, user: User) -> Reply<Json<Vec<Playlist>>> {
    let db = app.db();
    let found = db
        .prepare(
            "SELECT p.id, p.name,
                 (SELECT COUNT(*) FROM playlist_items i WHERE i.playlist_id = p.id)
             FROM playlists p WHERE p.user_id = ?1 ORDER BY p.name COLLATE NOCASE, p.id",
        )?
        .query_map([user.id], |r| {
            Ok(Playlist {
                id: r.get(0)?,
                name: r.get(1)?,
                count: r.get(2)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(Json(found))
}

async fn create(
    State(app): State<Shared>,
    user: User,
    Json(body): Json<PlaylistEdit>,
) -> Reply<StatusCode> {
    let name = named(body.name.as_deref().unwrap_or_default())?.to_owned();
    let mut db = app.db();
    let tx = db.transaction()?;
    let items = chosen(&tx, &user, &body.add.unwrap_or_default())?;
    tx.execute(
        "INSERT INTO playlists (user_id, name) VALUES (?1, ?2)",
        params![user.id, name],
    )?;
    append(&tx, tx.last_insert_rowid(), &items)?;
    tx.commit()?;
    Ok(StatusCode::CREATED)
}

async fn add(
    State(app): State<Shared>,
    user: User,
    UrlPath(id): UrlPath<i64>,
    Json(body): Json<Marks>,
) -> Reply<StatusCode> {
    let mut db = app.db();
    let tx = db.transaction()?;
    owned(&tx, &user, id)?;
    let items = chosen(&tx, &user, &body)?;
    append(&tx, id, &items)?;
    tx.commit()?;
    Ok(StatusCode::NO_CONTENT)
}

/// Renames, takes one item out, or moves one a place.
async fn edit(
    State(app): State<Shared>,
    user: User,
    UrlPath(id): UrlPath<i64>,
    Json(body): Json<PlaylistEdit>,
) -> Reply<StatusCode> {
    let mut db = app.db();
    let tx = db.transaction()?;
    owned(&tx, &user, id)?;
    if let Some(name) = &body.name {
        tx.execute(
            "UPDATE playlists SET name = ?2 WHERE id = ?1",
            params![id, named(name)?],
        )?;
    }
    if let Some(item) = body.remove {
        tx.execute(
            "DELETE FROM playlist_items WHERE playlist_id = ?1 AND item_id = ?2",
            [id, item],
        )?;
    }
    if let Some(item) = body.raise {
        let mut order: Vec<i64> = tx
            .prepare("SELECT item_id FROM playlist_items WHERE playlist_id = ?1 ORDER BY position")?
            .query_map([id], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        // Moves above the one before it that this person can see.
        if let Some(at) = order.iter().position(|i| *i == item)
            && let Some(above) = order[..at]
                .iter()
                .rposition(|other| require_item(&tx, &user, *other).is_ok())
        {
            let moved = order.remove(at);
            order.insert(above, moved);
            for (position, item) in order.iter().enumerate() {
                tx.execute(
                    "UPDATE playlist_items SET position = ?3
                     WHERE playlist_id = ?1 AND item_id = ?2",
                    params![id, item, position as i64 + 1],
                )?;
            }
        }
    }
    tx.commit()?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(
    State(app): State<Shared>,
    user: User,
    UrlPath(id): UrlPath<i64>,
) -> Reply<StatusCode> {
    let db = app.db();
    owned(&db, &user, id)?;
    db.execute("DELETE FROM playlists WHERE id = ?1", [id])?;
    Ok(StatusCode::NO_CONTENT)
}
