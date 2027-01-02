use crate::{api, db, tmdb};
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
    // No key: nothing is ever asked of TMDB.
    server_with(tmdb::Config {
        api: String::new(),
        images: String::new(),
        key: None,
        tvdb: Default::default(),
        filler: String::new(),
        imdb: String::new(),
        omdb: String::new(),
    })
}

fn server_with(tmdb: tmdb::Config) -> Server {
    let data = tempfile::tempdir().unwrap();
    let app = api::App::new(
        db::open(&data.path().join("t.db")).unwrap(),
        data.path().join("transcode"),
        data.path().join("artwork"),
        tmdb,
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

/// Episodes with an opening and ending of their own making, so what is found can
/// be checked. Needs ffmpeg, like the test above.
#[tokio::test]
async fn openings_and_endings_are_found_and_can_be_set_by_hand() {
    use crate::fingerprint::{RATE, tests::tune};
    let s = server();
    let token = s.admin().await;
    let (opening, ending) = (tune(1, 30.0), tune(2, 30.0));
    let ffmpeg = std::env::var("FENRIR_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    let picture = "color=size=64x36:rate=5";
    for (number, before) in [(1, 10.0), (2, 25.0)] {
        let sound = [
            tune(10 + number, before),
            opening.clone(),
            tune(20 + number, 120.0),
            ending.clone(),
        ]
        .concat();
        assert_eq!(sound.len() % RATE, 0);
        let raw = s.media.path().join("sound.raw");
        let bytes: Vec<u8> = sound.iter().flat_map(|v| v.to_le_bytes()).collect();
        fs::write(&raw, bytes).unwrap();
        s.write(&format!("Show/Show S01E0{number}.txt"), b"");
        let file = s.media.path().join(format!("Show/Show S01E0{number}.mkv"));
        let made = std::process::Command::new(&ffmpeg)
            .args([
                "-loglevel",
                "error",
                "-f",
                "s16le",
                "-ar",
                "8000",
                "-ac",
                "1",
                "-i",
            ])
            .arg(&raw)
            .args(["-f", "lavfi", "-i", picture, "-shortest"])
            .args(["-c:v", "mpeg4", "-c:a", "aac"])
            .arg(&file)
            .status()
            .is_ok_and(|status| status.success());
        fs::remove_file(raw).unwrap();
        if !made {
            assert!(std::env::var("CI").is_err(), "CI must have ffmpeg");
            eprintln!("skipped: no ffmpeg");
            return;
        }
    }
    let library = s.library(&token, s.media.path()).await;
    let tv = json!({"name": "Shows", "media": "tv"});
    s.call("PUT", &format!("/api/libraries/{library}"), &token, tv)
        .await;
    s.scan(&token, library).await;
    crate::segments::update(&s.app, library).await;

    let items = s.items(&token).await;
    assert_eq!(items.len(), 2);
    let first = items[0]["id"].as_i64().unwrap();
    let url = format!("/api/items/{first}/segments");
    let (status, found) = s.call("GET", &url, &token, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let near = |v: &Value, seconds: i64| (v.as_i64().unwrap() - seconds * 1000).abs() < 2500;
    assert_eq!(found[0]["kind"], "intro", "{found}");
    assert!(
        near(&found[0]["start_ms"], 10) && near(&found[0]["end_ms"], 40),
        "{found}"
    );
    assert_eq!(found[1]["kind"], "credits", "{found}");
    assert!(
        near(&found[1]["start_ms"], 160) && near(&found[1]["end_ms"], 190),
        "{found}"
    );

    // Set by hand: a new intro, and no credits after all.
    let by_hand = json!([
        {"kind": "intro", "start_ms": 1000, "end_ms": 2000},
        {"kind": "credits", "start_ms": 0, "end_ms": 0},
    ]);
    let (status, _) = s.call("PUT", &url, &token, by_hand).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, now) = s.call("GET", &url, &token, Value::Null).await;
    assert_eq!(
        now,
        json!([{"kind": "intro", "start_ms": 1000, "end_ms": 2000}])
    );
    let backwards = json!([{"kind": "intro", "start_ms": 5000, "end_ms": 4000}]);
    let (status, _) = s.call("PUT", &url, &token, backwards).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Back to what was found.
    s.call("PUT", &url, &token, json!([])).await;
    let (_, again) = s.call("GET", &url, &token, Value::Null).await;
    assert_eq!(again, found);
}

#[tokio::test]
async fn the_dashboard_shows_viewers_and_backups_can_be_restored() {
    let s = server();
    let token = s.admin().await;
    s.write("Film.mkv", b"film");
    let library = s.library(&token, s.media.path()).await;
    s.scan(&token, library).await;
    let item = s.items(&token).await[0]["id"].as_i64().unwrap();

    let dashboard = || async { s.call("GET", "/api/dashboard", &token, Value::Null).await };
    let (status, now) = dashboard().await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(now["now_playing"], json!([]));
    assert_eq!(now["libraries"][0]["items"], 1);

    let play = json!({"start_ms": 0, "convert": false});
    s.call("POST", &format!("/api/items/{item}/play"), &token, play)
        .await;
    let progress = json!({"position_ms": 5000, "watched": false, "duration_ms": 60000});
    s.call(
        "PUT",
        &format!("/api/items/{item}/progress"),
        &token,
        progress,
    )
    .await;
    let (_, now) = dashboard().await;
    assert_eq!(now["now_playing"][0]["who"], "admin", "{now}");
    assert_eq!(now["now_playing"][0]["position_ms"], 5000);
    s.call("DELETE", "/api/watching", &token, Value::Null).await;
    assert_eq!(dashboard().await.1["now_playing"], json!([]));

    // A copy, fetched once through its own address.
    let (status, _) = s.call("POST", "/api/backups", &token, Value::Null).await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, now) = dashboard().await;
    let name = now["backups"][0]["name"].as_str().unwrap().to_owned();
    let url = format!("/api/backups/{name}/download");
    let (_, ticket) = s.call("POST", &url, &token, Value::Null).await;
    let address = ticket["url"].as_str().unwrap();
    let (status, bytes) = s.range(address, "bytes=0-").await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert!(bytes.starts_with(b"SQLite format 3"));
    assert_eq!(s.range(address, "bytes=0-").await.0, StatusCode::NOT_FOUND);
    for bad in ["..%2Ft.db", "fenrir-auto-1.db"] {
        let url = format!("/api/backups/{bad}/download");
        let (status, _) = s.call("POST", &url, &token, Value::Null).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{bad}");
    }

    // Restoring: something changed after the copy is gone again afterwards.
    let sam = json!({"username": "sam", "password": "correct horse", "library_ids": []});
    let (status, _) = s.call("POST", "/api/users", &token, sam).await;
    assert!(status.is_success());
    let url = format!("/api/backups/{name}/restore");
    let (status, _) = s.call("POST", &url, &token, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(dashboard().await.1["restore_waiting"], true);

    let data = s.app.data_dir();
    // The test's database has its own name; stand in for a stopped server.
    let elsewhere = tempfile::tempdir().unwrap();
    fs::copy(data.join("restore.db"), elsewhere.path().join("restore.db")).unwrap();
    s.app
        .db()
        .execute(
            "VACUUM INTO ?1",
            [elsewhere.path().join("fenrir.db").to_str().unwrap()],
        )
        .unwrap();
    crate::dashboard::apply_restore(elsewhere.path());
    let restored = db::open(&elsewhere.path().join("fenrir.db")).unwrap();
    let count = |sql: &str| restored.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(count("SELECT COUNT(*) FROM users"), 1);
    assert_eq!(count("SELECT COUNT(*) FROM sessions"), 0);
    assert!(!elsewhere.path().join("restore.db").exists());
    let saved = fs::read_dir(elsewhere.path().join("backups")).unwrap();
    assert_eq!(saved.count(), 1);

    // An upgrade keeps a copy of the old layout first.
    restored.execute_batch("PRAGMA user_version = 3").unwrap();
    crate::dashboard::before_update(elsewhere.path());
    let saved = fs::read_dir(elsewhere.path().join("backups")).unwrap();
    assert_eq!(saved.count(), 2);

    // Something that is not a database is set aside and nothing changes.
    fs::write(elsewhere.path().join("restore.db"), b"not a database").unwrap();
    crate::dashboard::apply_restore(elsewhere.path());
    assert!(elsewhere.path().join("restore.rejected.db").exists());
    assert_eq!(count("SELECT COUNT(*) FROM users"), 1);
}

/// A stand-in for Plex and Jellyfin, holding the same history two ways.
async fn other_servers() -> String {
    use axum::extract::Request;
    use axum::response::IntoResponse;
    let handler = |request: Request| async move {
        let headers = request.headers();
        let sent = headers
            .get("x-plex-token")
            .or_else(|| headers.get("authorization"));
        if !sent.is_some_and(|v| v.to_str().unwrap_or("").contains("secret")) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let reply = match request.uri().path() {
            "/library/sections" => json!({"MediaContainer": {"Directory": [
                {"key": "1", "type": "movie"}]}}),
            "/library/sections/1/all" => json!({"MediaContainer": {"Metadata": [
                {"title": "Seen", "viewCount": 2, "lastViewedAt": 1700000000,
                 "Media": [{"Part": [{"file": "/plex/films/Seen Film (1999).mkv", "size": 4}]}]},
                {"title": "Half", "viewOffset": 90000, "duration": 600000, "lastViewedAt": 1700000100,
                 "Media": [{"Part": [{"file": "/plex/films/Half Film (2001).mkv", "size": 4}]}]},
                {"title": "Gone", "viewCount": 1, "year": 1980,
                 "Media": [{"Part": [{"file": "/plex/films/Gone.mkv", "size": 9}]}]},
                {"title": "Never played",
                 "Media": [{"Part": [{"file": "/plex/films/Other.mkv", "size": 4}]}]}]}}),
            "/Users" => json!([{"Id": "u1", "Name": "Harri"}]),
            "/Items" => json!({"Items": [
                {"Name": "Half", "Path": "/jf/Half Film (2001).mkv",
                 "UserData": {"Played": true, "PlaybackPositionTicks": 0,
                              "LastPlayedDate": "2030-01-01T00:00:00Z"}}]}),
            _ => return StatusCode::NOT_FOUND.into_response(),
        };
        axum::Json(reply).into_response()
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, Router::new().fallback(handler)).await });
    address
}

#[tokio::test]
async fn watch_history_is_brought_over_without_undoing_anything() {
    let s = server();
    let token = s.admin().await;
    s.write("Seen Film (1999).mkv", b"seen");
    s.write("Half Film (2001).mkv", b"half");
    let library = s.library(&token, s.media.path()).await;
    s.scan(&token, library).await;
    let url = other_servers().await;
    let me = s.call("GET", "/api/users", &token, Value::Null).await.1[0]["id"].clone();
    let ask = |source: &str, token_sent: &str, apply: bool| {
        json!({"source": source, "url": url, "token": token_sent, "user": "harri",
               "into": me, "apply": apply})
    };
    let import = |body: Value| async { s.call("POST", "/api/import", &token, body).await };

    let (status, _) = import(ask("plex", "wrong", false)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Looking changes nothing.
    let (status, seen) = import(ask("plex", "secret", false)).await;
    assert_eq!(status, StatusCode::OK, "{seen}");
    assert_eq!(
        (
            &seen["found"],
            &seen["watched"],
            &seen["positions"],
            &seen["unmatched"]
        ),
        (&json!(3), &json!(1), &json!(1), &json!(1)),
        "{seen}"
    );
    assert_eq!(seen["missing"], json!(["Gone (1980)"]));
    assert!(s.items(&token).await.iter().all(|i| i["watched"] == false));

    import(ask("plex", "secret", true)).await;
    let items = s.items(&token).await;
    let of = |name: &str| {
        items
            .iter()
            .find(|i| i["title"].as_str().unwrap().contains(name))
            .unwrap()
            .clone()
    };
    assert_eq!(of("Seen")["watched"], true);
    assert_eq!(of("Half")["position_ms"], 90000);
    // The length comes too, so a bar can be drawn straight away.
    assert_eq!(of("Half")["duration_ms"], 600000);
    // A second time there is nothing new.
    let (_, again) = import(ask("plex", "secret", true)).await;
    assert_eq!(again["unchanged"], 2, "{again}");

    // Finished later on Jellyfin: that newer answer is taken.
    let (_, done) = import(ask("jellyfin", "secret", true)).await;
    assert_eq!(done["watched"], 1, "{done}");
    let half = s.items(&token).await;
    assert!(half.iter().all(|i| i["watched"] == true), "{half:?}");
}

#[tokio::test]
async fn a_file_that_arrives_is_picked_up_without_a_scan() {
    let s = server();
    let token = s.admin().await;
    s.write("First.mkv", b"first");
    let library = s.library(&token, s.media.path()).await;
    s.scan(&token, library).await;
    let quiet = std::time::Duration::from_millis(600);
    let watching = tokio::spawn(crate::watch::run(s.app.clone(), quiet));
    // Give it time to start looking.
    tokio::time::sleep(quiet * 2).await;
    s.write("Show/Second.mkv", b"second");
    let mut found = 0;
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        found = s.items(&token).await.len();
        if found == 2 {
            break;
        }
    }
    watching.abort();
    assert_eq!(found, 2);
}

#[tokio::test]
async fn playlists_keep_their_order_and_are_private() {
    let s = server();
    let token = s.admin().await;
    for name in ["A.mkv", "B.mkv", "C.mkv"] {
        s.write(name, name.as_bytes());
    }
    let library = s.library(&token, s.media.path()).await;
    s.scan(&token, library).await;
    let ids: Vec<i64> = s
        .items(&token)
        .await
        .iter()
        .map(|i| i["id"].as_i64().unwrap())
        .collect();

    let new = json!({"name": "Tonight", "add": {"items": [ids[2], ids[0]], "shows": [], "watched": false}});
    let (status, _) = s.call("POST", "/api/playlists", &token, new).await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, lists) = s.call("GET", "/api/playlists", &token, Value::Null).await;
    let list = lists[0]["id"].as_i64().unwrap();
    assert_eq!(lists[0]["count"], 2);

    let inside = || async {
        let url = format!("/api/items?playlist={list}");
        let (_, page) = s.call("GET", &url, &token, Value::Null).await;
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(inside().await, [ids[2], ids[0]]);
    // Adding again leaves what is there where it is.
    let more = json!({"items": [ids[0], ids[1]], "shows": [], "watched": false});
    let url = format!("/api/playlists/{list}/items");
    s.call("POST", &url, &token, more.clone()).await;
    assert_eq!(inside().await, [ids[2], ids[0], ids[1]]);
    let url_one = format!("/api/playlists/{list}");
    s.call("PUT", &url_one, &token, json!({"raise": ids[1]}))
        .await;
    assert_eq!(inside().await, [ids[2], ids[1], ids[0]]);
    s.call("PUT", &url_one, &token, json!({"remove": ids[2]}))
        .await;
    assert_eq!(inside().await, [ids[1], ids[0]]);

    // Nobody else's to see or change.
    let sam = json!({"username": "sam", "password": "correct horse", "library_ids": []});
    s.call("POST", "/api/users", &token, sam).await;
    let sign_in = json!({"username": "sam", "password": "correct horse"});
    let (_, session) = s.call("POST", "/api/login", "", sign_in).await;
    let sam = session["token"].as_str().unwrap();
    let (_, theirs) = s.call("GET", "/api/playlists", sam, Value::Null).await;
    assert_eq!(theirs, json!([]));
    let (status, _) = s.call("POST", &url, sam, more).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = s.call("DELETE", &url_one, sam, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, page) = s
        .call(
            "GET",
            &format!("/api/items?playlist={list}"),
            sam,
            Value::Null,
        )
        .await;
    assert_eq!(page["total"], 0);

    s.call("DELETE", &url_one, &token, Value::Null).await;
    assert_eq!(
        s.call("GET", "/api/playlists", &token, Value::Null).await.1,
        json!([])
    );
}

/// Stands in for TMDB, answering only with the names used below.
async fn fake_tmdb() -> String {
    use axum::extract::{Query, Request};
    use axum::response::IntoResponse;
    use std::collections::HashMap;

    let handler = |Query(q): Query<HashMap<String, String>>, request: Request| async move {
        // Images need no key.
        let path = request.uri().path();
        // And the filler list site, where the second episode of Show is filler.
        if path == "/afl/shows" {
            return r#"<li><a href="/shows/the-show">The Show</a></li>
                <li><a href="/shows/not-here">Not Here Yet</a></li>"#
                .into_response();
        }
        if path == "/afl/shows/not-here" {
            return r#"<tr class="filler odd" id="eps-1"></tr>"#.into_response();
        }
        if path == "/afl/shows/the-show" {
            return r#"<tr class="manga_canon odd" id="eps-1"></tr>
                <tr class="filler even" id="eps-2"></tr>"#
                .into_response();
        }
        // TheTVDB stands in here too, knowing one show that TMDB does not.
        if let Some(path) = path.strip_prefix("/tvdb") {
            let season = q.get("page").map(String::as_str) == Some("0");
            return axum::Json(match path {
                "/login" => json!({"data": {"token": "t"}}),
                "/search" if q.get("query").is_some_and(|q| q == "Motoring") => {
                    json!({"data": [{"tvdb_id": "9", "name": "Motoring"}]})
                }
                "/series/9/extended" => json!({"data": {"name": "Motoring",
                    "overview": "Cars.", "image": "/banners/m.jpg"}}),
                "/series/9/episodes/default" if season => json!({"data": {"episodes": [
                    {"id": 91, "seasonNumber": 1, "number": 1, "name": "First Lap"}]}}),
                _ => json!({"data": []}),
            })
            .into_response();
        }
        // IMDb's files and OMDb are not asked with TMDB's key either.
        let image = path.starts_with("/w500/")
            || path.starts_with("/banners/")
            || path.starts_with("/imdb/")
            || path == "/omdb";
        if !image && q.get("api_key").map(String::as_str) != Some("test-key") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let film = |id, title: &str| {
            json!({"id": id, "title": title, "release_date": "1999-03-30",
                   "overview": "A film.", "poster_path": "/film.jpg", "vote_average": 8.2,
                   "genres": [{"name": "Action"}],
                   "belongs_to_collection": {"name": "The Matrix Collection"},
                   "recommendations": {"results": [{"id": 3 - id}]},
                   "credits": {"cast": [
                       {"name": "Keanu", "character": "Neo", "profile_path": "/neo.jpg"}]}})
        };
        let wanted = q.get("query").map(String::as_str);
        let reply = match request.uri().path() {
            "/search/movie" if wanted == Some("The Matrix") => {
                json!({"results": [film(1, "The Matrix"), film(2, "The Matrix Reloaded")]})
            }
            "/search/movie" if wanted == Some("The Matrix Reloaded") => {
                json!({"results": [film(2, "The Matrix Reloaded")]})
            }
            "/movie/1" => {
                let mut matrix = film(1, "The Matrix");
                matrix["imdb_id"] = json!("tt0133093");
                matrix
            }
            "/movie/2" => film(2, "The Matrix Reloaded"),
            "/search/tv" if wanted == Some("Show") => {
                json!({"results": [{"id": 7, "name": "The Show", "overview": "A show."}]})
            }
            "/tv/7" => json!({"id": 7, "name": "The Show", "overview": "A show.",
                "external_ids": {"imdb_id": "tt0000007"},
                "aggregate_credits": {"cast": [
                    {"name": "Ann", "roles": [{"character": "Hero"}]}]}}),
            "/tv/7/season/1" => json!({"episodes": [
                {"id": 71, "episode_number": 1, "name": "Zebra", "still_path": "/still.jpg"},
                {"id": 72, "episode_number": 2, "name": "Aardvark"},
            ]}),
            "/w500/film.jpg" | "/w500/neo.jpg" | "/banners/m.jpg" => {
                return "poster".into_response();
            }
            "/configuration" => json!({}),
            "/movie/1/images" => json!({"posters": [{"file_path": "/other.jpg"}]}),
            "/imdb/title.ratings.tsv.gz" => {
                return gzipped(
                    "tconst\taverageRating\tnumVotes\ntt0133093\t8.7\t9\ntt0000071\t7.5\t9\n",
                )
                .into_response();
            }
            "/imdb/title.episode.tsv.gz" => {
                return gzipped(
                    "tconst\tparentTconst\tseasonNumber\tepisodeNumber\ntt0000071\ttt0000007\t1\t1\n",
                )
                .into_response();
            }
            "/omdb" if q.get("apikey").map(String::as_str) == Some("goodkey") => {
                json!({"Ratings": [{"Source": "Rotten Tomatoes", "Value": "83%"}]})
            }
            "/omdb" => return StatusCode::UNAUTHORIZED.into_response(),
            _ => json!({"results": []}),
        };
        axum::Json(reply).into_response()
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, Router::new().fallback(handler)).await });
    address
}

