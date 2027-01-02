//! Incremental library scan. Opens media read-only and never writes to it.

use fenrir_domain::api::ScanReport;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const VIDEO: &[&str] = &["mkv", "mp4", "m4v", "webm", "avi", "mov", "ts"];

/// Whether a file's ending is one the scanner takes in.
pub fn is_video(ending: &str) -> bool {
    VIDEO.contains(&ending.to_ascii_lowercase().as_str())
}
const CHUNK: u64 = 64 * 1024;

#[derive(Debug, Clone)]
pub struct Known {
    pub id: i64,
    pub folder: i64,
    pub rel_path: String,
    pub size: i64,
    pub mtime: i64,
    pub fingerprint: String,
}

#[derive(Debug)]
pub struct Found {
    folder: i64,
    rel_path: String,
    size: i64,
    mtime: i64,
    fingerprint: String,
}

#[derive(Debug)]
pub struct Plan {
    unchanged: Vec<i64>,
    /// Existing rows that now describe this file (moved or touched).
    updated: Vec<(i64, Found)>,
    /// New content at a known path: same items, new edition.
    replaced: Vec<(i64, Found)>,
    added: Vec<Found>,
    missing: Vec<i64>,
    errors: usize,
}

/// Samples five evenly spread blocks. Not proof of identical content, which is
/// why matches are only trusted when they are unambiguous.
fn fingerprint(path: &Path, size: u64) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = Vec::new();
    let last = size.saturating_sub(CHUNK);
    for quarter in 0..=4 {
        file.seek(SeekFrom::Start(last / 4 * quarter))?;
        buffer.clear();
        (&mut file).take(CHUNK).read_to_end(&mut buffer)?;
        hash.update(&buffer);
    }
    Ok(hex::encode(hash.finalize()))
}

/// Walks a library's folders without touching the database, so no lock is held
/// during disk I/O. A folder given as `None`, or unreadable, is left alone.
pub fn plan(folders: &[(i64, Option<PathBuf>)], known: &[Known]) -> io::Result<Plan> {
    // An unmounted or unreadable folder must not look like an emptied one.
    let readable: Vec<(i64, &Path)> = folders
        .iter()
        .filter_map(|(id, root)| Some((*id, root.as_deref()?)))
        .filter(|(_, root)| std::fs::read_dir(root).is_ok())
        .collect();
    if readable.is_empty() {
        return Err(io::ErrorKind::NotFound.into());
    }

    // Files of skipped folders take no part, so nothing is "moved" out of them.
    let mut by_path: HashMap<(i64, String), &Known> = known
        .iter()
        .filter(|k| readable.iter().any(|(id, _)| *id == k.folder))
        .map(|k| ((k.folder, k.rel_path.clone()), k))
        .collect();
    let mut plan = Plan {
        unchanged: vec![],
        updated: vec![],
        replaced: vec![],
        added: vec![],
        missing: vec![],
        errors: folders.len() - readable.len(),
    };
    let mut candidates: Vec<(i64, PathBuf, String, i64, i64)> = vec![];

    for &(folder, root) in &readable {
        // Symlinks are not followed, which keeps the scan inside the folder.
        for entry in walkdir::WalkDir::new(root).sort_by_file_name() {
            let Ok(entry) = entry else {
                plan.errors += 1;
                continue;
            };
            let is_video = entry
                .path()
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(is_video);
            if !entry.file_type().is_file() || !is_video {
                continue;
            }
            let relative = entry.path().strip_prefix(root).ok().and_then(Path::to_str);
            let (Some(relative), Ok(meta)) = (relative, entry.metadata()) else {
                plan.errors += 1;
                continue;
            };
            // A backslash is a legal filename character outside Windows.
            let relative = if cfg!(windows) {
                relative.replace('\\', "/")
            } else {
                relative.to_owned()
            };
            let size = meta.len() as i64;
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos() as i64);
            match by_path.get(&(folder, relative.clone())) {
                Some(k) if k.size == size && k.mtime == mtime => {
                    plan.unchanged.push(k.id);
                    by_path.remove(&(folder, relative.clone()));
                }
                _ => candidates.push((folder, entry.into_path(), relative, size, mtime)),
            }
        }
    }

    let mut unmatched = Vec::new();
    for (folder, path, rel_path, size, mtime) in candidates {
        match fingerprint(&path, size as u64) {
            Ok(fingerprint) => unmatched.push(Found {
                folder,
                rel_path,
                size,
                mtime,
                fingerprint,
            }),
            Err(_) => plan.errors += 1,
        }
    }

    let mut free: HashMap<i64, &Known> = by_path.values().map(|k| (k.id, *k)).collect();
    let same = |k: &Known, f: &Found| k.size == f.size && k.fingerprint == f.fingerprint;

    // 1. Same path, same content, new modification time.
    let mut moved = Vec::new();
    for found in unmatched {
        match by_path.get(&(found.folder, found.rel_path.clone())) {
            Some(k) if same(k, &found) => {
                free.remove(&k.id);
                plan.updated.push((k.id, found));
            }
            _ => moved.push(found),
        }
    }
    // 2. Moves, only when exactly one old and one new file share the content.
    // Before the path fallback, so swapped files keep their identities.
    let mut copies: HashMap<(i64, String), usize> = HashMap::new();
    for f in &moved {
        *copies.entry((f.size, f.fingerprint.clone())).or_default() += 1;
    }
    let mut rest = Vec::new();
    for found in moved {
        let candidates: Vec<i64> = free
            .values()
            .filter(|k| same(k, &found))
            .map(|k| k.id)
            .collect();
        match candidates[..] {
            [id] if copies[&(found.size, found.fingerprint.clone())] == 1 => {
                free.remove(&id);
                plan.updated.push((id, found));
            }
            _ => rest.push(found),
        }
    }
    // 3. Different content at a known path is a replacement of that item.
    for found in rest {
        match free
            .values()
            .find(|k| k.folder == found.folder && k.rel_path == found.rel_path)
            .map(|k| k.id)
        {
            Some(id) => {
                free.remove(&id);
                plan.replaced.push((id, found));
            }
            None => plan.added.push(found),
        }
    }
    // If anything could not be read, absence proves nothing.
    if plan.errors == 0 {
        plan.missing = free.into_keys().collect();
    }
    Ok(plan)
}

