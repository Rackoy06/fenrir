use crate::{api, db};
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use tower::ServiceExt;

struct Server {
    app: api::Shared,
    router: Router,
    _data: tempfile::TempDir,
    media: tempfile::TempDir,
}

fn server() -> Server {
    let data = tempfile::tempdir().unwrap();
    let app = api::App::new(
        db::open(&data.path().join("t.db")).unwrap(),
        data.path().join("transcode"),
    );
    Server {
        router: api::router(app.clone(), None),
        app,
        _data: data,
        media: tempfile::tempdir().unwrap(),
    }
}

impl Server {
    async fn call(&self, method: &str, uri: &str, token: &str, body: Value) -> (StatusCode, Value) {
        let mut request = Request::builder().method(method).uri(uri);
        if !token.is_empty() {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let body = if body.is_null() {
            Body::empty()
        } else {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(body.to_string())
        };
        let response = self
            .router
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn range(&self, uri: &str, range: &str) -> (StatusCode, Vec<u8>) {
        let request = Request::get(uri)
            .header(header::RANGE, range)
            .body(Body::empty())
            .unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        (
            status,
            response
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
    }

    async fn admin(&self) -> String {
        let (status, session) = self
            .call(
                "POST",
                "/api/setup",
                "",
                json!({"username": "admin", "password": "correct horse"}),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        session["token"].as_str().unwrap().into()
    }

    fn write(&self, name: &str, content: &[u8]) {
        let path = self.media.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    async fn library(&self, token: &str, path: &Path) -> i64 {
        let (status, library) = self
            .call(
                "POST",
                "/api/libraries",
                token,
                json!({"name": "Shows", "path": path}),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        library["id"].as_i64().unwrap()
    }

    async fn scan(&self, token: &str, id: i64) -> Value {
        let (status, report) = self
            .call(
                "POST",
                &format!("/api/libraries/{id}/scan"),
                token,
                Value::Null,
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        report
    }

    async fn items(&self, token: &str) -> Vec<Value> {
        let (_, page) = self.call("GET", "/api/items", token, Value::Null).await;
        page["items"].as_array().unwrap().clone()
    }
}

#[tokio::test]
async fn first_account_is_the_admin_and_setup_happens_once() {
    let s = server();
    let body = |name: &str| json!({"username": name, "password": "long enough pw"});
    let (status, session) = s.call("POST", "/api/setup", "", body("a")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(session["is_admin"], true);
    assert_eq!(
        s.call("POST", "/api/setup", "", body("b")).await.0,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn repeated_bad_logins_are_limited() {
    let s = server();
    s.admin().await;
    let bad = json!({"username": "admin", "password": "wrong password"});
    for _ in 0..5 {
        assert_eq!(
            s.call("POST", "/api/login", "", bad.clone()).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        s.call("POST", "/api/login", "", bad).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn watch_state_survives_rename_and_outage() {
    let s = server();
    let token = s.admin().await;
    s.write("Show/e1.mkv", b"episode one");
    s.write("Show/e2.mkv", b"episode two!");
    s.write("Show/notes.txt", b"ignored");
    let library = s.library(&token, s.media.path()).await;
    assert_eq!(s.scan(&token, library).await["added"], 2);

    let first = s.items(&token).await[0]["id"].as_i64().unwrap();
    let progress = json!({"position_ms": 1234, "watched": true});
    assert_eq!(
        s.call(
            "PUT",
            &format!("/api/items/{first}/progress"),
            &token,
            progress
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let (_, counts) = s.call("GET", "/api/series", &token, Value::Null).await;
    assert_eq!(
        (counts[0]["total"].as_i64(), counts[0]["unwatched"].as_i64()),
        (Some(2), Some(1))
    );

    fs::rename(
        s.media.path().join("Show/e1.mkv"),
        s.media.path().join("Show/renamed.mkv"),
    )
    .unwrap();
    let report = s.scan(&token, library).await;
    assert_eq!(
        (report["moved"].as_i64(), report["added"].as_i64()),
        (Some(1), Some(0))
    );
    let item = s
        .items(&token)
        .await
        .into_iter()
        .find(|i| i["id"] == first)
        .unwrap();
    assert_eq!(
        (item["watched"].as_bool(), item["position_ms"].as_i64()),
        (Some(true), Some(1234))
    );

    // The file vanishes, then returns: same item, same state.
    let path = s.media.path().join("Show/renamed.mkv");
    fs::remove_file(&path).unwrap();
    assert_eq!(s.scan(&token, library).await["missing"], 1);
    assert_eq!(s.items(&token).await.len(), 1);
    s.write("Show/renamed.mkv", b"episode one");
    s.scan(&token, library).await;
    let item = s
        .items(&token)
        .await
        .into_iter()
        .find(|i| i["id"] == first)
        .unwrap();
    assert_eq!(item["watched"].as_bool(), Some(true));
}

#[tokio::test]
async fn unreadable_root_changes_nothing() {
    let s = server();
    let token = s.admin().await;
    let root = s.media.path().join("mount");
    s.write("mount/a.mkv", b"a");
    let library = s.library(&token, &root).await;
    s.scan(&token, library).await;
    fs::rename(&root, s.media.path().join("unmounted")).unwrap();
    let (status, _) = s
        .call(
            "POST",
            &format!("/api/libraries/{library}/scan"),
            &token,
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(s.items(&token).await.len(), 1);
}

#[tokio::test]
async fn swapped_paths_follow_content() {
    let s = server();
    let token = s.admin().await;
    s.write("a.mkv", b"first");
    s.write("b.mkv", b"second file");
    let library = s.library(&token, s.media.path()).await;
    s.scan(&token, library).await;
    let dir = s.media.path();
    fs::rename(dir.join("a.mkv"), dir.join("tmp")).unwrap();
    fs::rename(dir.join("b.mkv"), dir.join("a.mkv")).unwrap();
    fs::rename(dir.join("tmp"), dir.join("b.mkv")).unwrap();
    let report = s.scan(&token, library).await;
    assert_eq!(
        (report["moved"].as_i64(), report["added"].as_i64()),
        (Some(2), Some(0))
    );
}

#[tokio::test]
async fn streaming_supports_ranges_and_respects_library_access() {
    let s = server();
    let admin = s.admin().await;
    s.write("film.mp4", b"0123456789");
    let library = s.library(&admin, s.media.path()).await;
    s.scan(&admin, library).await;
    let id = s.items(&admin).await[0]["id"].as_i64().unwrap();
    let ticket_uri = format!("/api/items/{id}/ticket");

    assert_eq!(
        s.call("GET", "/api/items", "", Value::Null).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (_, ticket) = s.call("POST", &ticket_uri, &admin, Value::Null).await;
    let url = ticket["url"].as_str().unwrap();
    assert_eq!(
        s.range(url, "bytes=2-5").await,
        (StatusCode::PARTIAL_CONTENT, b"2345".to_vec())
    );

    let user = json!({"username": "guest", "password": "guest password", "library_ids": []});
    assert_eq!(
        s.call("POST", "/api/users", &admin, user).await.0,
        StatusCode::CREATED
    );
    let (_, session) = s
        .call(
            "POST",
            "/api/login",
            "",
            json!({"username": "guest", "password": "guest password"}),
        )
        .await;
    let guest = session["token"].as_str().unwrap();
    assert!(s.items(guest).await.is_empty());
    assert_eq!(
        s.call("POST", &ticket_uri, guest, Value::Null).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        s.call(
            "POST",
            "/api/libraries",
            guest,
            json!({"name": "x", "path": "."})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );

    assert_eq!(
        s.call("POST", "/api/logout", &admin, Value::Null).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(s.range(url, "bytes=0-1").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn duplicates_are_never_guessed_at() {
    let s = server();
    let token = s.admin().await;
    s.write("a.mkv", b"same bytes");
    s.write("b.mkv", b"same bytes");
    let library = s.library(&token, s.media.path()).await;
    s.scan(&token, library).await;
    assert_eq!(s.items(&token).await.len(), 2);

    let dir = s.media.path();
    fs::rename(dir.join("a.mkv"), dir.join("c.mkv")).unwrap();
    fs::rename(dir.join("b.mkv"), dir.join("d.mkv")).unwrap();
    let report = s.scan(&token, library).await;
    assert_eq!(
        (report["moved"].as_i64(), report["added"].as_i64()),
        (Some(0), Some(2))
    );
}

#[tokio::test]
async fn differing_middles_are_different_files() {
    let s = server();
    let token = s.admin().await;
    let mut data = vec![0u8; 512 * 1024];
    s.write("a.mkv", &data);
    let library = s.library(&token, s.media.path()).await;
    s.scan(&token, library).await;
    fs::remove_file(s.media.path().join("a.mkv")).unwrap();
    data[256 * 1024] = 1;
    s.write("b.mkv", &data);
    let report = s.scan(&token, library).await;
    assert_eq!(
        (report["moved"].as_i64(), report["added"].as_i64()),
        (Some(0), Some(1))
    );
}

#[tokio::test]
async fn replaced_file_keeps_watched_but_not_resume_position() {
    let s = server();
    let token = s.admin().await;
    s.write("a.mkv", b"old encode");
    let library = s.library(&token, s.media.path()).await;
    s.scan(&token, library).await;
    let id = s.items(&token).await[0]["id"].as_i64().unwrap();
    s.call(
        "PUT",
        &format!("/api/items/{id}/progress"),
        &token,
        json!({"position_ms": 500, "watched": true}),
    )
    .await;
    s.write("a.mkv", b"a new and longer encode");
    assert_eq!(s.scan(&token, library).await["replaced"], 1);
    let item = &s.items(&token).await[0];
    assert_eq!(
        (
            item["id"].as_i64(),
            item["watched"].as_bool(),
            item["position_ms"].as_i64()
        ),
        (Some(id), Some(true), Some(0))
    );
}

#[tokio::test]
async fn default_libraries_can_be_filled_reordered_and_cleared() {
    let s = server();
    let token = s.admin().await;
    let list = || s.call("GET", "/api/libraries", &token, Value::Null);
    let names = |v: &Value| -> Vec<String> {
        let all = v.as_array().unwrap().iter();
        all.map(|l| l["name"].as_str().unwrap().into()).collect()
    };
    let (_, first) = list().await;
    assert_eq!(names(&first), ["Movies", "TV", "Anime"]);
    assert_eq!(first[0]["folders"], json!([]));
    assert_eq!(first[1]["ready"], false);
    let tv = first[1]["id"].as_i64().unwrap();

    s.write("Show/e1.mkv", b"episode one");
    let folder = format!("/api/libraries/{tv}/folders");
    let body = json!({"path": s.media.path()});
    let (status, _) = s.call("POST", &folder, &token, body).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(list().await.1[1]["ready"], true);
    assert_eq!(s.scan(&token, tv).await["added"], 1);

    let layout: Vec<Value> = [2, 1, 0]
        .iter()
        .map(|&i| json!({"id": first[i]["id"], "hidden": i == 0}))
        .collect();
    let (status, _) = s
        .call("PUT", "/api/libraries/layout", &token, json!(layout))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, after) = list().await;
    assert_eq!(names(&after), ["Anime", "TV", "Movies"]);
    assert_eq!(after[2]["hidden"], true);

    let url = format!("/api/libraries/{tv}");
    let (status, _) = s.call("DELETE", &url, &token, Value::Null).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, current) = list().await;
    let folder_id = current[1]["folders"][0]["id"].as_i64().unwrap();
    let url = format!("/api/libraries/{tv}/folders/{folder_id}");
    let (status, _) = s.call("DELETE", &url, &token, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(s.items(&token).await.is_empty());
    let (_, cleared) = list().await;
    assert_eq!(names(&cleared), ["Anime", "TV", "Movies"]);
    assert_eq!(cleared[1]["folders"], json!([]));
    assert!(s.media.path().join("Show/e1.mkv").exists());
}

#[tokio::test]
async fn items_can_be_sorted_and_limited_to_unwatched() {
    let s = server();
    let token = s.admin().await;
    s.write("b.mkv", b"first added");
    let library = s.library(&token, s.media.path()).await;
    s.scan(&token, library).await;
    s.write("a.mkv", b"added afterwards");
    s.scan(&token, library).await;

    let titles = |query: &'static str| {
        let (s, token) = (&s, &token);
        async move {
            let uri = format!("/api/items?{query}");
            let (_, page) = s.call("GET", &uri, token, Value::Null).await;
            let items = page["items"].as_array().unwrap().iter();
            items
                .map(|i| i["title"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(titles("sort=title").await, ["a", "b"]);
    assert_eq!(titles("sort=title_desc").await, ["b", "a"]);
    assert_eq!(titles("sort=added").await, ["b", "a"]);
    assert_eq!(titles("sort=added_desc").await, ["a", "b"]);

    let first = s.items(&token).await[0]["id"].as_i64().unwrap();
    let url = format!("/api/items/{first}/progress");
    let watched = json!({"position_ms": 0, "watched": true});
    s.call("PUT", &url, &token, watched).await;
    assert_eq!(titles("unwatched=true").await, ["b"]);
}

#[tokio::test]
async fn a_library_can_span_folders_and_be_renamed() {
    let s = server();
    let token = s.admin().await;
    s.write("one/a.mkv", b"first folder file");
    s.write("two/b.mkv", b"second folder");
    let one = s.media.path().join("one");
    let two = s.media.path().join("two");
    let library = s.library(&token, &one).await;
    let url = format!("/api/libraries/{library}");
    let add = format!("{url}/folders");
    s.call("POST", &add, &token, json!({"path": two})).await;
    assert_eq!(s.scan(&token, library).await["added"], 2);

    let first = s.items(&token).await[0]["id"].as_i64().unwrap();
    let progress = format!("/api/items/{first}/progress");
    let watched = json!({"position_ms": 0, "watched": true});
    s.call("PUT", &progress, &token, watched).await;
    fs::rename(one.join("a.mkv"), two.join("a.mkv")).unwrap();
    let report = s.scan(&token, library).await;
    assert_eq!(
        (report["moved"].as_i64(), report["added"].as_i64()),
        (Some(1), Some(0))
    );
    assert_eq!(s.items(&token).await[0]["watched"], true);

    fs::remove_dir_all(&two).unwrap();
    let report = s.scan(&token, library).await;
    assert_eq!(
        (report["errors"].as_i64(), report["missing"].as_i64()),
        (Some(1), Some(0))
    );
    assert_eq!(s.items(&token).await.len(), 2);

    let (status, _) = s.call("PUT", &url, &token, json!({"name": "movies"})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = s.call("PUT", &url, &token, json!({"name": "Kids"})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let typed = |media: &str| json!({"name": "Kids", "media": media});
    let (status, _) = s.call("PUT", &url, &token, typed("cartoons")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = s.call("PUT", &url, &token, typed("anime")).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, all) = s.call("GET", "/api/libraries", &token, Value::Null).await;
    assert_eq!(all[3]["media"], "anime");
    let movies = format!("/api/libraries/{}", all[0]["id"]);
    let retyped = json!({"name": "Movies", "media": "anime"});
    let (status, _) = s.call("PUT", &movies, &token, retyped).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = s.call("DELETE", &url, &token, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(s.items(&token).await.is_empty());
}

#[tokio::test]
async fn automatic_scanning_finds_new_files_and_can_be_configured() {
    let s = server();
    let token = s.admin().await;
    s.library(&token, s.media.path()).await;
    s.write("new.mkv", b"arrived later");
    crate::api::scan_all(&s.app).await;
    assert_eq!(s.items(&token).await.len(), 1);

    let get = || s.call("GET", "/api/settings", &token, Value::Null);
    assert_eq!(get().await.1["scan_minutes"], 60);
    let put = |n: i64| s.call("PUT", "/api/settings", &token, json!({"scan_minutes": n}));
    assert_eq!(put(1).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(put(0).await.0, StatusCode::NO_CONTENT);
    assert_eq!(get().await.1["scan_minutes"], 0);
}

#[tokio::test]
async fn an_administrator_can_browse_for_a_folder() {
    let s = server();
    let token = s.admin().await;
    s.write("Shows/e1.mkv", b"x");
    s.write(".hidden/x", b"x");
    s.write("loose.mkv", b"x");
    let root = s.media.path().to_str().unwrap().replace('\\', "/");
    let uri = format!("/api/browse?path={}", root.replace(' ', "%20"));
    let (status, listing) = s.call("GET", &uri, &token, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let folders = listing["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0]["name"], "Shows");
    assert!(listing["parent"].is_string());
    let (status, _) = s.call("GET", &uri, "", Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_folder_saves_while_a_scan_is_running() {
    let s = server();
    let token = s.admin().await;
    let _scan = s.app.hold_scan_lock().await;
    let (_, all) = s.call("GET", "/api/libraries", &token, Value::Null).await;
    let url = format!("/api/libraries/{}/folders", all[0]["id"]);
    let body = json!({"path": s.media.path()});
    let add = s.call("POST", &url, &token, body);
    let saved = tokio::time::timeout(std::time::Duration::from_secs(5), add).await;
    assert_eq!(saved.expect("waited for the scan").0, StatusCode::CREATED);
}

#[tokio::test]
async fn shows_are_grouped_and_films_are_not() {
    let s = server();
    let token = s.admin().await;
    s.write("Show/e1.mkv", b"one");
    s.write("Show/e2.mkv", b"two!");
    let library = s.library(&token, s.media.path()).await;
    s.scan(&token, library).await;
    let grouped = || s.call("GET", "/api/items?group=true", &token, Value::Null);

    // A folder in any other kind of library is not a show.
    assert_eq!(grouped().await.1["total"], 2);
    assert_eq!(grouped().await.1["items"][0]["series"], Value::Null);

    let url = format!("/api/libraries/{library}");
    let tv = json!({"name": "Shows", "media": "tv"});
    s.call("PUT", &url, &token, tv).await;
    let (_, page) = grouped().await;
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["title"], "Show");
    assert_eq!(page["items"][0]["episodes"], 2);
    assert_eq!(page["items"][0]["unwatched"], 2);
    let (_, inside) = s
        .call("GET", "/api/items?series=Show", &token, Value::Null)
        .await;
    assert_eq!(inside["total"], 2);
}

/// Needs ffmpeg and ffprobe (`FENRIR_FFMPEG`, `FENRIR_FFPROBE` or on the path).
/// Skipped where they are missing, except in CI.
#[tokio::test]
async fn unplayable_audio_is_converted() {
    let s = server();
    let token = s.admin().await;
    let film = s.media.path().join("film.mkv");
    let ffmpeg = std::env::var("FENRIR_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    let made = std::process::Command::new(ffmpeg)
        .args([
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x90:rate=25",
        ])
        .args([
            "-f", "lavfi", "-i", "sine", "-t", "20", "-c:v", "mpeg4", "-g", "25", "-c:a", "ac3",
        ])
        .arg(&film)
        .status()
        .is_ok_and(|status| status.success());
    if !made {
        assert!(std::env::var("CI").is_err(), "CI must have ffmpeg");
        eprintln!("skipped: no ffmpeg");
        return;
    }
    let library = s.library(&token, s.media.path()).await;
    s.scan(&token, library).await;
    let item = s.items(&token).await[0]["id"].as_i64().unwrap();
    let url = format!("/api/items/{item}/play");
    let body = json!({"start_ms": 0, "convert": false});
    let (status, info) = s.call("POST", &url, &token, body).await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert!(info["duration_ms"].as_i64().unwrap() >= 19_000);
    let id = info["converted"].as_str().unwrap().to_string();

    let playlist = info["url"].as_str().unwrap();
    let (status, bytes) = s.range(playlist, "bytes=0-").await;
    assert!(status.is_success());
    assert!(String::from_utf8_lossy(&bytes).contains("seg00000.m4s"));
    let (status, _) = s
        .range(&format!("/api/hls/{id}/init.mp4"), "bytes=0-")
        .await;
    assert!(status.is_success());
    let (status, _) = s.range(&format!("/api/hls/{id}/other"), "bytes=0-").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let stop = format!("/api/play/{id}");
    s.call("DELETE", &stop, &token, Value::Null).await;
    let (status, _) = s.range(playlist, "bytes=0-").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
