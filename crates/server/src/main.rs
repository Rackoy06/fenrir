mod accounts;
mod api;
mod appearance;
mod auth;
mod dashboard;
mod db;
mod encoder;
mod filler;
mod fingerprint;
mod import;
mod metadata;
mod people;
mod play;
mod playlists;
mod ratings;
mod scan;
mod segments;
mod shoko;
mod subtitles;
#[cfg(test)]
mod tests;
mod tmdb;
mod tvdb;
mod watch;

use std::path::PathBuf;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let data = PathBuf::from(var("FENRIR_DATA").unwrap_or_else(|| "data".into()));
    let bind = var("FENRIR_BIND").unwrap_or_else(|| "127.0.0.1:8940".into());
    let web = var("FENRIR_WEB_DIR").map(PathBuf::from);

    // Used by the container health check, which has no curl.
    if std::env::args().nth(1).as_deref() == Some("health") {
        return health(&bind);
    }

    std::fs::create_dir_all(&data)?;
    let transcode = var("FENRIR_TRANSCODE_DIR").map(PathBuf::from);
    dashboard::apply_restore(&data);
    if data.join("fenrir.db").is_file() {
        dashboard::before_update(&data);
    }
    let app = api::App::new(
        db::open(&data.join("fenrir.db"))?,
        transcode.unwrap_or_else(|| data.join("transcode")),
        data.join("artwork"),
        tmdb::Config::from_env(),
    );

    let listener = tokio::net::TcpListener::bind(&bind)
        .await
        .map_err(|e| format!("cannot listen on {bind}: {e}. Set FENRIR_BIND to a free address."))?;
    println!("Fenrir Media Server listening on http://{bind}");
    if app.needs_setup() {
        println!("No account yet: the first one created becomes the administrator.");
    }
    tokio::spawn(api::scan_on_schedule(app.clone()));
    tokio::spawn(watch::run(app.clone(), watch::QUIET));
    filler::keep_current(&app);
    ratings::keep_current(&app);
    // Places brought over before their lengths were kept.
    let lengths = app.clone();
    tokio::spawn(async move { import::fill_lengths(&lengths).await });
    let copying = app.clone();
    tokio::spawn(async move {
        loop {
            // Ten minutes after starting, then hourly.
            tokio::time::sleep(std::time::Duration::from_secs(600)).await;
            let app = copying.clone();
            let _ = tokio::task::spawn_blocking(move || dashboard::daily(&app)).await;
            tokio::time::sleep(std::time::Duration::from_secs(3000)).await;
        }
    });
    axum::serve(listener, api::router(app, web))
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

fn health(bind: &str) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{Read, Write};
    let port = bind.rsplit(':').next().unwrap_or("8940");
    let mut stream = std::net::TcpStream::connect(format!("127.0.0.1:{port}"))?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
    stream.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    if reply.starts_with("HTTP/1.1 200") {
        Ok(())
    } else {
        Err("unhealthy".into())
    }
}

/// Ctrl+C, and SIGTERM from `docker stop`.
async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("signal handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}
