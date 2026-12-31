use std::fs::{self, File};
use std::io::{Cursor, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};

use rusqlite::DatabaseName;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use walkdir::WalkDir;
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

use crate::db::{open_project_db_readonly, validate_project_db};
use crate::state::{project_db_path, read_project_id_readonly, OpenProject};

const MAX_ENTRIES: usize = 5_000;
const MAX_ENTRY_BYTES: u64 = 128 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
// Allow space for the ZIP directory and compression overhead.
pub(super) const MAX_DOWNLOAD_BYTES: usize = MAX_TOTAL_BYTES as usize + 16 * 1024 * 1024;

pub struct Snapshot {
    root: PathBuf,
    project_id: String,
    database: Vec<u8>,
    evidence: Value,
}

impl Snapshot {
    // Read a consistent SQLite image including committed WAL pages. Release the
    // project lock before compressing files or waiting for the network.
    pub fn capture(open: &OpenProject) -> Result<Self, String> {
        let tx = open.db.unchecked_transaction().map_err(|e| e.to_string())?;
        let size: u64 = tx
            .query_row(
                "SELECT page_count * page_size FROM pragma_page_count, pragma_page_size",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if size > MAX_ENTRY_BYTES {
            return Err("ARCHIVE_ENTRY_TOO_LARGE".into());
        }
        let version: i64 = tx
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(|e| e.to_string())?;
        let (tables, fields, ddl): (u64, u64, String) = tx.query_row(
            "SELECT COUNT(*), SUM((SELECT COUNT(*) FROM pragma_table_info(t.name))), group_concat(t.sql, char(10) ORDER BY t.name)
             FROM sqlite_master t WHERE t.type='table' AND t.name NOT LIKE 'sqlite_%'",
            [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ).map_err(|e| e.to_string())?;
        let database = tx
            .serialize(DatabaseName::Main)
            .map_err(|e| e.to_string())?
            .to_vec();
        tx.commit().map_err(|e| e.to_string())?;
        Ok(Self {
            root: open.root_path.clone(),
            project_id: open.project_id.clone(),
            database,
            evidence: json!({
                "schemaVersion": version, "schemaFingerprint": crate::state::sha256_hex(&ddl),
                "tableCount": tables, "fieldCount": fields
            }),
        })
    }

    fn write<W: Write + Seek>(&self, dest: W) -> Result<(W, usize), String> {
        if read_project_id_readonly(&self.root).as_ref() != Some(&self.project_id) {
            return Err("PORTABLE_ARCHIVE_SOURCE_CHANGED".into());
        }
        let mut zip = ZipWriter::new(dest);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        if crate::state::is_book_file(&self.root) {
            zip.start_file(".ai-novel/project.db", options)
                .map_err(|e| e.to_string())?;
            zip.write_all(&self.database).map_err(|e| e.to_string())?;
            zip.start_file(".ai-novel/project.id", options)
                .map_err(|e| e.to_string())?;
            zip.write_all(self.project_id.as_bytes())
                .map_err(|e| e.to_string())?;
            return Ok((zip.finish().map_err(|e| e.to_string())?, 2));
        }
        let db_path = project_db_path(&self.root);
        let mut count = 0;
        let mut total = 0;
        let mut wrote_db = false;
        for entry in WalkDir::new(&self.root)
            .into_iter()
            .filter_entry(|e| e.file_name() != ".git")
        {
            let entry = entry.map_err(|e| e.to_string())?;
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let rel = path
                .strip_prefix(&self.root)
                .map_err(|e| e.to_string())?
                .to_str()
                .ok_or("PORTABLE_ARCHIVE_SOURCE_UNSAFE")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            if rel.ends_with(".DS_Store")
                || ["-wal", "-shm", "-journal"].iter().any(|suffix| {
                    rel.strip_suffix(suffix)
                        .is_some_and(|base| self.root.join(base) == db_path)
                })
            {
                continue;
            }
            if rel.contains('\\') {
                return Err("PORTABLE_ARCHIVE_SOURCE_UNSAFE".into());
            }
            count += 1;
            if count > MAX_ENTRIES {
                return Err("ARCHIVE_ENTRY_LIMIT_EXCEEDED".into());
            }
            zip.start_file(rel, options).map_err(|e| e.to_string())?;
            let bytes = if path == db_path {
                zip.write_all(&self.database).map_err(|e| e.to_string())?;
                wrote_db = true;
                self.database.len() as u64
            } else {
                let file = File::open(path).map_err(|e| e.to_string())?;
                std::io::copy(&mut file.take(MAX_ENTRY_BYTES + 1), &mut zip)
                    .map_err(|e| e.to_string())?
            };
            if bytes > MAX_ENTRY_BYTES {
                return Err("ARCHIVE_ENTRY_TOO_LARGE".into());
            }
            total += bytes;
            if total > MAX_TOTAL_BYTES {
                return Err("ARCHIVE_TOTAL_SIZE_EXCEEDED".into());
            }
        }
        if !wrote_db || read_project_id_readonly(&self.root).as_ref() != Some(&self.project_id) {
            return Err("PORTABLE_ARCHIVE_SOURCE_CHANGED".into());
        }
        Ok((zip.finish().map_err(|e| e.to_string())?, count))
    }

    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        Ok(self.write(Cursor::new(Vec::new()))?.0.into_inner())
    }

    pub fn export(&self, target: &Path) -> Result<Value, String> {
        let parent = target
            .parent()
            .ok_or("PORTABLE_ARCHIVE_TARGET_UNWRITABLE")?;
        if target.starts_with(&self.root)
            || target
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("leek"))
            || parent
                .canonicalize()
                .map_err(|e| e.to_string())?
                .starts_with(self.root.canonicalize().map_err(|e| e.to_string())?)
        {
            return Err("PORTABLE_TARGET_INSIDE_SOURCE".into());
        }
        // A failed export must not truncate the author's previous backup.
        let temp = parent.join(format!(".leekwriter-{}.tmp", Uuid::new_v4()));
        let file = File::create_new(&temp).map_err(|e| e.to_string())?;
        let result = (|| {
            let (file, count) = self.write(file)?;
            file.sync_all().map_err(|e| e.to_string())?;
            let size = file.metadata().map_err(|e| e.to_string())?.len();
            drop(file);
            let digest = hash_file(&temp)?;
            fs::rename(&temp, target).map_err(|e| e.to_string())?;
            Ok(json!({
                "originProjectId": self.project_id, "snapshotGeneration": Uuid::new_v4().to_string(),
                "targetSha256": digest, "targetByteSize": size, "sourceEvidence": self.evidence,
                "entryCount": count, "requiresRuntimeFreezeGuard": true
            }))
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }
}

fn hash_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash).map_err(|e| e.to_string())?;
    Ok(hex::encode(hash.finalize()))
}