pub fn known(conn: &Connection, library_id: i64) -> rusqlite::Result<Vec<Known>> {
    conn.prepare(
        "SELECT id, rel_path, size, mtime, fingerprint, folder_id FROM files WHERE library_id = ?1",
    )?
    .query_map([library_id], |r| {
        Ok(Known {
            id: r.get(0)?,
            rel_path: r.get(1)?,
            size: r.get(2)?,
            mtime: r.get(3)?,
            fingerprint: r.get(4)?,
            folder: r.get(5)?,
        })
    })?
    .collect()
}

pub fn apply(conn: &mut Connection, library_id: i64, plan: Plan) -> rusqlite::Result<ScanReport> {
    let known_path: HashMap<i64, (i64, String)> = known(conn, library_id)?
        .into_iter()
        .map(|k| (k.id, (k.folder, k.rel_path)))
        .collect();
    let report = ScanReport {
        added: plan.added.len(),
        moved: plan
            .updated
            .iter()
            .filter(|(id, f)| {
                known_path
                    .get(id)
                    .is_some_and(|(folder, p)| (*folder, p) != (f.folder, &f.rel_path))
            })
            .count(),
        replaced: plan.replaced.len(),
        unchanged: plan.unchanged.len(),
        missing: plan.missing.len(),
        errors: plan.errors,
    };
    let tx = conn.transaction()?;
    for id in &plan.unchanged {
        tx.execute("UPDATE files SET present = 1 WHERE id = ?1", [id])?;
    }
    for id in &plan.missing {
        tx.execute("UPDATE files SET present = 0 WHERE id = ?1", [id])?;
    }
    // Park moved rows first: two files may have swapped paths.
    for (id, _) in &plan.updated {
        tx.execute(
            "UPDATE files SET rel_path = '//moving/' || id WHERE id = ?1",
            [id],
        )?;
    }
    for (id, f) in &plan.updated {
        // A missing row may still hold the destination path.
        retire(&tx, f.folder, &f.rel_path)?;
        tx.execute(
            "UPDATE files SET rel_path = ?2, size = ?3, mtime = ?4, fingerprint = ?5, folder_id = ?6, present = 1 WHERE id = ?1",
            params![id, f.rel_path, f.size, f.mtime, f.fingerprint, f.folder],
        )?;
    }
    for (id, f) in &plan.replaced {
        // The old edition, with its resume position, is left behind.
        tx.execute("INSERT INTO editions DEFAULT VALUES", [])?;
        let edition = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO edition_items (edition_id, item_id)
             SELECT ?1, item_id FROM edition_items WHERE edition_id = (SELECT edition_id FROM files WHERE id = ?2)",
            params![edition, id],
        )?;
        tx.execute(
            "UPDATE files SET edition_id = ?2, size = ?3, mtime = ?4, fingerprint = ?5, present = 1 WHERE id = ?1",
            params![id, edition, f.size, f.mtime, f.fingerprint],
        )?;
    }
    for f in &plan.added {
        retire(&tx, f.folder, &f.rel_path)?;
        let (series, title) = describe(&f.rel_path);
        tx.execute(
            "INSERT INTO items (library_id, title, series) VALUES (?1, ?2, ?3)",
            params![library_id, title, series],
        )?;
        let item = tx.last_insert_rowid();
        tx.execute("INSERT INTO editions DEFAULT VALUES", [])?;
        let edition = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO edition_items (edition_id, item_id) VALUES (?1, ?2)",
            params![edition, item],
        )?;
        tx.execute(
            "INSERT INTO files (library_id, edition_id, rel_path, size, mtime, fingerprint, present, folder_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7)",
            params![library_id, edition, f.rel_path, f.size, f.mtime, f.fingerprint, f.folder],
        )?;
    }
    tx.commit()?;
    Ok(report)
}

/// Frees a path held by a row for a file that is no longer there. The row is
/// kept so that its edition, and the state attached to it, can come back.
fn retire(conn: &Connection, folder: i64, rel_path: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE files SET rel_path = '//gone/' || id, present = 0 WHERE folder_id = ?1 AND rel_path = ?2",
        params![folder, rel_path],
    )?;
    Ok(())
}

/// (series folder, display title) from a library-relative path.
fn describe(rel_path: &str) -> (Option<String>, String) {
    let series = rel_path.split_once('/').map(|(first, _)| first.to_string());
    let title = Path::new(rel_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(rel_path);
    (series, title.to_string())
}
