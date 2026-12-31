pub mod schema;

use std::fs;
use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::state::project_db_path;

pub fn open_or_init_project_db(project_root: &Path) -> Result<Connection, String> {
    let db_path = project_db_path(project_root);
    if let Some(parent) = db_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("PROJECT_OPEN_IO_FAILED: {e}"))?;
    }
    let conn = Connection::open(&db_path).map_err(|e| format!("PROJECT_OPEN_IO_FAILED: {e}"))?;
    configure_project(conn, crate::state::has_book_file_extension(project_root))
}

/// Opening an existing book must never initialize an unrelated directory or database.
pub fn open_existing_project_db(root: &Path) -> Result<Connection, String> {
    let path = project_db_path(root);
    if root.join(".ai-novel").is_symlink() || path.is_symlink() {
        return Err("PROJECT_DIRECTORY_UNSAFE".into());
    }
    if !path.is_file() {
        return Err("PROJECT_OPEN_EMPTY".into());
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|_| "PROJECT_OPEN_IO_FAILED")?;
    validate_project_db(&conn)?;
    configure_project(conn, crate::state::is_book_file(root))
}

pub fn validate_project_db(conn: &Connection) -> Result<(), String> {
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(|_| "PROJECT_OPEN_DAMAGED")?;
    if version > schema::CURRENT_SCHEMA_VERSION {
        return Err("NEWER_SCHEMA_READ_ONLY".into());
    }
    let recognized: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='project_core')",
            [],
            |r| r.get(0),
        )
        .map_err(|_| "PROJECT_OPEN_DAMAGED")?;
    if !recognized {
        return Err("UNRECOGNIZED_SCHEMA".into());
    }
    conn.query_row(
        "SELECT project_name FROM project_core WHERE id='main'",
        [],
        |_| Ok(()),
    )
    .map_err(|_| "CORRUPT_SCHEMA".into())
}

fn configure_project(conn: Connection, single: bool) -> Result<Connection, String> {
    // DELETE keeps rollback protection during a transaction without persistent WAL files.
    conn.pragma_update(None, "journal_mode", if single { "DELETE" } else { "WAL" })
        .map_err(|e| e.to_string())?;
    conn.pragma_update(None, "foreign_keys", "ON").ok();
    conn.pragma_update(None, "busy_timeout", 5000).ok();
    schema::ensure_schema_v14(&conn)?;
    if single {
        conn.execute(
            "INSERT OR IGNORE INTO book_identity VALUES(1,?1)",
            [uuid::Uuid::new_v4().to_string()],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(conn)
}

/// 仅供书房预览使用的严格只读打开：不建目录、不写 WAL、不执行迁移。
pub fn open_project_db_readonly(project_root: &Path) -> Result<Connection, String> {
    let db_path = project_db_path(project_root);
    if !db_path.is_file() {
        return Err("PROJECT_DB_NOT_FOUND".to_string());
    }
    let conn = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("PROJECT_PEEK_FAILED: {e}"))?;
    conn.pragma_update(None, "busy_timeout", 1000).ok();
    Ok(conn)
}

/// Convert an old project's owned data without modifying the original. Arbitrary
/// neighboring files in the selected directory are not part of a book.
pub fn finish_copy(
    db: &Connection,
    source: &Path,
    attachment_dirs: &[&str],
) -> Result<String, String> {
    let tx = db.unchecked_transaction().map_err(|e| e.to_string())?;
    let id = uuid::Uuid::new_v4().to_string();
    tx.execute(
        "UPDATE book_identity SET project_id=?1 WHERE singleton=1",
        [&id],
    )
    .map_err(|e| e.to_string())?;
    for data_dir in attachment_dirs {
        let dir = source.join(data_dir);
        if !dir.is_dir() || dir.is_symlink() {
            continue;
        }
        for entry in walkdir::WalkDir::new(dir) {
            let item = entry.map_err(|e| e.to_string())?;
            if !item.file_type().is_file() {
                continue;
            }
            let name = item
                .path()
                .strip_prefix(source)
                .map_err(|e| e.to_string())?
                .to_str()
                .ok_or("INVALID_ATTACHMENT_NAME")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            if name == ".ai-novel/project.id"
                || [".ai-novel/project.db", ".vela/vela.db"]
                    .iter()
                    .any(|base| name == *base || name.starts_with(&format!("{base}-")))
                || name.ends_with(".DS_Store")
            {
                continue;
            }
            if item.metadata().map_err(|e| e.to_string())?.len() > 128 * 1024 * 1024 {
                return Err("ATTACHMENT_TOO_LARGE".into());
            }
            let bytes = fs::read(item.path()).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT OR REPLACE INTO legacy_attachments(name,data) VALUES(?1,?2)",
                rusqlite::params![name, bytes],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(id)
}