fn is_project_db_sidecar(rel: &Path) -> bool {
    let normalized = rel.to_string_lossy().replace('\\', "/");
    matches!(
        normalized.as_str(),
        ".ai-novel/project.db-wal"
            | ".ai-novel/project.db-shm"
            | ".ai-novel/project.db-journal"
            | "project.db-wal"
            | "project.db-shm"
            | "project.db-journal"
    )
}

// Both restore routes own only a newly created child, never the selected parent.
pub fn restore_copy<R: Read + Seek>(source: R, dest: &Path) -> Result<Value, String> {
    let mut zip = ZipArchive::new(source).map_err(|_| "PORTABLE_ARCHIVE_INVALID")?;
    if zip.len() > MAX_ENTRIES {
        return Err("ARCHIVE_ENTRY_LIMIT_EXCEEDED".into());
    }
    let output = dest.with_file_name(format!(
        "{}.leek",
        dest.file_name()
            .ok_or("PORTABLE_ARCHIVE_INVALID")?
            .to_string_lossy()
    ));
    if dest.exists() || output.exists() {
        return Err("PORTABLE_RESTORE_TARGET_EXISTS".into());
    }
    let staging = dest.with_file_name(format!(".leek-restore-{}", Uuid::new_v4()));
    let dest = staging.as_path();
    fs::create_dir(dest).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => "PORTABLE_RESTORE_TARGET_EXISTS",
        _ => "PORTABLE_ARCHIVE_TARGET_UNWRITABLE",
    })?;
    let result = (|| {
        let mut total = 0;
        for i in 0..zip.len() {
            let entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let rel = entry
                .enclosed_name()
                .ok_or("ARCHIVE_PATH_TRAVERSAL_REJECTED")?;
            if entry.is_symlink()
                || entry.name().contains('\\')
                || rel.components().any(|c| !matches!(c, Component::Normal(_)))
            {
                return Err("ARCHIVE_PATH_TRAVERSAL_REJECTED".into());
            }
            if is_project_db_sidecar(&rel) {
                return Err("PORTABLE_ARCHIVE_INVALID".into());
            }
            if entry.size() > MAX_ENTRY_BYTES {
                return Err("ARCHIVE_ENTRY_TOO_LARGE".into());
            }
            let path = dest.join(rel);
            if entry.is_dir() {
                fs::create_dir_all(path).map_err(|e| e.to_string())?;
                continue;
            }
            fs::create_dir_all(path.parent().ok_or("PORTABLE_ARCHIVE_INVALID")?)
                .map_err(|e| e.to_string())?;
            let mut out = File::create_new(path).map_err(|e| e.to_string())?;
            let bytes = std::io::copy(&mut entry.take(MAX_ENTRY_BYTES + 1), &mut out)
                .map_err(|e| e.to_string())?;
            if bytes > MAX_ENTRY_BYTES {
                return Err("ARCHIVE_ENTRY_TOO_LARGE".into());
            }
            total += bytes;
            if total > MAX_TOTAL_BYTES {
                return Err("ARCHIVE_TOTAL_SIZE_EXCEEDED".into());
            }
        }
        let conn = open_project_db_readonly(dest).map_err(|_| "PORTABLE_ARCHIVE_INVALID")?;
        validate_project_db(&conn)?;
        let integrity: String = conn
            .query_row("PRAGMA quick_check(1)", [], |r| r.get(0))
            .map_err(|_| "PORTABLE_ARCHIVE_INVALID")?;
        if integrity != "ok" {
            return Err("PORTABLE_ARCHIVE_INVALID".into());
        }
        let origin_id = read_project_id_readonly(dest).ok_or("PORTABLE_ARCHIVE_INVALID")?;
        // Reserve the destination exclusively. Only remove it on errors after we own it.
        File::create_new(&output).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => "PORTABLE_RESTORE_TARGET_EXISTS",
            _ => "PORTABLE_ARCHIVE_TARGET_UNWRITABLE",
        })?;
        let copy = (|| {
            conn.backup(DatabaseName::Main, &output, None)
                .map_err(|e| e.to_string())?;
            let single = crate::db::open_existing_project_db(&output)?;
            // The staging directory contains only validated archive entries.
            let new_id = crate::db::finish_copy(&single, dest, &[""])?;
            drop(single);
            Ok(json!({
                "originProjectId": origin_id, "targetProjectId": new_id,
                "targetProjectRoot": output, "snapshotGeneration": Uuid::new_v4().to_string(),
                "portableDatabaseSha256": hash_file(&output)?,
                "requiresRuntimeFreezeGuard": true
            }))
        })();
        if copy.is_err() {
            let _ = fs::remove_file(&output);
        }
        copy
    })();
    let _ = fs::remove_dir_all(dest);
    result
}
