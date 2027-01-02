use std::fs::{self, File};
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::db::{open_existing_project_db, open_or_init_project_db, open_project_db_readonly};
use crate::handlers::archive::{restore_copy, Snapshot};
use crate::handlers::db_core::read_project_core_value;
use crate::state::{
    now_iso, read_project_id_readonly, same_project_path, sha256_hex, AppState, OpenProject,
    RecentProject,
};

pub(crate) fn sanitize_project_name(raw: &str) -> Result<String, String> {
    if raw.chars().any(|c| c.is_control()) {
        return Err("PROJECT_NAME_INVALID".to_string());
    }
    let cleaned = raw
        .trim()
        .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        return Err("PROJECT_NAME_INVALID".to_string());
    }
    Ok(cleaned)
}

pub(crate) fn create_book(parent: &Path, name: &str, cfg: &Value) -> Result<(PathBuf, String, Connection), String> {
    let name = sanitize_project_name(name)?;
    let path = parent.join(format!("{name}.leek"));
    File::create_new(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => "PROJECT_DIRECTORY_EXISTS",
        std::io::ErrorKind::PermissionDenied => "PROJECT_CREATE_ACCESS_DENIED",
        _ => "PROJECT_CREATE_FAILED",
    })?;
    let created = (|| -> Result<_, String> {
        let conn = open_or_init_project_db(&path)?;
        let id = crate::state::ensure_project_id(&path)?;
        crate::handlers::db_core::update_project_core_from_json(&conn, &json!({
            "projectName": name, "writingLanguage": cfg["writingLanguage"],
            "genre": cfg["genre"], "targetAudience": cfg["targetAudience"]
        }))?;
        Ok((path.clone(), id, conn))
    })();
    if created.is_err() {
        let _ = fs::remove_file(&path);
    }
    created
}

fn open_readonly_backup_source(source_db: &Path) -> Result<Connection, String> {
    match Connection::open_with_flags(source_db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) {
        Ok(conn) => Ok(conn),
        Err(first_err) => {
            // Only fall back to immutable URI mode when no WAL/journal sidecar exists,
            // so read-only mounts work without risking silent loss of uncheckpointed WAL pages.
            let mut wal = source_db.as_os_str().to_os_string();
            wal.push("-wal");
            let mut journal = source_db.as_os_str().to_os_string();
            journal.push("-journal");
            if Path::new(&wal).exists() || Path::new(&journal).exists() {
                return Err(first_err.to_string());
            }
            let raw = source_db.to_string_lossy().replace('\\', "/");
            let encoded = raw
                .replace('%', "%25")
                .replace('?', "%3F")
                .replace('#', "%23");
            let uri = if encoded.starts_with('/') {
                format!("file://{encoded}?immutable=1")
            } else {
                format!("file:///{encoded}?immutable=1")
            };
            Connection::open_with_flags(
                uri,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
            )
            .map_err(|e| e.to_string())
        }
    }
}

