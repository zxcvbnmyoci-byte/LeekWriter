// Map legacy work-relative text files to embedded records. The SQLite container
// itself must never become a writable target of a text or JSON save.
use crate::state::{resolve_safe_subpath, OpenProject};
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const MAX_VIRTUAL_FILE_BYTES: usize = 16 * 1024 * 1024;

fn is_reserved_attachment_name(name: &str) -> bool {
    name == ".ai-novel/project.id"
        || [".ai-novel/project.db", ".vela/vela.db", "project.db"]
            .iter()
            .any(|base| name == *base || name.starts_with(&format!("{base}-")))
}

pub(super) fn handle(open: &OpenProject, channel: &str, args: &[Value]) -> Result<Value, String> {
    let root = open.root_path.canonicalize().map_err(|e| e.to_string())?;
    let target = resolve_safe_subpath(
        &root,
        args.first().and_then(Value::as_str).ok_or("INVALID_PATH")?,
    )?;
    let name = target
        .strip_prefix(&root)
        .map_err(|_| "INVALID_PATH")?
        .to_str()
        .ok_or("INVALID_PATH")?
        .replace(std::path::MAIN_SEPARATOR, "/");
    let db = &open.db;
    if channel == "fs:list-dir" || channel == "fs:check-exists" {
        let mut stmt = db
            .prepare("SELECT name FROM legacy_attachments")
            .map_err(|e| e.to_string())?;
        let mut entries = BTreeMap::new();
        let prefix = if name.is_empty() {
            String::new()
        } else {
            format!("{name}/")
        };
        for row in stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
        {
            let file = row.map_err(|e| e.to_string())?;
            if channel == "fs:check-exists" && (file == name || file.starts_with(&prefix)) {
                return Ok(json!(true));
            }
            if let Some(rest) = file.strip_prefix(&prefix) {
                let child = rest.split('/').next().unwrap_or("");
                if child.is_empty() || child == "." || child == ".." {
                    continue;
                }
                entries.insert(
                    child.to_string(),
                    json!({"name":child,"path":target.join(child),"isDir":rest.contains('/')}),
                );
            }
        }
        return if channel == "fs:check-exists" {
            Ok(json!(name.is_empty()))
        } else {
            Ok(json!(entries.into_values().collect::<Vec<_>>()))
        };
    }
    if name.is_empty() {
        return Err("INVALID_PATH".into());
    }
    if matches!(channel, "fs:write-file" | "fs:write-json" | "fs:mkdir") {
        if name.starts_with(".ai-novel/avatars/") {
            return Err("IMAGE_AGENT_ONLY".into());
        }
        if is_reserved_attachment_name(&name) {
            return Err("INVALID_PATH".into());
        }
        let (key, data) = match channel {
            "fs:mkdir" => (format!("{name}/"), String::new()),
            "fs:write-json" => (name, args.get(1).ok_or("INVALID_JSON")?.to_string()),
            _ => (
                name,
                args.get(1)
                    .and_then(Value::as_str)
                    .ok_or("INVALID_TEXT")?
                    .to_string(),
            ),
        };
        if data.len() > MAX_VIRTUAL_FILE_BYTES {
            return Err("VIRTUAL_FILE_TOO_LARGE".into());
        }
        db.execute(
            "INSERT OR REPLACE INTO legacy_attachments(name,data) VALUES(?1,?2)",
            params![key, data.as_bytes()],
        )
        .map_err(|e| e.to_string())?;
        return Ok(json!({"success":true,"commitState":"committed"}));
    }
    let content = db
        .query_row(
            "SELECT data FROM legacy_attachments WHERE name=?1",
            [name],
            |r| r.get::<_, Vec<u8>>(0),
        )
        .ok()
        .and_then(|b| String::from_utf8(b).ok());
    if channel == "fs:read-json" {
        let value = content.and_then(|s| serde_json::from_str::<Value>(&s).ok());
        Ok(json!({"success":value.is_some(),"data":value}))
    } else {
        Ok(json!({"success":content.is_some(),"content":content.unwrap_or_default()}))
    }
}
