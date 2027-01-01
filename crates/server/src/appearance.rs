//! Each viewer's colours, kept on the server so they follow the account,
//! unless the administrator has turned that off.

use crate::api::{Failure, Reply, Shared, User};
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use fenrir_domain::api::*;
use rusqlite::{Connection, OptionalExtension, params};

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/appearance", get(read).put(save))
}

/// On unless the administrator said otherwise.
pub fn synced(db: &Connection) -> rusqlite::Result<bool> {
    let value: Option<i64> = db
        .query_row(
            "SELECT value FROM settings WHERE key = 'sync_appearance'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(value != Some(0))
}

async fn read(State(app): State<Shared>, user: User) -> Reply<Json<SyncedAppearance>> {
    let db = app.db();
    let sync = synced(&db)?;
    let stored: Option<String> = db
        .query_row(
            "SELECT colours FROM appearance WHERE user_id = ?1",
            [user.id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(Json(SyncedAppearance {
        sync,
        appearance: stored
            .filter(|_| sync)
            .and_then(|json| serde_json::from_str(&json).ok()),
    }))
}

async fn save(
    State(app): State<Shared>,
    user: User,
    Json(appearance): Json<Appearance>,
) -> Reply<StatusCode> {
    if !appearance.is_valid() {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "colours are written like #1a2b3c",
        ));
    }
    let db = app.db();
    if synced(&db)? {
        let json = serde_json::to_string(&appearance).unwrap_or_default();
        db.execute(
            "INSERT INTO appearance (user_id, colours) VALUES (?1, ?2)
             ON CONFLICT (user_id) DO UPDATE SET colours = excluded.colours",
            params![user.id, json],
        )?;
    }
    Ok(StatusCode::NO_CONTENT)
}