fn build_project_data(
    project_id: &str,
    lease_id: &str,
    root_path: &Path,
    conn: &Connection,
) -> Value {
    let core = read_project_core_value(conn).unwrap_or_else(|| json!({}));
    let name = core
        .get("projectName")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            root_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("LeekWriter")
                .to_string()
        });
    let created_at: String = conn
        .query_row(
            "SELECT COALESCE(created_at, datetime('now')) FROM project_core WHERE id = 'main'",
            [],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| now_iso());
    let updated_at: String = conn
        .query_row(
            "SELECT COALESCE(updated_at, datetime('now')) FROM project_core WHERE id = 'main'",
            [],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| now_iso());

    let mut extras = json!({});
    for key in ["volumeTitles", "noteDraft", "introduction"] {
        if let Ok(raw) = conn.query_row("SELECT data FROM book_extras WHERE key=?1", [key], |r| {
            r.get::<_, String>(0)
        }) {
            if let Ok(Value::Object(data)) = serde_json::from_str(&raw) {
                let valid = if key == "volumeTitles" {
                    data.values().all(Value::is_string)
                } else if key == "introduction" {
                    data.get("content").is_some_and(Value::is_string)
                } else {
                    data.get("title").is_some_and(Value::is_string)
                        && data.get("content").is_some_and(Value::is_string)
                        && matches!(
                            data.get("category").and_then(Value::as_str),
                            Some("idea" | "foreshadow" | "quote" | "todo")
                        )
                };
                if valid {
                    extras[key] = Value::Object(data);
                }
            }
        }
    }
    let novel_config = json!({
        "lengthPreset": core["lengthPreset"],
        "premise": core["premise"], "worldbuilding": core["worldbuilding"],
        "genre": core.get("genre").and_then(|v| v.as_str()).unwrap_or(""),
        "subGenre": core.get("subGenre").and_then(|v| v.as_str()).unwrap_or(""),
        "targetAudience": core.get("targetAudience").and_then(|v| v.as_str()).unwrap_or(""),
        "totalChapters": core.get("totalChapters").and_then(|v| v.as_i64()).unwrap_or(100),
        "wordsPerChapter": core.get("wordsPerChapter").and_then(|v| v.as_i64()).unwrap_or(3000),
        "writingLanguage": core.get("writingLanguage").and_then(|v| v.as_str()).unwrap_or("zh-CN"),
        "creativeStrategy": core.get("creativeStrategy").and_then(|v| v.as_str()).unwrap_or("auto"),
        "narrativeThreadDormantChapterThreshold": core.get("narrativeThreadDormantChapterThreshold").and_then(|v| v.as_i64()).unwrap_or(3),
        "plotStructure": core.get("plotStructure").and_then(|v| v.as_str()).unwrap_or("three_act"),
        "narrativePOV": core.get("narrativePov").and_then(|v| v.as_str()).unwrap_or("third_limited"),
        "writingStyle": core.get("writingStyle").and_then(|v| v.as_str()).unwrap_or(""),
        "referenceWorks": core.get("referenceWorks").and_then(|v| v.as_str()).unwrap_or(""),
        "globalGuidance": core.get("globalGuidance").and_then(|v| v.as_str()).unwrap_or(""),
        "goldenFinger": core.get("goldenFinger").and_then(|v| v.as_str()).unwrap_or(""),
        "coreOutline": core.get("coreOutline").and_then(|v| v.as_str()).unwrap_or(""),
        "worldSetting": core.get("worldSetting").and_then(|v| v.as_str()).unwrap_or(""),
        "protagonistProfile": core.get("protagonistProfile").and_then(|v| v.as_str()).unwrap_or(""),
    });

    json!({
        "id": project_id,
        "sessionLease": lease_id,
        "name": name,
        "path": root_path.to_string_lossy(),
        "createdAt": created_at,
        "updatedAt": updated_at,
        "bookExtras":extras,
        "novelConfig": novel_config,
        "characterStates": core["characterStates"].as_str().unwrap_or_default(),
        "aiSources": core["aiSources"],
    })
}

