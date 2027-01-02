//! Notices files arriving, going or being renamed, and scans that library once
//! things have been quiet for a while, so a new download shows up without
//! waiting for the next scheduled scan.
//!
//! Only changes made on the machine itself are reported by the system: files
//! added to a network share from elsewhere wait for the scheduled scan, which
//! also covers any folder that cannot be watched.

use crate::api::{self, Failure, Shared};
use notify::{Event, EventKind, RecursiveMode, Watcher};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Quiet this long means a copy or download has finished arriving.
pub const QUIET: Duration = Duration::from_secs(60);

/// A library is scanned for changes no more often than this many quiet spells,
/// so that downloads arriving one after another do not keep the disks busy.
const APART: u32 = 5;

type Changes = Arc<Mutex<HashMap<i64, Instant>>>;

/// Whether an event could change what a scan finds.
fn matters(event: &Event) -> bool {
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    event.paths.iter().any(|path| {
        // A folder has no ending to go by, and may bring a season with it.
        path.extension()
            .is_none_or(|e| e.to_str().is_some_and(crate::scan::is_video))
    })
}

fn folders(app: &Shared) -> Vec<(i64, PathBuf)> {
    // Switching automatic checks off switches this off too.
    if api::settings(&app.db()).map_or(true, |s| s.scan_minutes == 0) {
        return Vec::new();
    }
    let found: rusqlite::Result<Vec<(i64, String)>> = app
        .db()
        .prepare("SELECT library_id, path FROM folders ORDER BY library_id, path")
        .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect());
    found
        .unwrap_or_default()
        .into_iter()
        .map(|(library, path)| (library, PathBuf::from(path)))
        .collect()
}

fn watch(watched: &[(i64, PathBuf)], changes: &Changes) -> Option<impl Watcher + use<>> {
    let folders = watched.to_vec();
    let changes = changes.clone();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        let Ok(event) = event else { return };
        if !matters(&event) {
            return;
        }
        let mut changes = changes.lock().unwrap_or_else(|e| e.into_inner());
        for (library, folder) in &folders {
            if event.paths.iter().any(|p| p.starts_with(folder)) {
                changes.insert(*library, Instant::now());
            }
        }
    })
    .map_err(|e| eprintln!("cannot watch for new files: {e}"))
    .ok()?;
    for (_, folder) in watched {
        if Path::new(folder).is_dir()
            && let Err(e) = watcher.watch(folder, RecursiveMode::Recursive)
        {
            eprintln!("cannot watch a library folder; it is still scanned on schedule: {e}");
        }
    }
    Some(watcher)
}

/// Runs for the life of the server.
pub async fn run(app: Shared, quiet: Duration) {
    let changes = Changes::default();
    let mut watched = Vec::new();
    let mut scanned = HashMap::<i64, Instant>::new();
    let mut _watcher = None;
    loop {
        let wanted = folders(&app);
        if wanted != watched {
            // Setting up walks every folder, which can take a while.
            let (list, into) = (wanted.clone(), changes.clone());
            _watcher = tokio::task::spawn_blocking(move || watch(&list, &into))
                .await
                .ok()
                .flatten();
            watched = wanted;
        }
        tokio::time::sleep(quiet / 6).await;
        if watched.is_empty() {
            // Switched off, or no folders: what was waiting is dropped too.
            changes.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        let settled: Vec<i64> = {
            let mut changes = changes.lock().unwrap_or_else(|e| e.into_inner());
            let settled = changes
                .iter()
                .filter(|(library, last)| {
                    last.elapsed() >= quiet
                        && scanned
                            .get(library)
                            .is_none_or(|at| at.elapsed() >= quiet * APART)
                })
                .map(|(library, _)| *library)
                .collect::<Vec<_>>();
            changes.retain(|library, _| !settled.contains(library));
            settled
        };
        for library in settled {
            scanned.insert(library, Instant::now());
            match api::run_scan(&app, library).await {
                // Only something new has details to be fetched.
                Ok(report) if report.added > 0 => {
                    crate::metadata::fetch_in_background(&app, library);
                }
                Ok(_) => {}
                Err(Failure(_, why)) => {
                    eprintln!("scan of library {library} after a change: {why}");
                }
            }
        }
    }
}