async fn with_metadata() -> Server {
    let address = fake_tmdb().await;
    server_with(tmdb::Config {
        tvdb: crate::tvdb::Config {
            api: format!("{address}/tvdb"),
            images: format!("{address}/"),
            key: Some("tvdb-key".into()),
            pin: None,
        },
        filler: format!("{address}/afl"),
        imdb: format!("{address}/imdb"),
        omdb: format!("{address}/omdb"),
        api: address.clone(),
        images: address,
        key: Some("test-key".into()),
    })
}

impl Server {
    /// A typed library that has been scanned and had its metadata fetched.
    async fn fetched(&self, token: &str, media: &str) -> i64 {
        let body = json!({"name": "L", "media": media, "path": self.media.path()});
        let (_, library) = self.call("POST", "/api/libraries", token, body).await;
        let id = library["id"].as_i64().unwrap();
        self.scan(token, id).await;
        for _ in 0..500 {
            let (_, all) = self.call("GET", "/api/libraries", token, Value::Null).await;
            if all
                .as_array()
                .unwrap()
                .iter()
                .all(|l| l["scanning"] == false)
            {
                return id;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("metadata never finished");
    }

    async fn details(&self, token: &str, query: &str) -> Value {
        let url = format!("/api/details?{query}");
        let (status, details) = self.call("GET", &url, token, Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        details
    }
}

#[tokio::test]
async fn films_are_matched_and_choices_survive_rescans() {
    let s = with_metadata().await;
    let token = s.admin().await;
    s.write("The.Matrix.1999.1080p.mkv", b"one");
    s.write("Home Video.mkv", b"two!");
    let library = s.fetched(&token, "movies").await;

    let items = s.items(&token).await;
    assert_eq!(items[0]["title"], "Home Video");
    assert_eq!(items[0]["poster"], Value::Null);
    assert_eq!(items[1]["title"], "The Matrix");
    assert_eq!(items[1]["year"], 1999);
    assert_eq!(items[1]["poster"], "film.jpg");
    let (status, bytes) = s.range("/api/artwork/film.jpg", "bytes=0-").await;
    assert_eq!((status, bytes.as_slice()), (StatusCode::OK, &b"poster"[..]));
    // Only images the library refers to are fetched.
    let (status, _) = s.range("/api/artwork/other.jpg", "bytes=0-").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let target = format!("item={}", items[1]["id"]);
    let details = s.details(&token, &target).await;
    assert_eq!(details["rating"], 8.2);
    assert_eq!(details["cast"][0]["role"], "Neo");
    let (status, _) = s.range("/api/artwork/neo.jpg", "bytes=0-").await;
    assert_eq!(status, StatusCode::OK);
    let url = format!("/api/details/matches?{target}&query=The%20Matrix");
    let (_, found) = s.call("GET", &url, &token, Value::Null).await;
    assert_eq!(found[1]["title"], "The Matrix Reloaded");
    let url = format!("/api/details/match?{target}");
    let (status, _) = s.call("POST", &url, &token, json!({"id": 2})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let other = format!("item={}", items[0]["id"]);
    let url = format!("/api/details?{other}");
    let edit = json!({"title": "Holiday", "year": 2020, "overview": "Us."});
    let (status, _) = s.call("PUT", &url, &token, edit).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    s.scan(&token, library).await;
    assert_eq!(
        s.details(&token, &target).await["title"],
        "The Matrix Reloaded"
    );
    assert_eq!(s.details(&token, &other).await["title"], "Holiday");
    // So does updating the whole library at once.
    let url = format!("/api/libraries/{library}/refresh");
    let (status, _) = s.call("POST", &url, &token, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    s.scan(&token, library).await;
    assert_eq!(
        s.details(&token, &target).await["title"],
        "The Matrix Reloaded"
    );
    assert_eq!(s.details(&token, &other).await["title"], "Holiday");
    // Asking for a refresh does go back to TMDB.
    let url = format!("/api/details/refresh?{target}");
    let (status, _) = s.call("POST", &url, &token, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        s.details(&token, &target).await["title"],
        "The Matrix Reloaded"
    );
}

#[tokio::test]
async fn shows_and_episodes_are_named_and_ordered() {
    let s = with_metadata().await;
    let token = s.admin().await;
    s.write("Show/Show S01E02.mkv", b"two!");
    s.write("Show/Show S01E01.mkv", b"one");
    s.write("Show/Show S01E03.mkv", b"three");
    let library = s.fetched(&token, "tv").await;

    let (_, page) = s
        .call("GET", "/api/items?group=true", &token, Value::Null)
        .await;
    assert_eq!(page["items"][0]["title"], "The Show");
    assert_eq!(page["items"][0]["series"], "Show");
    let (_, inside) = s
        .call("GET", "/api/items?series=Show", &token, Value::Null)
        .await;
    let names: Vec<&str> = inside["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    // Search goes by the name shown, not the folder's or an episode's.
    for (query, total) in [("the%20sho", 1), ("zebra", 0)] {
        let url = format!("/api/items?group=true&search={query}");
        let (_, found) = s.call("GET", &url, &token, Value::Null).await;
        assert_eq!(found["total"], total, "{query}");
    }
    // By number, not by name; the unlisted one keeps its file's name.
    assert_eq!(names, ["Zebra", "Aardvark", "Show S01E03"]);
    assert_eq!(inside["items"][2]["episode"], 3);

    let show = format!("library={library}&series=Show");
    let details = s.details(&token, &show).await;
    assert_eq!(
        (&details["kind"], &details["overview"]),
        (&json!("show"), &json!("A show."))
    );
    assert_eq!(details["cast"][0]["role"], "Hero");
    let episode = format!("item={}", inside["items"][0]["id"]);
    assert_eq!(s.details(&token, &episode).await["cast"][0]["name"], "Ann");
    let edit = json!({"title": "My Zebra", "year": 2001, "overview": "Mine."});
    let url = format!("/api/details?{episode}");
    let (status, _) = s.call("PUT", &url, &token, edit).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let url = format!("/api/details/refresh?{show}");
    let (status, _) = s.call("POST", &url, &token, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // Updating the show keeps what was typed for an episode.
    assert_eq!(s.details(&token, &episode).await["title"], "My Zebra");
    assert_eq!(s.items(&token).await[0]["title"], "My Zebra");
}

#[tokio::test]
async fn colours_follow_the_account_unless_turned_off() {
    let s = with_metadata().await;
    let token = s.admin().await;
    let mine = json!({"version": 1, "accent": "#ff9d6b", "background": null, "logo": null});
    let (status, _) = s.call("PUT", "/api/appearance", &token, mine.clone()).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, found) = s.call("GET", "/api/appearance", &token, Value::Null).await;
    assert_eq!(found, json!({"sync": true, "appearance": mine}));
    // Nothing but colours gets in, since they end up in a stylesheet.
    let bad = json!({"accent": "red; } body { display: none"});
    let (status, _) = s.call("PUT", "/api/appearance", &token, bad).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let off = json!({"scan_minutes": 0, "sync_appearance": false});
    s.call("PUT", "/api/settings", &token, off).await;
    let (_, found) = s.call("GET", "/api/appearance", &token, Value::Null).await;
    assert_eq!(found, json!({"sync": false, "appearance": null}));
}

#[tokio::test]
async fn only_a_working_key_is_saved_and_it_is_never_returned() {
    let s = with_metadata().await;
    let token = s.admin().await;
    let url = "/api/metadata/key";
    let (status, _) = s.call("PUT", url, &token, json!({"key": "wrong"})).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let (status, _) = s.call("PUT", url, &token, json!({"key": "test-key"})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, state) = s.call("GET", url, &token, Value::Null).await;
    assert_eq!(
        (&state["built_in"], &state["own"]),
        (&json!(true), &json!(true))
    );
    assert!(!state.to_string().contains("test-key"));
}

/// Stands in for Shoko: one group of two series, each with one recognised file.
async fn fake_shoko() -> String {
    use axum::extract::Request;
    use axum::response::IntoResponse;

    // Asked to "/break", it fails for the second series until asked again.
    let broken = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let handler = move |request: Request| {
        let broken = broken.clone();
        async move {
            use std::sync::atomic::Ordering;
            let path = request.uri().path().to_owned();
            if path == "/break" {
                broken.fetch_xor(true, Ordering::SeqCst);
                return StatusCode::OK.into_response();
            }
            if path == "/api/v3/Series/2/Episode" && broken.load(Ordering::SeqCst) {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
            if path == "/api/auth" {
                return axum::Json(json!({"apikey": "shoko-key"})).into_response();
            }
            if request
                .headers()
                .get("apikey")
                .is_none_or(|k| k != "shoko-key")
            {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            let file = |id, size, path: &str, series, episode| {
                json!({"ID": id, "Size": size, "Locations": [{"RelativePath": path}],
                   "SeriesIDs": [{"SeriesID": {"ID": series}, "EpisodeIDs": [{"ID": episode}]}]})
            };
            let series = |id, name: &str, date: &str| {
                json!({"IDs": {"ID": id, "TopLevelGroup": 5}, "Name": name,
                   "Description": format!("About {name}."),
                   "AniDB": {"AirDate": date, "Rating": {"Value": 820, "MaxValue": 1000}},
                   "Images": {"Posters": [{"UID": "0f8fad5b-d9cb-469f-a165-70867728950e"}]}})
            };
            let episode = |id, name: &str| {
                json!({"List": [{"IDs": {"ID": id}, "Name": name, "Description": "Things happen.",
                             "AniDB": {"Type": "Episode", "EpisodeNumber": 1}}]})
            };
            let reply = match path.as_str() {
                // Shoko sees the same files under its own folders.
                "/api/v3/File" => json!({"Total": 2, "List": [
                    file(1, 3, "anime\\A\\a1.mkv", 1, 11),
                    file(2, 4, "anime/B/b1.mkv", 2, 21),
                ]}),
                "/api/v3/Series/1" => series(1, "First", "2016-04-01"),
                "/api/v3/Series/2" => series(2, "Second", "2017-01-01"),
                "/api/v3/Series/1/Episode" => episode(11, "Arrival"),
                "/api/v3/Series/2/Episode" => episode(21, "Return"),
                "/api/v3/Series/1/Cast" => json!([{"Character": {"Name": "Hero"},
                                                "Staff": {"Name": "Voice"}}]),
                "/api/v3/Group/5" => {
                    json!({"IDs": {"ID": 5, "MainSeries": 1}, "Name": "Franchise"})
                }
                "/api/v3/Group/5/Series" => json!([
                    series(2, "Second", "2017-01-01"),
                    series(1, "First", "2016-04-01"),
                ]),
                "/api/v3/Image/0f8fad5b-d9cb-469f-a165-70867728950e" => {
                    return "cover".into_response();
                }
                _ => return StatusCode::NOT_FOUND.into_response(),
            };
            axum::Json(reply).into_response()
        }
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move { axum::serve(listener, Router::new().fallback(handler)).await });
    address
}

impl Server {
    async fn settled(&self, token: &str) {
        for _ in 0..500 {
            let (_, all) = self.call("GET", "/api/libraries", token, Value::Null).await;
            if all
                .as_array()
                .unwrap()
                .iter()
                .all(|l| l["scanning"] == false)
            {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("never finished");
    }

    /// Titles of the grouped listing.
    async fn titles(&self, token: &str, query: &str) -> Vec<String> {
        let url = format!("/api/items?{query}");
        let (_, page) = self.call("GET", &url, token, Value::Null).await;
        let items = page["items"].as_array().unwrap();
        items
            .iter()
            .map(|i| i["title"].as_str().unwrap().into())
            .collect()
    }
}

#[tokio::test]
async fn a_linked_library_follows_shokos_groups() {
    let s = server();
    let token = s.admin().await;
    s.write("A/a1.mkv", b"one");
    s.write("B/b1.mkv", b"two!");
    s.write("Unknown.mkv", b"three");
    let library = s.fetched(&token, "anime").await;
    assert_eq!(s.titles(&token, "group=true").await, ["A", "B", "Unknown"]);

    let url = format!("/api/libraries/{library}/shoko");
    let shoko = fake_shoko().await;
    let body = json!({"url": shoko.clone(), "username": "Default", "password": ""});
    let (status, _) = s.call("PUT", &url, &token, body).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    s.settled(&token).await;

    let (_, state) = s.call("GET", &url, &token, Value::Null).await;
    assert_eq!((&state["matched"], &state["total"]), (&json!(2), &json!(3)));
    assert_eq!(state["error"], Value::Null);
    assert!(!state.to_string().contains("shoko-key"));
    assert_eq!(
        s.titles(&token, "group=true").await,
        ["Franchise", "Unknown"]
    );

    // Each series of the group is a season, oldest first.
    let (_, inside) = s
        .call("GET", "/api/items?series=shoko:g5", &token, Value::Null)
        .await;
    let seasons: Vec<(i64, &str, &str)> = inside["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["season"].as_i64().unwrap(),
                i["season_title"].as_str().unwrap(),
                i["title"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(seasons, [(1, "First", "Arrival"), (2, "Second", "Return")]);

    let show = format!("library={library}&series=shoko:g5");
    let details = s.details(&token, &show).await;
    assert_eq!(details["title"], "Franchise");
    assert_eq!(details["overview"], "About First.");
    assert_eq!(details["rating"], 8.2);
    assert_eq!(details["cast"][0]["role"], "Hero");
    let poster = details["poster"].as_str().unwrap();
    let (status, bytes) = s.range(&format!("/api/artwork/{poster}"), "bytes=0-").await;
    assert_eq!((status, bytes.as_slice()), (StatusCode::OK, &b"cover"[..]));

    // An edit outlives the next sync.
    let edit = json!({"title": "My name", "year": 2016, "overview": ""});
    let details_url = format!("/api/details?{show}");
    s.call("PUT", &details_url, &token, edit).await;
    s.scan(&token, library).await;
    s.settled(&token).await;
    assert_eq!(s.details(&token, &show).await["title"], "My name");

    // A series Shoko fails on is left as it was, and said so.
    reqwest::get(format!("http://{shoko}/break")).await.unwrap();
    s.scan(&token, library).await;
    s.settled(&token).await;
    let (_, state) = s.call("GET", &url, &token, Value::Null).await;
    let why = state["error"].as_str().unwrap();
    assert!(
        why.contains("/api/v3/Series/2/Episode answered 500"),
        "{why}"
    );
    assert_eq!(state["matched"], 2);
    let (_, inside) = s
        .call("GET", "/api/items?series=shoko:g5", &token, Value::Null)
        .await;
    assert_eq!(inside["items"][1]["title"], "Return");

    reqwest::get(format!("http://{shoko}/break")).await.unwrap();

    // Without groups, each series is its own show.
    let groups = format!("{url}/groups");
    s.call("PUT", &groups, &token, json!({"groups": false}))
        .await;
    s.settled(&token).await;
    assert_eq!(
        s.titles(&token, "group=true").await,
        ["First", "Second", "Unknown"]
    );

    s.call("DELETE", &url, &token, Value::Null).await;
    s.settled(&token).await;
    assert_eq!(s.titles(&token, "group=true").await, ["A", "B", "Unknown"]);
}

#[tokio::test]
async fn recommendations_come_from_the_library() {
    let s = with_metadata().await;
    let token = s.admin().await;
    s.write("The Matrix.mkv", b"one");
    s.write("The Matrix Reloaded.mkv", b"two!");
    s.write("Home Video.mkv", b"three");
    s.fetched(&token, "movies").await;

    let first = s.items(&token).await[1]["id"].clone();
    let url = format!("/api/details/similar?item={first}");
    let (_, similar) = s.call("GET", &url, &token, Value::Null).await;
    assert_eq!(similar.as_array().unwrap().len(), 1);
    assert_eq!(similar[0]["title"], "The Matrix Reloaded");
    let (_, state) = s
        .call("GET", "/api/metadata/key", &token, Value::Null)
        .await;
    assert_eq!(
        (&state["with_posters"], &state["total"]),
        (&json!(2), &json!(3))
    );
    assert_eq!(state["problem"], Value::Null);
}

#[tokio::test]
async fn films_in_a_series_form_a_collection() {
    let s = with_metadata().await;
    let token = s.admin().await;
    s.write("The Matrix.mkv", b"one");
    let library = s.fetched(&token, "movies").await;
    let url = format!("/api/collections?library_id={library}");
    // One film alone is not offered as a set.
    assert_eq!(s.call("GET", &url, &token, Value::Null).await.1, json!([]));
    s.write("The Matrix Reloaded.mkv", b"two!");
    s.scan(&token, library).await;
    s.settled(&token).await;
    let (_, all) = s.call("GET", &url, &token, Value::Null).await;
    assert_eq!(all[0]["films"], 2);
    let inside = "collection=The%20Matrix%20Collection";
    assert_eq!(s.titles(&token, inside).await.len(), 2);
}

#[tokio::test]
async fn continue_watching_offers_what_comes_next() {
    let s = server();
    let token = s.admin().await;
    s.write("Show/Show S01E01.mkv", b"one");
    s.write("Show/Show S01E02.mkv", b"two!");
    s.fetched(&token, "tv").await;
    let next = || s.call("GET", "/api/continue", &token, Value::Null);
    assert_eq!(next().await.1, json!([]));

    let (_, inside) = s
        .call("GET", "/api/items?series=Show", &token, Value::Null)
        .await;
    let (first, second) = (&inside["items"][0]["id"], &inside["items"][1]["id"]);
    let url = format!("/api/items/{first}/progress");
    let half = json!({"position_ms": 500, "watched": false});
    s.call("PUT", &url, &token, half).await;
    assert_eq!(next().await.1[0]["id"], *first);

    let done = json!({"position_ms": 0, "watched": true});
    s.call("PUT", &url, &token, done.clone()).await;
    assert_eq!(next().await.1[0]["id"], *second);

    let url = format!("/api/items/{second}/progress");
    s.call("PUT", &url, &token, done).await;
    assert_eq!(next().await.1, json!([]));
}

#[tokio::test]
async fn a_show_tmdb_lacks_comes_from_tvdb() {
    let s = with_metadata().await;
    let token = s.admin().await;
    s.write("Motoring/Motoring S01E01.mkv", b"one");
    let library = s.fetched(&token, "tv").await;
    let show = s
        .details(&token, &format!("library={library}&series=Motoring"))
        .await;
    assert_eq!(show["overview"], "Cars.");
    let poster = show["poster"].as_str().unwrap();
    let (status, _) = s
        .call("GET", &format!("/api/artwork/{poster}"), "", Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    let items = s.items(&token).await;
    assert_eq!(items[0]["title"], "First Lap");
}

#[tokio::test]
async fn filler_is_hidden_only_for_who_asks() {
    let s = with_metadata().await;
    let token = s.admin().await;
    s.write("Show/Show S01E01.mkv", b"one");
    s.write("Show/Show S01E02.mkv", b"two!");
    s.fetched(&token, "anime").await;
    let titles = async || {
        let items = s.items(&token).await;
        items
            .iter()
            .map(|i| i["title"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(titles().await, ["Zebra", "Aardvark"]);

    let hide = |on: bool| json!({ "hide_filler": on });
    let (status, _) = s.call("PUT", "/api/preferences", &token, hide(true)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // The list is read behind the scenes.
    for _ in 0..500 {
        if titles().await.len() == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(titles().await, ["Zebra"]);

    // A show that is not in the library yet has its list saved all the same.
    let saved = || {
        s.app
            .db()
            .query_row(
                "SELECT COUNT(*) FROM filler_lists WHERE path = '/shows/not-here'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
    };
    for _ in 0..500 {
        if saved() == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(saved(), 1);

    // Marking the whole show leaves the hidden episode alone.
    let items = s.items(&token).await;
    let show = json!({ "library": items[0]["library_id"], "series": "Show" });
    let marks = |watched: bool| json!({ "items": [], "shows": [show], "watched": watched });
    let (status, _) = s.call("POST", "/api/watched", &token, marks(true)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(s.items(&token).await[0]["watched"], true);

    // Showing it again brings it back, still unwatched.
    s.call("PUT", "/api/preferences", &token, hide(false)).await;
    let items = s.items(&token).await;
    assert_eq!(items[1]["title"], "Aardvark");
    assert_eq!(items[1]["watched"], false);
}

#[tokio::test]
async fn saved_filler_lists_outlast_the_site() {
    let s = with_metadata().await;
    let token = s.admin().await;
    s.write("Show/Show S01E01.mkv", b"one");
    s.write("Show/Show S01E02.mkv", b"two!");
    s.fetched(&token, "anime").await;
    let hide = json!({ "hide_filler": true });
    s.call("PUT", "/api/preferences", &token, hide).await;
    for _ in 0..500 {
        if s.items(&token).await.len() == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }

    // A year on, the site answers with nothing of use.
    s.app
        .db()
        .execute("UPDATE filler_lists SET fetched_at = 0", [])
        .unwrap();
    s.app
        .db()
        .execute("UPDATE item_meta SET filler = 0", [])
        .unwrap();
    let library: i64 = s
        .app
        .db()
        .query_row("SELECT id FROM libraries", [], |r| r.get(0))
        .unwrap();
    // Nothing listens here.
    crate::filler::update_from(&s.app, "http://127.0.0.1:1", library).await;
    assert_eq!(s.items(&token).await.len(), 1);
}

#[tokio::test]
async fn family_accounts_see_only_what_they_are_given() {
    let s = server();
    let token = s.admin().await;
    s.write("Film.mkv", b"one");
    let body = json!({"name": "L", "media": "movies", "path": s.media.path()});
    let (_, library) = s.call("POST", "/api/libraries", &token, body).await;
    s.scan(&token, library["id"].as_i64().unwrap()).await;

    let person = json!({"username": "sam", "password": "battery staple", "library_ids": []});
    let (status, _) = s.call("POST", "/api/users", &token, person).await;
    assert_eq!(status, StatusCode::CREATED);
    let signing = json!({"username": "sam", "password": "battery staple"});
    let (_, session) = s.call("POST", "/api/login", "", signing.clone()).await;
    let sam = session["token"].as_str().unwrap().to_owned();
    assert_eq!(s.items(&sam).await.len(), 0);
    let (status, _) = s.call("GET", "/api/users", &sam, Value::Null).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (_, people) = s.call("GET", "/api/users", &token, Value::Null).await;
    let (admin, id) = (people[0]["id"].clone(), people[1]["id"].clone());
    let url = format!("/api/users/{id}");
    let given = json!({"library_ids": [library["id"]]});
    let (status, _) = s.call("PUT", &url, &token, given).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(s.items(&sam).await.len(), 1);

    // One library at a time, leaving the rest alone.
    let taken = json!({"library": [library["id"], false]});
    s.call("PUT", &url, &token, taken).await;
    assert_eq!(s.items(&sam).await.len(), 0);
    let back = json!({"library": [library["id"], true]});
    s.call("PUT", &url, &token, back).await;
    assert_eq!(s.items(&sam).await.len(), 1);

    // The administrator is not changed or removed this way.
    let own = format!("/api/users/{admin}");
    let (status, _) = s.call("DELETE", &own, &token, Value::Null).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Two devices; changing the password signs the other one out.
    let (_, second) = s.call("POST", "/api/login", "", signing).await;
    let second = second["token"].as_str().unwrap().to_owned();
    let (_, devices) = s.call("GET", "/api/devices", &sam, Value::Null).await;
    assert_eq!(devices.as_array().unwrap().len(), 2);
    assert_eq!(devices[0]["current"], true);
    let wrong = json!({"current": "nope", "new": "another one here"});
    let (status, _) = s.call("PUT", "/api/password", &sam, wrong).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let right = json!({"current": "battery staple", "new": "another one here"});
    let (status, _) = s.call("PUT", "/api/password", &sam, right).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = s.call("GET", "/api/items", &second, Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(s.items(&sam).await.len(), 1);

    // Removed along with their sessions.
    let (status, _) = s.call("DELETE", &url, &token, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = s.call("GET", "/api/items", &sam, Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

fn gzipped(text: &str) -> Vec<u8> {
    use std::io::Write;
    let mut out = flate2::write::GzEncoder::new(Vec::new(), Default::default());
    out.write_all(text.as_bytes()).unwrap();
    out.finish().unwrap()
}

#[tokio::test]
async fn ratings_say_whose_they_are() {
    let s = with_metadata().await;
    let token = s.admin().await;
    s.write("The.Matrix.1999.mkv", b"one");
    s.fetched(&token, "movies").await;
    let target = format!("item={}", s.items(&token).await[0]["id"]);

    // Without IMDb's file yet, the source's own rating says it is TMDB's.
    assert_eq!(s.details(&token, &target).await["rated_by"], "TMDB");
    crate::ratings::update(&s.app).await;
    let details = s.details(&token, &target).await;
    assert_eq!(details["imdb"], 8.7);
    assert_eq!(details["tomatoes"], Value::Null);

    let url = "/api/metadata/omdb";
    let (status, _) = s.call("PUT", url, &token, json!({"key": "wrong"})).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let (status, _) = s.call("PUT", url, &token, json!({"key": "goodkey"})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    crate::ratings::update(&s.app).await;
    assert_eq!(s.details(&token, &target).await["tomatoes"], 83);

    let (status, _) = s.call("PUT", url, &token, json!({"key": ""})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(s.details(&token, &target).await["tomatoes"], Value::Null);
}

#[tokio::test]
async fn a_chosen_poster_survives_a_refresh() {
    let s = with_metadata().await;
    let token = s.admin().await;
    s.write("The.Matrix.1999.mkv", b"one");
    s.fetched(&token, "movies").await;
    let item = s.items(&token).await[0]["id"].as_i64().unwrap();
    let url = format!("/api/posters?item={item}");

    // Only one that was offered can be picked.
    let (status, _) = s
        .call("PUT", &url, &token, json!({"name": "other.jpg"}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, choices) = s.call("GET", &url, &token, Value::Null).await;
    assert_eq!(choices["options"], json!(["other.jpg"]));
    let (status, _) = s
        .call("PUT", &url, &token, json!({"name": "other.jpg"}))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let refresh = format!("/api/details/refresh?item={item}");
    let (status, _) = s.call("POST", &refresh, &token, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(s.items(&token).await[0]["poster"], "other.jpg");

    // Handing the choice back gets TMDB's usual one again.
    s.call("DELETE", &url, &token, Value::Null).await;
    s.call("POST", &refresh, &token, Value::Null).await;
    assert_eq!(s.items(&token).await[0]["poster"], "film.jpg");

    // Something that is not a picture is refused.
    let (status, _) = s
        .call("POST", &url, &token, json!({"not": "a picture"}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