pub fn build_overview(
    project_id: &str,
    root_path: &Path,
    conn: &Connection,
    include_excerpt: bool,
) -> Value {
    let core = read_project_core_value(conn).unwrap_or_else(|| json!({}));
    let name = core
        .get("projectName")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            root_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("LeekWriter")
                .to_string()
        });

    let planned_chapters = core
        .get("totalChapters")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let words_per_chapter = core
        .get("wordsPerChapter")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let setup_ready = !core
        .get("coreOutline")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .is_empty()
        && !core
            .get("genre")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .is_empty()
        && !core
            .get("targetAudience")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .is_empty()
        && planned_chapters > 0
        && words_per_chapter > 0;

    let blueprint_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM blueprints", [], |r| r.get(0))
        .unwrap_or(0);

    let char_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM characters WHERE COALESCE(retired, 0) = 0",
            [],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| {
            conn.query_row("SELECT COUNT(*) FROM characters", [], |r| r.get(0))
                .unwrap_or(0)
        });

    let finalized_chapters: i64 = conn
        .query_row(
            "SELECT COUNT(DISTINCT chapter_number) FROM drafts WHERE status = 'finalized'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let draft_chapters: i64 = conn
        .query_row(
            "SELECT COUNT(DISTINCT chapter_number) FROM drafts WHERE status IN ('draft','reviewed','revised','finalized')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let total_words: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(word_count), 0) FROM drafts d
             WHERE d.id = (
               SELECT d2.id FROM drafts d2
               WHERE d2.chapter_number = d.chapter_number
                 AND d2.status IN ('draft','reviewed','revised','finalized')
               ORDER BY CASE WHEN d2.status = 'finalized' THEN 0 ELSE 1 END ASC, d2.version DESC
               LIMIT 1
             )",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let mut arch_count = 0i64;
    for key in ["premise", "worldbuilding", "synopsis"] {
        if !core
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .is_empty()
        {
            arch_count += 1;
        }
    }
    if char_count > 0 {
        arch_count += 1;
    }

    let excerpt: Option<String> = if include_excerpt {
        conn.query_row(
            "SELECT c.body FROM drafts d JOIN contents c ON c.id = d.content_id
             WHERE d.status IN ('draft','reviewed','revised','finalized')
             ORDER BY d.updated_at DESC LIMIT 1",
            [],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .map(|s| s.chars().take(180).collect())
    } else {
        None
    };

    let revision = sha256_hex(&format!(
        "{project_id}:{name}:{total_words}:{char_count}:{finalized_chapters}:{blueprint_count}"
    ));

    let mut out = json!({
        "state": "ready",
        "projectId": project_id,
        "revision": revision,
        "name": name,
        "totalWords": total_words,
        "characters": char_count,
        "finalizedChapters": finalized_chapters,
        "setupReady": setup_ready,
        "plannedChapters": planned_chapters,
        "stages": [
            { "id": "configuration", "status": if setup_ready { "completed" } else { "in-progress" }, "count": if setup_ready { 4 } else { 1 } },
            { "id": "architecture", "status": if arch_count >= 4 { "completed" } else if arch_count > 0 { "in-progress" } else { "not-started" }, "count": arch_count },
            { "id": "blueprint", "status": if blueprint_count > 0 { "completed" } else { "not-started" }, "count": blueprint_count },
            { "id": "drafting", "status": if draft_chapters > 0 { "in-progress" } else { "not-started" }, "count": draft_chapters },
            { "id": "review", "status": "not-started", "count": 0 },
            { "id": "finalization", "status": if finalized_chapters > 0 && planned_chapters > 0 && finalized_chapters >= planned_chapters { "completed" } else if finalized_chapters > 0 { "in-progress" } else { "not-started" }, "count": finalized_chapters }
        ]
    });
    if let Some(ex) = excerpt {
        out["excerpt"] = json!(ex);
    }
    out
}

pub(crate) fn upsert_recent(
    inner: &mut crate::state::AppInner,
    name: String,
    path: &Path,
    project_id: String,
) -> bool {
    let path_str = path.to_string_lossy().to_string();
    inner
        .recent_projects
        .retain(|item| !same_project_path(path, &item.path));
    inner.recent_projects.insert(
        0,
        RecentProject {
            name,
            path: path_str,
            updated_at: now_iso(),
            project_id: Some(project_id),
            preview_capability_id: None,
            author_stopped: false,
        },
    );
    // The shelf is also the MCP resume index. Never drop a book when another is added.
    AppState::persist_recent(inner).is_ok()
}

pub fn handle(
    app: Option<&AppHandle>,
    state: &AppState,
    channel: &str,
    args: &[Value],
) -> Result<Value, String> {
    match channel {
        "project:get-runtime-context" => {
            let inner = state.inner.lock().map_err(|e| e.to_string())?;
            Ok(json!({
                "activeProjectPath": inner.open_project.as_ref().map(|p| p.root_path.to_string_lossy().to_string()),
                "dbReady": inner.open_project.is_some()
            }))
        }
        "project:recent-list" => {
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            let recents = inner.recent_projects.clone();
            let mut out = Vec::new();
            for item in &recents {
                let p = PathBuf::from(&item.path);
                if !p.exists() {
                    continue;
                }
                let cap_id = inner
                    .preview_caps
                    .iter()
                    .find(|(_, existing)| same_project_path(existing, &item.path))
                    .map(|(k, _)| k.clone())
                    .unwrap_or_else(|| {
                        let id = Uuid::new_v4().to_string();
                        inner.insert_preview_cap(id.clone(), p);
                        id
                    });
                let cover = open_project_db_readonly(Path::new(&item.path)).ok().and_then(|db|
                    db.query_row("SELECT jpeg FROM book_images WHERE kind='cover' AND owner_id='' AND length(jpeg)<=2097152",[],
                        |r|r.get::<_,Vec<u8>>(0)).ok()
                ).map(|bytes|base64::Engine::encode(&base64::engine::general_purpose::STANDARD,bytes));
                out.push(json!({
                    "coverJpeg":cover,
                    "name": item.name,
                    "path": item.path,
                    "updatedAt": item.updated_at,
                    "projectId": item.project_id,
                    "previewCapabilityId": cap_id
                }));
            }
            Ok(json!(out))
        }
        "project:recent-remove" => {
            let target = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            let target_path = PathBuf::from(target);
            if inner.writing_locks.iter().any(|lock| same_project_path(&lock.root_path, target)) {
                return Err("PROJECT_LOCKED_BY_AGENT".into());
            }
            inner
                .recent_projects
                .retain(|item| !same_project_path(&target_path, &item.path));
            let _ = AppState::persist_recent(&inner);
            Ok(json!({ "success": true }))
        }
        "project:peek-overview" => {
            let cap_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let path = {
                let inner = state.inner.lock().map_err(|e| e.to_string())?;
                inner.preview_caps.get(cap_id).cloned()
            };
            let Some(root) = path else {
                return Ok(json!({ "state": "unavailable" }));
            };
            match open_project_db_readonly(&root) {
                Ok(conn) => {
                    let project_id = read_project_id_readonly(&root)
                        .unwrap_or_else(|| sha256_hex(&root.to_string_lossy()));
                    Ok(build_overview(&project_id, &root, &conn, false))
                }
                Err(_) => Ok(json!({ "state": "unavailable" })),
            }
        }
        "project:overview-current" => {
            let inner = state.inner.lock().map_err(|e| e.to_string())?;
            let (open, _) = inner.project_request(args)?;
            Ok(build_overview(
                &open.project_id,
                &open.root_path,
                &open.db,
                true,
            ))
        }
        "project:create" => {
            let cfg = args.first().cloned().unwrap_or_else(|| json!({}));
            let request_token = args
                .get(1)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let raw_name = cfg.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let failure = |code: &str| -> Result<Value, String> {
                let inner = state.inner.lock().map_err(|e| e.to_string())?;
                Ok(json!({
                    "success": false, "projectId": "", "requestToken": request_token,
                    "activeProjectPath": inner.open_project.as_ref().map(|p| &p.root_path),
                    "databaseRestored": true, "dbReady": inner.open_project.is_some(),
                    "error": code
                }))
            };
            let project_name = match sanitize_project_name(raw_name) {
                Ok(n) => n,
                Err(code) => return failure(&code),
            };
            let parent_grant_id = cfg
                .get("parentGrantId")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let parent_path = {
                let inner = state.inner.lock().map_err(|e| e.to_string())?;
                inner
                    .grants
                    .get(parent_grant_id)
                    .filter(|g| g.allows_write() && g.is_dir_grant())
                    .map(|g| g.path.clone())
            };
            let Some(parent_dir) = parent_path else {
                return failure("PROJECT_PARENT_GRANT_MISSING");
            };
            let (project_dir, project_id, _db) = match create_book(&parent_dir, &project_name, &cfg) {
                Ok(book) => book,
                Err(code) => return failure(&code),
            };
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            upsert_recent(&mut inner, project_name, &project_dir, project_id.clone());
            let active_path = inner
                .open_project
                .as_ref()
                .map(|p| p.root_path.to_string_lossy().to_string());
            let db_ready = inner.open_project.is_some();
            Ok(json!({
                "success": true,
                "projectId": project_id,
                "projectPath": project_dir.to_string_lossy(),
                "requestToken": request_token,
                "activeProjectPath": active_path,
                "databaseRestored": true,
                "dbReady": db_ready
            }))
        }
        "project:open" => {
            let target = args.first().cloned().unwrap_or(Value::Null);
            let request_token = args
                .get(1)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            let active = inner.open_project.as_ref().map(|p| p.root_path.clone());
            let failure = |code: &str| {
                json!({
                    "success": false, "project": null, "requestToken": request_token,
                    "activeProjectPath": active, "databaseRestored": true,
                    "dbReady": active.is_some(), "errorCode": code, "error": code
                })
            };

            let root_dir = if let Some(path) = target.as_str() {
                PathBuf::from(path)
            } else {
                let grant = target["grantId"]
                    .as_str()
                    .and_then(|id| inner.grants.get(id));
                let Some(grant) = grant
                    .filter(|g| g.is_dir_grant() || g.kind == crate::state::GrantKind::BookFile)
                else {
                    return Ok(failure("PROJECT_OPEN_GRANT_REQUIRED"));
                };
                grant.path.clone()
            };
            let path = root_dir.to_string_lossy();
            if inner
                .writing_locks
                .iter()
                .any(|lock| same_project_path(&lock.root_path, &path))
            {
                return Ok(failure("PROJECT_LOCKED_BY_AGENT"));
            }
            if target.is_string() {
                let recent = inner
                    .recent_projects
                    .iter()
                    .find(|r| same_project_path(&root_dir, &r.path));
                let smoke = std::env::var("LEEKWRITER_SMOKE_OPEN_PROJECT").ok();
                if recent.is_none()
                    && !active.as_ref().is_some_and(|p| same_project_path(p, &path))
                    && !smoke
                        .as_deref()
                        .is_some_and(|p| !p.is_empty() && same_project_path(&root_dir, p))
                {
                    return Ok(failure("PROJECT_OPEN_GRANT_REQUIRED"));
                }
                if let Some(id) = recent.and_then(|r| r.project_id.as_deref()) {
                    if read_project_id_readonly(&root_dir).as_deref() != Some(id) {
                        return Ok(failure("PROJECT_OPEN_RECENT_IDENTITY_CHANGED"));
                    }
                }
            }
            if !root_dir.is_dir() && !crate::state::is_book_file(&root_dir) {
                return Ok(failure("PROJECT_DIRECTORY_MISSING"));
            }
            if !crate::state::project_db_path(&root_dir).is_file()
                && root_dir.join(".vela/vela.db").is_file()
            {
                let grant_id = Uuid::new_v4().to_string();
                let mut result = failure("PROJECT_LEGACY_IMPORT_REQUIRED");
                result["legacyImportSource"] = json!({
                    "grantId": grant_id, "displayName": root_dir.file_name().and_then(|s| s.to_str())
                });
                inner.insert_grant(grant_id, root_dir, crate::state::GrantKind::ReadDir);
                return Ok(result);
            }
            let conn = match open_existing_project_db(&root_dir) {
                Ok(c) => c,
                Err(code) => return Ok(failure(&code)),
            };
            let project_id = match crate::state::ensure_project_id(&root_dir) {
                Ok(id) => id,
                Err(_) => return Ok(failure("PROJECT_OPEN_IO_FAILED")),
            };
            let lease_id = Uuid::new_v4().to_string();
            if inner.writing_locks.iter().any(|l| l.project_id == project_id) {
                return Ok(failure("PROJECT_LOCKED_BY_AGENT"));
            }
            // Only a human reopening the book clears an explicit stop.
            inner.stopped_books.remove(&project_id);
            for r in &mut inner.recent_projects {
                if r.project_id.as_ref() == Some(&project_id) { r.author_stopped = false; }
            }
            let project_data = build_project_data(&project_id, &lease_id, &root_dir, &conn);
            let display_name = project_data
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("LeekWriter")
                .to_string();

            upsert_recent(
                &mut inner,
                display_name.clone(),
                &root_dir,
                project_id.clone(),
            );
            inner.open_project = Some(OpenProject {
                project_id,
                lease_id,
                root_path: root_dir.clone(),
                name: display_name,
                db: conn,
            });

            Ok(json!({
                "success": true,
                "project": project_data,
                "requestToken": request_token,
                "activeProjectPath": root_dir.to_string_lossy(),
                "databaseRestored": true,
                "dbReady": true,
                "finalizationRepair": { "status": "checked", "repairedChapters": 0, "skippedChapters": [] },
                "sealedGenerationCount": 0
            }))
        }
        "project:save" | "project:update-config" => {
            let patch = args.get(1).cloned().unwrap_or_else(|| json!({}));
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            let (current, params) = inner.project_request(args)?;
            if params.first().and_then(Value::as_str) != Some(current.project_id.as_str())
                || !same_project_path(
                    &current.root_path,
                    params.get(2).and_then(Value::as_str).unwrap_or_default(),
                )
            {
                return Err("PROJECT_SESSION_DATABASE_MISMATCH".into());
            }
            let Some(open) = inner.open_project.as_mut() else {
                return Ok(json!({ "success": false, "error": "PROJECT_NOT_OPEN" }));
            };
            let tx = open.db.transaction().map_err(|e| e.to_string())?;
            if let Some(cfg) = patch.get("novelConfig") {
                crate::handlers::db_core::update_project_core_from_json(&tx, cfg)?;
            }
            let name = patch["name"].as_str();
            crate::handlers::db_core::update_project_core_from_json(
                &tx,
                &json!({
                    "projectName": name, "characterStates": patch["characterStates"]
                }),
            )?;
            if patch["aiSources"].is_object() {
                tx.execute(
                    "UPDATE project_core SET ai_sources = ?1 WHERE id = 'main'",
                    [patch["aiSources"].to_string()],
                )
                .map_err(|e| e.to_string())?;
            }
            tx.commit().map_err(|e| e.to_string())?;
            if let Some(name) = name {
                open.name = name.to_string();
            }
            Ok(json!({ "success": true }))
        }
        "project:delete" => {
            let target_path = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let req_project_id = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let req_lease = args.get(2).and_then(|v| v.as_str()).unwrap_or("");
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            let Some(open) = inner.open_project.as_ref() else {
                return Ok(json!({
                    "success": false,
                    "directoryDeleted": false,
                    "databaseRestored": false,
                    "error": "PROJECT_NOT_OPEN"
                }));
            };
            let matches_open = same_project_path(&open.root_path, target_path)
                && !req_project_id.is_empty()
                && open.project_id == req_project_id
                && !req_lease.is_empty()
                && open.lease_id == req_lease;
            if !matches_open {
                return Ok(json!({
                    "success": false,
                    "directoryDeleted": false,
                    "databaseRestored": true,
                    "error": "PROJECT_DELETE_LEASE_MISMATCH"
                }));
            }
            let root = open.root_path.clone();
            if inner
                .writing_locks
                .iter()
                .any(|lock| same_project_path(&lock.root_path, &root.to_string_lossy()))
            {
                return Ok(json!({
                    "success": false,
                    "directoryDeleted": false,
                    "databaseRestored": true,
                    "errorCode": "PROJECT_LOCKED_BY_AGENT",
                    "error": "PROJECT_LOCKED_BY_AGENT"
                }));
            }
            let marker = root.join(".ai-novel");
            let resolved = root.canonicalize().ok();
            let home =
                directories::BaseDirs::new().and_then(|dirs| dirs.home_dir().canonicalize().ok());
            let is_project_dir = resolved.as_ref().is_some_and(|p| p.parent().is_some())
                && resolved != home
                && !root.is_symlink()
                && !marker.is_symlink()
                && marker.is_dir()
                && !marker.join("project.id").is_symlink()
                && !crate::state::project_db_path(&root).is_symlink()
                && crate::state::project_db_path(&root).is_file()
                && read_project_id_readonly(&root).as_deref() == Some(open.project_id.as_str());
            let single = crate::state::is_book_file(&root)
                && !root.is_symlink()
                && read_project_id_readonly(&root).as_deref() == Some(open.project_id.as_str());
            if !is_project_dir && !single {
                return Ok(json!({
                    "success": false,
                    "directoryDeleted": false,
                    "databaseRestored": true,
                    "error": "PROJECT_DIRECTORY_INVALID"
                }));
            }
            // Drop SQLite handle before deleting directory
            inner.open_project = None;
            if (if single {
                fs::remove_file(&root)
            } else {
                fs::remove_dir_all(&root)
            })
            .is_err()
            {
                return Ok(json!({
                    "success": false, "directoryDeleted": false, "databaseRestored": false,
                    "error": "PROJECT_DELETE_FAILED"
                }));
            }
            inner
                .recent_projects
                .retain(|item| !same_project_path(&root, &item.path));
            let _ = AppState::persist_recent(&inner);
            Ok(json!({ "success": true, "directoryDeleted": true, "databaseRestored": true }))
        }
        "project:archive-export" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let grant_id = req
                .get("targetArchiveGrantId")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let (target_zip, snapshot) = {
                let inner = state.inner.lock().map_err(|e| e.to_string())?;
                let zip_path = inner
                    .grants
                    .get(grant_id)
                    .filter(|g| g.allows_write() && !g.is_dir_grant())
                    .map(|g| g.path.clone())
                    .ok_or_else(|| "PORTABLE_GRANT_INVALID".to_string())?;
                let open = inner.verified_project(&req["projectSession"])?;
                (zip_path, Snapshot::capture(open)?)
            };
            if let Some(a) = app {
                let _ = a.emit(
                    "portable-export:progress",
                    json!({ "exportId": req["exportId"], "phase": "package", "round": 1 }),
                );
            }
            match snapshot.export(&target_zip) {
                Ok(receipt) => Ok(json!({ "success": true, "receipt": receipt })),
                Err(error) => Ok(json!({
                    "success": false,
                    "errorCode": match error.as_str() {
                        "PORTABLE_TARGET_INSIDE_SOURCE" | "PORTABLE_ARCHIVE_SOURCE_UNSAFE"
                        | "PORTABLE_ARCHIVE_SOURCE_CHANGED" => error.as_str(),
                        _ => "PORTABLE_EXPORT_FAILED",
                    }
                })),
            }
        }
        "project:archive-restore" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let archive_grant = req
                .get("archiveGrantId")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let target_grant = req
                .get("targetGrantId")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let (archive_path, target_parent) = {
                let inner = state.inner.lock().map_err(|e| e.to_string())?;
                let a = inner
                    .grants
                    .get(archive_grant)
                    .filter(|g| g.allows_read() && !g.is_dir_grant())
                    .map(|g| g.path.clone())
                    .ok_or_else(|| "PORTABLE_GRANT_INVALID".to_string())?;
                let t = inner
                    .grants
                    .get(target_grant)
                    .filter(|g| g.allows_write() && g.is_dir_grant())
                    .map(|g| g.path.clone())
                    .ok_or_else(|| "PORTABLE_GRANT_INVALID".to_string())?;
                (a, t)
            };
            let stem = archive_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("LeekWriter-restored");
            let mut dest = target_parent.join(stem);
            if dest.exists() || target_parent.join(format!("{stem}.leek")).exists() {
                dest = target_parent.join(format!("{stem}-{}", &Uuid::new_v4().to_string()[..6]));
            }
            let file = File::open(&archive_path).map_err(|e| e.to_string())?;
            let receipt = match restore_copy(file, &dest) {
                Ok(receipt) => receipt,
                Err(error) => {
                    return Ok(json!({
                        "success": false,
                        "errorCode": match error.as_str() {
                            "NEWER_SCHEMA_READ_ONLY" => "PORTABLE_SCHEMA_UNSUPPORTED",
                            "PORTABLE_ARCHIVE_TARGET_UNWRITABLE" | "PORTABLE_RESTORE_TARGET_EXISTS" => error.as_str(),
                            _ => "PORTABLE_ARCHIVE_INVALID",
                        }
                    }))
                }
            };
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            let project_id = receipt
                .get("targetProjectId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let name = dest
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(stem)
                .to_string();
            let restored = Path::new(
                receipt["targetProjectRoot"]
                    .as_str()
                    .ok_or("PORTABLE_ARCHIVE_INVALID")?,
            );
            let updated = upsert_recent(&mut inner, name, restored, project_id);
            Ok(json!({
                "success": true,
                "receipt": receipt,
                "recentProjectUpdated": updated
            }))
        }
        "project:smoke-open-request" => Ok(Value::Null),
        "project:smoke-open-confirm" => Ok(json!({ "success": true })),
        "project:import-legacy-copy" => {
            let src_grant = args.first().and_then(Value::as_str).unwrap_or_default();
            let dst_grant = args.get(1).and_then(Value::as_str).unwrap_or_default();
            let (src_dir, dst_parent) = {
                let inner = state.inner.lock().map_err(|e| e.to_string())?;
                let s = inner
                    .grants
                    .get(src_grant)
                    .filter(|g| g.is_dir_grant())
                    .map(|g| g.path.clone());
                let d = inner
                    .grants
                    .get(dst_grant)
                    .filter(|g| g.allows_write() && g.is_dir_grant())
                    .map(|g| g.path.clone());
                (s, d)
            };
            let (Some(src_dir), Some(dst_parent)) = (src_dir, dst_parent) else {
                return Ok(json!({ "state": "cancelled" }));
            };
            let legacy_db = src_dir.join(".vela").join("vela.db");
            let fallback_db = crate::state::project_db_path(&src_dir);
            let source_db = if legacy_db.is_file() {
                legacy_db
            } else if fallback_db.is_file() {
                fallback_db
            } else {
                return Ok(
                    json!({ "state": "blocked", "code": "LEGACY_IMPORT_NOT_LEGACY_PROJECT" }),
                );
            };
            let base_name = sanitize_project_name(
                src_dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("LeekWriter-imported"),
            )?;
            let mut dest = dst_parent.join(format!("{base_name}-migrated.leek"));
            if dest.exists() {
                dest = dst_parent.join(format!(
                    "{base_name}-{}.leek",
                    &Uuid::new_v4().to_string()[..6]
                ));
            }
            let target_db = dest.clone();
            if source_db.is_symlink() || source_db.parent().is_some_and(Path::is_symlink) {
                return Ok(json!({ "state": "blocked", "code": "LEGACY_IMPORT_UNSAFE_PATH" }));
            }
            if dst_parent
                .canonicalize()
                .map_err(|e| e.to_string())?
                .starts_with(src_dir.canonicalize().map_err(|e| e.to_string())?)
            {
                return Ok(json!({ "state": "blocked", "code": "LEGACY_IMPORT_PATH_OVERLAP" }));
            }
            File::create_new(&dest).map_err(|e| e.to_string())?;
            let init_res = (|| -> Result<String, String> {
                let src = open_readonly_backup_source(&source_db)?;
                crate::db::validate_project_db(&src)?;
                src.backup(rusqlite::DatabaseName::Main, &target_db, None)
                    .map_err(|e| e.to_string())?;
                let db = open_existing_project_db(&dest)?;
                crate::db::finish_copy(&db, &src_dir, &[".ai-novel", ".vela", "prompts"])
            })();
            let project_id = match init_res {
                Ok(id) => id,
                Err(err) => {
                    let _ = fs::remove_file(&dest);
                    return Ok(json!({ "state": "blocked", "code": err }));
                }
            };
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            upsert_recent(&mut inner, base_name, &dest, project_id.clone());
            Ok(json!({
                "state": "ready",
                "projectId": project_id,
                "targetRoot": dest.to_string_lossy().to_string(),
                "sourceRoot": src_dir,
                "sourceId": read_project_id_readonly(&src_dir),
            }))
        }
        _ => Err(format!("UNHANDLED_PROJECT_CHANNEL:{channel}")),
    }
}
