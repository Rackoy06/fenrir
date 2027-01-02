//! The people who use a server, what each may see, their passwords and the
//! devices they are signed in on.

use crate::api::{
    Admin, App, Failure, NOT_FOUND, Reply, Shared, User, hash, password_work, throttle, validate,
};
use crate::auth;
use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use fenrir_domain::api::*;
use rusqlite::{Connection, OptionalExtension, params};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/users", get(people).post(create))
        .route("/api/users/{id}", put(edit).delete(remove))
        .route("/api/password", put(change_password))
        .route("/api/devices", get(devices).delete(sign_out_others))
        .route("/api/devices/{id}", axum::routing::delete(sign_out))
}

async fn people(State(app): State<Shared>, _: Admin) -> Reply<Json<Vec<Member>>> {
    let db = app.db();
    let mut found: Vec<Member> = db
        .prepare("SELECT id, username, is_admin FROM users ORDER BY NOT is_admin, username")?
        .query_map([], |r| {
            Ok(Member {
                id: r.get(0)?,
                username: r.get(1)?,
                is_admin: r.get(2)?,
                library_ids: Vec::new(),
            })
        })?
        .collect::<Result<_, _>>()?;
    let mut allowed = db.prepare("SELECT library_id FROM user_libraries WHERE user_id = ?1")?;
    for person in &mut found {
        person.library_ids = allowed
            .query_map([person.id], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
    }
    Ok(Json(found))
}

fn allow(db: &Connection, user: i64, libraries: &[i64]) -> Reply<()> {
    db.execute("DELETE FROM user_libraries WHERE user_id = ?1", [user])?;
    for library in libraries {
        db.execute(
            "INSERT INTO user_libraries (user_id, library_id) VALUES (?1, ?2)",
            params![user, library],
        )
        .map_err(|_| Failure(StatusCode::BAD_REQUEST, "unknown or repeated library"))?;
    }
    Ok(())
}

async fn create(
    State(app): State<Shared>,
    _: Admin,
    Json(body): Json<NewMember>,
) -> Reply<StatusCode> {
    validate(&body.username, &body.password)?;
    let password_hash = hash(&app, body.password).await?;
    let mut db = app.db();
    let tx = db.transaction()?;
    tx.execute(
        "INSERT INTO users (username, password_hash, is_admin) VALUES (?1, ?2, 0)",
        params![body.username, password_hash],
    )
    .map_err(|_| Failure(StatusCode::CONFLICT, "username is taken"))?;
    let user = tx.last_insert_rowid();
    allow(&tx, user, &body.library_ids)?;
    tx.commit()?;
    Ok(StatusCode::CREATED)
}

/// Someone who is not the administrator asking; the administrator's own
/// account is changed only by its owner.
fn ordinary(db: &Connection, id: i64) -> Reply<()> {
    let admin: Option<bool> = db
        .query_row("SELECT is_admin FROM users WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    match admin {
        Some(false) => Ok(()),
        Some(true) => Err(Failure(
            StatusCode::BAD_REQUEST,
            "the administrator's account cannot be changed here",
        )),
        None => Err(NOT_FOUND),
    }
}

async fn edit(
    State(app): State<Shared>,
    _: Admin,
    UrlPath(id): UrlPath<i64>,
    Json(body): Json<MemberEdit>,
) -> Reply<StatusCode> {
    ordinary(&app.db(), id)?;
    let password_hash = match body.password {
        Some(password) => {
            validate("unchanged", &password)?;
            Some(hash(&app, password).await?)
        }
        None => None,
    };
    let mut db = app.db();
    let tx = db.transaction()?;
    ordinary(&tx, id)?;
    if let Some(libraries) = &body.library_ids {
        allow(&tx, id, libraries)?;
    }
    if let Some(password_hash) = password_hash {
        tx.execute(
            "UPDATE users SET password_hash = ?2 WHERE id = ?1",
            params![id, password_hash],
        )?;
        // Whoever knew the old one is signed out.
        tx.execute("DELETE FROM sessions WHERE user_id = ?1", [id])?;
    }
    tx.commit()?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(
    State(app): State<Shared>,
    _: Admin,
    UrlPath(id): UrlPath<i64>,
) -> Reply<StatusCode> {
    let db = app.db();
    ordinary(&db, id)?;
    db.execute("DELETE FROM users WHERE id = ?1", [id])?;
    Ok(StatusCode::NO_CONTENT)
}

async fn change_password(
    State(app): State<Shared>,
    user: User,
    Json(body): Json<PasswordChange>,
) -> Reply<StatusCode> {
    let wrong = Failure(StatusCode::BAD_REQUEST, "that is not your current password");
    if body.current.len() > 256 {
        return Err(wrong);
    }
    validate("unchanged", &body.new)?;
    // Guessing from a signed-in device is limited like signing in.
    let key = format!("password:{}", user.id);
    throttle(&app, &key)?;
    let stored: String = app.db().query_row(
        "SELECT password_hash FROM users WHERE id = ?1",
        [user.id],
        |r| r.get(0),
    )?;
    if !password_work(&app, move || auth::verify_password(&body.current, &stored)).await? {
        return Err(wrong);
    }
    forget_attempts(&app, &key);
    let password_hash = hash(&app, body.new).await?;
    let db = app.db();
    db.execute(
        "UPDATE users SET password_hash = ?2 WHERE id = ?1",
        params![user.id, password_hash],
    )?;
    db.execute(
        "DELETE FROM sessions WHERE user_id = ?1 AND token_hash != ?2",
        params![user.id, user.session],
    )?;
    Ok(StatusCode::NO_CONTENT)
}

fn forget_attempts(app: &App, key: &str) {
    app.clear_attempts(key);
}

/// A browser's long description of itself, in a few words.
pub fn device_name(agent: &str) -> String {
    let pick = |known: &[(&str, &'static str)]| {
        known
            .iter()
            .find(|(sign, _)| agent.contains(sign))
            .map(|(_, name)| *name)
    };
    // Order matters: most browsers also claim to be others.
    let browser = pick(&[
        ("Edg/", "Edge"),
        ("OPR/", "Opera"),
        ("Firefox/", "Firefox"),
        ("Chrome/", "Chrome"),
        ("CriOS/", "Chrome"),
        ("Safari/", "Safari"),
    ]);
    let system = pick(&[
        ("iPhone", "iPhone"),
        ("iPad", "iPad"),
        ("Android", "Android"),
        ("Windows", "Windows"),
        ("Mac OS", "Mac"),
        ("Linux", "Linux"),
    ]);
    match (browser, system) {
        (Some(browser), Some(system)) => format!("{browser} on {system}"),
        (Some(one), None) | (None, Some(one)) => one.to_owned(),
        (None, None) => "Fenrir app or another device".to_owned(),
    }
}

async fn devices(State(app): State<Shared>, user: User) -> Reply<Json<Vec<Device>>> {
    let db = app.db();
    let found = db
        .prepare(
            "SELECT rowid, COALESCE(device, 'Signed in before devices were noted'),
                 COALESCE(seen, 0), token_hash = ?2
             FROM sessions WHERE user_id = ?1 AND expires_at > unixepoch()
             ORDER BY token_hash != ?2, seen DESC",
        )?
        .query_map(params![user.id, user.session], |r| {
            Ok(Device {
                id: r.get(0)?,
                name: r.get(1)?,
                seen: r.get(2)?,
                current: r.get(3)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(Json(found))
}

async fn sign_out(
    State(app): State<Shared>,
    user: User,
    UrlPath(id): UrlPath<i64>,
) -> Reply<StatusCode> {
    app.db().execute(
        "DELETE FROM sessions WHERE rowid = ?1 AND user_id = ?2",
        params![id, user.id],
    )?;
    Ok(StatusCode::NO_CONTENT)
}

async fn sign_out_others(State(app): State<Shared>, user: User) -> Reply<StatusCode> {
    app.db().execute(
        "DELETE FROM sessions WHERE user_id = ?1 AND token_hash != ?2",
        params![user.id, user.session],
    )?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    #[test]
    fn devices_are_named_in_a_few_words() {
        let edge = "Mozilla/5.0 (Windows NT 10.0) AppleWebKit Chrome/120 Safari/537 Edg/120";
        assert_eq!(super::device_name(edge), "Edge on Windows");
        let phone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18) AppleWebKit Version/18 Safari/604";
        assert_eq!(super::device_name(phone), "Safari on iPhone");
        assert_eq!(super::device_name(""), "Fenrir app or another device");
    }
}
