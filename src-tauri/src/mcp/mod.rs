pub mod stdio;
mod images;
mod finalize;
pub(crate) mod mode;
mod context;
mod new_book;
mod candidates;

use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use uuid::Uuid;

const WRITING_LOCK_IDLE_TIMEOUT_SECS: i64 = 10 * 60;

use crate::db::open_existing_project_db;
use crate::handlers::db_cast_plot::{
    list_narrative_threads, read_character_roster_snapshot, read_plot_tree_bundle,
    upsert_single_character_from_mcp,
};
use crate::handlers::db_core::{
    create_draft_record, draft_table_name,
    read_project_core_value, save_creative_variant_slot, update_project_core_from_json,
    upsert_blueprint_one,
};
use crate::handlers::knowledge::insert_kb_doc;
use crate::state::{
    constant_time_eq, count_draft_units, now_iso, now_sqlite, sha256_hex, AppState,
    McpServerHandle, WritingActivity, WritingLockState, DEFAULT_MCP_PORT,
};

#[derive(Clone)]
struct McpHttpState {
    app: AppHandle,
    app_state: AppState,
    token: String,
}

pub fn resolve_mcp_port() -> u16 {
    std::env::var("LEEKWRITER_MCP_PORT")
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|p| *p >= 1024)
        .unwrap_or(DEFAULT_MCP_PORT)
}

pub fn token_file_path() -> PathBuf {
    // On Windows a client may set HOME to its own shell directory.
    let home = directories::BaseDirs::new()
        .map(|dirs| dirs.home_dir().to_path_buf())
        .unwrap_or_else(std::env::temp_dir);
    home.join(".leekwriter-mcp-token")
}

fn generate_hex_token_64() -> String {
    let seed = format!("{}:{}:{}", Uuid::new_v4(), Uuid::new_v4(), Utc::now().timestamp_nanos_opt().unwrap_or(0));
    sha256_hex(&seed)
}

fn lock_to_view_json(lock: &WritingLockState) -> Value {
    lock.to_view_json()
}

pub fn format_mcp_config_json(executable_path: &Path, port: u16) -> String {
    let config = json!({
        "mcpServers": {
            "leekwriter": {
                "command": executable_path.to_string_lossy().to_string(),
                "args": ["--mcp-stdio"],
                "env": {
                    "LEEKWRITER_MCP_PORT": port.to_string()
                }
            }
        }
    });
    serde_json::to_string_pretty(&config).unwrap_or_else(|_| "{}".into())
}

pub fn expire_stale_writing_lock_in_memory(inner: &mut crate::state::AppInner, now: DateTime<Utc>) -> bool {
    let is_stale = inner.writing_lock.as_ref().is_some_and(|lock| {
        DateTime::parse_from_rfc3339(&lock.last_activity_at)
            .map(|dt| (now - dt.with_timezone(&Utc)).num_seconds() >= WRITING_LOCK_IDLE_TIMEOUT_SECS)
            .unwrap_or(false)
    });
    if !is_stale {
        return false;
    }
    if let Some(lock) = inner.writing_lock.take() {
        AppState::record_activity(
            inner,
            WritingActivity {
                at: now.timestamp_millis(),
                book: lock.book,
                action: "timeout".to_string(),
                chapter: None,
                delta: None,
                failed: None,
            },
        );
    }
    true
}

fn expire_stale_writing_lock(app: &AppHandle, state: &AppState) {
    let expired = state
        .inner
        .lock()
        .map(|mut inner| expire_stale_writing_lock_in_memory(&mut inner, Utc::now()))
        .unwrap_or(false);
    if expired {
        emit_mcp_change(app, json!({ "resource": "writing", "lock": Value::Null }));
        emit_mcp_change(app, json!({ "resource": "activity" }));
    }
}

fn emit_mcp_change(app: &AppHandle, payload: Value) {
    let _ = app.emit("project:leekwriter-mcp-change", payload);
}

fn current_session_json(state: &AppState) -> Option<(Value, String)> {
    let inner = state.inner.lock().ok()?;
    let proj = inner.open_project.as_ref()?;
    Some((
        json!({
            "projectId": proj.project_id,
            "leaseId": proj.lease_id,
            "projectPath": proj.root_path.to_string_lossy().to_string(),
        }),
        proj.name.clone(),
    ))
}

pub async fn start_server(app: &AppHandle, state: &AppState) -> Result<(), &'static str> {
    {
        let mut inner = state.inner.lock().map_err(|_| "start-failed")?;
        if !inner.mcp_enabled || inner.mcp_server.is_some() || inner.mcp_starting {
            return Ok(());
        }
        inner.mcp_starting = true;
    }

    let port = resolve_mcp_port();
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let bound = TcpListener::bind(addr).await;
    // Recheck the user's switch after the asynchronous bind. Only publish the
    // credential and the handle together, while the service is still enabled.
    let mut inner = state.inner.lock().map_err(|_| "start-failed")?;
    inner.mcp_starting = false;
    if !inner.mcp_enabled {
        return Ok(());
    }
    let listener = bound.map_err(|error| {
        let code = if error.kind() == std::io::ErrorKind::AddrInUse {
            "port-in-use"
        } else {
            "start-failed"
        };
        inner.mcp_error = Some(code.into());
        code
    })?;
    let token = generate_hex_token_64();
    let token_path = token_file_path();
    if write_bridge_token(&token_path, &token).is_err() {
        inner.mcp_error = Some("start-failed".into());
        return Err("start-failed");
    }

    let (tx, rx) = oneshot::channel::<()>();
    let http_state = McpHttpState {
        app: app.clone(),
        app_state: state.clone(),
        token: token.clone(),
    };

    let router = Router::new()
        .route("/mcp", post(handle_mcp_http))
        .layer(axum::extract::DefaultBodyLimit::max(6 * 1024 * 1024))
        .with_state(http_state);

    let (tick_tx, mut tick_rx) = oneshot::channel::<()>();
    let tick_app = app.clone();
    let tick_state = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(30));
        loop {
            tokio::select! {
                _ = &mut tick_rx => break,
                _ = interval.tick() => {
                    expire_stale_writing_lock(&tick_app, &tick_state);
                }
            }
        }
    });

    tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
        let _ = tick_tx.send(());
    });

    inner.mcp_server = Some(McpServerHandle {
        shutdown_tx: tx,
        port,
        token,
    });
    if inner.mcp_error.as_deref() != Some("save-failed") {
        inner.mcp_error = None;
    }
    Ok(())
}

fn write_bridge_token(path: &Path, token: &str) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension(format!("tmp-{}", Uuid::new_v4()));
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp)?;
    let written = file.write_all(token.as_bytes());
    drop(file);
    let result = written.and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn remove_bridge_token(path: &Path, token: &str) {
    if fs::read_to_string(path).as_deref().ok() == Some(token) {
        let _ = fs::remove_file(path);
    }
}

#[test]
fn only_the_current_server_removes_its_credential() {
    let path = std::env::temp_dir().join(Uuid::new_v4().to_string());
    write_bridge_token(&path, "first").unwrap();
    write_bridge_token(&path, "second").unwrap();
    remove_bridge_token(&path, "first");
    assert_eq!(fs::read_to_string(&path).unwrap(), "second");
    remove_bridge_token(&path, "second");
    assert!(!path.exists());
}

pub fn stop_server(app: &AppHandle, state: &AppState) {
    let had_lock = if let Ok(mut inner) = state.inner.lock() {
        if let Some(handle) = inner.mcp_server.take() {
            remove_bridge_token(&token_file_path(), &handle.token);
            let _ = handle.shutdown_tx.send(());
        }
        inner.writing_lock.take().is_some()
    } else {
        false
    };
    if had_lock {
        emit_mcp_change(app, json!({ "resource": "writing", "lock": Value::Null }));
    }
}

pub fn mcp_state_json(state: &AppState) -> Value {
    let inner = match state.inner.lock() {
        Ok(i) => i,
        Err(_) => return json!({ "enabled": false, "running": false }),
    };
    let mut out = json!({
        "enabled": inner.mcp_enabled,
        "running": inner.mcp_server.is_some(),
    });
    if let Some(err) = &inner.mcp_error {
        out["error"] = json!(err);
    }
    out
}

pub async fn handle_ipc(
    app: &AppHandle,
    state: &AppState,
    channel: &str,
    args: &[Value],
) -> Result<Value, String> {
    match channel {
        "leekwriter-mcp:get-state" => Ok(mcp_state_json(state)),
        "leekwriter-mcp:set-enabled" => {
            let enabled = args.first().and_then(|v| v.as_bool()).unwrap_or(false);
            {
                let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
                inner.mcp_enabled = enabled;
                if let Some(obj) = inner.config.as_object_mut() {
                    obj.insert("leekwriterMcpEnabled".into(), json!(enabled));
                }
                inner.mcp_error = AppState::persist_config(&inner).err().map(|_| "save-failed".into());
            }
            if enabled {
                let _ = start_server(app, state).await;
            } else {
                stop_server(app, state);
            }
            Ok(mcp_state_json(state))
        }
        "leekwriter-mcp:config" => {
            let exe_path = std::env::current_exe().map_err(|_| "MCP_EXECUTABLE_UNAVAILABLE")?;
            if !exe_path.is_absolute() || !exe_path.is_file() || exe_path.to_str().is_none() {
                return Err("MCP_EXECUTABLE_UNAVAILABLE".into());
            }
            let port = resolve_mcp_port();
            Ok(json!(format_mcp_config_json(&exe_path, port)))
        }
        "leekwriter-mcp:activity" => {
            let inner = state.inner.lock().map_err(|e| e.to_string())?;
            let list: Vec<WritingActivity> = inner.writing_activity.iter().cloned().collect();
            serde_json::to_value(list).map_err(|e| e.to_string())
        }
        "leekwriter-mcp:lock" => {
            expire_stale_writing_lock(app, state);
            let inner = state.inner.lock().map_err(|e| e.to_string())?;
            if let Some(lock) = &inner.writing_lock {
                Ok(lock_to_view_json(lock))
            } else {
                Ok(Value::Null)
            }
        }
        "leekwriter-mcp:ack" => {
            let id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let accepted = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
            let updated_lock = {
                let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
                let mut changed = false;
                if let Some(lock) = inner.writing_lock.as_mut() {
                    if lock.id == id && !lock.acknowledged && lock.ack_tx.is_some() {
                        changed = true;
                        if let Some(tx) = lock.ack_tx.take() {
                            let _ = tx.send(accepted);
                        }
                        if accepted {
                            lock.acknowledged = true;
                            lock.last_activity_at = now_iso();
                        } else {
                            inner.writing_lock = None;
                        }
                    }
                }
                if changed {
                    Some(inner.writing_lock.as_ref().map(lock_to_view_json).unwrap_or(Value::Null))
                } else {
                    None
                }
            };
            if let Some(lock_val) = updated_lock {
                emit_mcp_change(app, json!({ "resource": "writing", "lock": lock_val }));
            }
            Ok(Value::Null)
        }
        "leekwriter-mcp:pause" => {
            let id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let matched = {
                let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
                let is_match = inner
                    .writing_lock
                    .as_ref()
                    .map(|l| l.id == id || id.is_empty())
                    .unwrap_or(false);
                if is_match {
                    if let Some(lock) = inner.writing_lock.take() {
                        AppState::record_activity(
                            &mut inner,
                            WritingActivity {
                                at: Utc::now().timestamp_millis(),
                                book: lock.book,
                                action: "paused".to_string(),
                                chapter: None,
                                delta: None,
                                failed: None,
                            },
                        );
                    }
                }
                is_match
            };
            if matched {
                emit_mcp_change(app, json!({ "resource": "writing", "lock": Value::Null }));
                emit_mcp_change(app, json!({ "resource": "activity" }));
            }
            Ok(json!(matched))
        }
        _ => Err(format!("UNHANDLED_MCP_CHANNEL:{channel}")),
    }
}

async fn handle_mcp_http(
    State(ctx): State<McpHttpState>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> impl IntoResponse {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let expected = format!("Bearer {}", ctx.token);
    if !constant_time_eq(auth.as_bytes(), expected.as_bytes()) {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" }))).into_response();
    }

    let writer = headers
        .get("x-leekwriter-writer")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| format!("anon-{}", Uuid::new_v4()));

    let id = payload.get("id").cloned();
    let method = payload.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = payload.get("params").cloned().unwrap_or_else(|| json!({}));

    if id.is_none() {
        return StatusCode::ACCEPTED.into_response();
    }
    let req_id = id.unwrap_or(Value::Null);

    let reply = match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "LeekWriter", "version": env!("CARGO_PKG_VERSION") }
            }
        }),
        "ping" => json!({ "jsonrpc": "2.0", "id": req_id, "result": {} }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": { "tools": tool_definitions() }
        }),
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match execute_mcp_tool(&ctx.app, &ctx.app_state, &writer, name, &args).await {
                Ok(result) => json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {
                        "content": [{ "type": "text", "text": serde_json::to_string_pretty(&result).unwrap_or_else(|_| "{}".into()) }],
                        "isError": false
                    }
                }),
                Err(err) => json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {
                        "content": [{ "type": "text", "text": err }],
                        "isError": true
                    }
                }),
            }
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "error": { "code": -32601, "message": format!("Method not found: {method}") }
        }),
    };

    (StatusCode::OK, Json(reply)).into_response()
}

pub fn tool_definitions() -> Value {
    let outline_schema=json!({ "type": "object", "properties": {
                "genre":{"type":"string"}, "subGenre":{"type":"string"}, "targetAudience":{"type":"string"},
                "lengthPreset":{"type":"string","enum":["long","medium","short","script","custom"]},
                "totalChapters":{"type":"integer","minimum":1}, "wordsPerChapter":{"type":"integer","minimum":1},
                "narrativePOV":{"type":"string","enum":["first_person","third_limited","third_omniscient","multi_pov"]},
                "writingLanguage":{"type":"string","enum":["zh-CN","zh-TW","en-US"]},
                "plotStructure":{"type":"string"},"writingStyle":{"type":"string"},"referenceWorks":{"type":"string"},
                "narrativeThreadDormantChapterThreshold":{"type":"integer","minimum":1},
                "premise": { "type": "string" },
                "worldbuilding": { "type": "string" },
                "synopsis": { "type": "string" },
                "coreOutline": { "type": "string" },
                "worldSetting": { "type": "string" },
                "protagonistProfile": { "type": "string" },
                "goldenFinger": { "type": "string" },
                "globalGuidance": { "type": "string" }
            } });
    json!([
        finalize::definition(),
        mode::definition(),
        new_book::definition(),
        {
            "name": "leekwriter_read_project",
            "description": "Read the book, session, setup and first 200 blueprint summaries. nextChapterNumber follows the highest chapter with prose, including working drafts. An introduction is unnumbered; request its text with includeIntroduction.",
            "inputSchema": { "type": "object", "properties": {"includeIntroduction":{"type":"boolean","default":false}} }
        },
        {
            "name": "leekwriter_begin_writing",
            "description": "Start collaboration without finalization, or reuse an existing handoff. Prefer leekwriter_set_mode to select the mode requested in chat.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "leekwriter_writing_heartbeat",
            "description": "Refresh the active writing lock heartbeat.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "leekwriter_pause_writing",
            "description": "Pause and release the writing lock.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "leekwriter_finish_writing",
            "description": "Finish writing and release the writing lock.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "leekwriter_read_chapter",
            "description": "Read blueprint, draft and writingContext by chapterNumber. Prefers finalized prose over working drafts. Check draft.status and draft.draftRevision.",
            "inputSchema": {
                "type": "object",
                "properties": { "chapterNumber": { "type": "integer", "minimum": 1 } },
                "required": ["chapterNumber"]
            }
        },
        {
            "name": "leekwriter_save_draft",
            "description": "Create or update a chapter's working draft. In wish mode the text is also saved to a numbered slot, returned as slot. To change existing working prose, pass expectedRevision from workingDraft.draftRevision or draft.draftRevision in leekwriter_read_chapter.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "chapterNumber": { "type": "integer", "minimum": 1 },
                    "content": { "type": "string" },
                    "title": { "type": "string" },
                    "expectedRevision": { "type": "string" }
                },
                "required": ["chapterNumber", "content"]
            }
        },
        {
            "name": "leekwriter_add_chapter",
            "description": "Append a new chapter with optional title, blueprint notes, and initial content.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "purpose": { "type": "string" },
                    "keyEvents": { "type": "string" },
                    "content": { "type": "string" }
                }
            }
        },
        {
            "name": "leekwriter_read_creative_variants",
            "description": "Read six slots for outline/book, blueprint/book, blueprint/chapter:N or draft/chapter:N. Check prose finals with leekwriter_read_chapter.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["outline", "blueprint", "draft"] },
                    "scopeKey": { "type": "string" }
                },
                "required": ["kind", "scopeKey"]
            }
        },
        {
            "name": "leekwriter_save_creative_variant",
            "description": "Save a draft in slot 1-6 for outline, blueprint, or prose. Use empty slots. For edits pass expectedRevision from the matching slot in leekwriter_read_creative_variants. Returns variant.slot.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["outline", "blueprint", "draft"] },
                    "scopeKey": { "type": "string" },
                    "slot": { "type": "integer", "minimum": 1, "maximum": 6 },
                    "expectedRevision": {"type":"string"},
                    "title": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["kind", "scopeKey", "slot", "content"]
            }
        },
        {
            "name": "leekwriter_set_image",
            "description": "With writing lock, replace a cover (800x1200) or avatar (320x320) from base64 JPEG, PNG or WebP up to 4 MiB. Center crop and normalize to JPEG. For avatar use characterId from read_characters.",
            "inputSchema": {"type":"object","required":["kind","base64"],"properties":{
                "kind":{"type":"string","enum":["cover","avatar"]},
                "characterId":{"type":"string"},"base64":{"type":"string","maxLength":5592408}
            }}
        },
        {
            "name": "leekwriter_save_outline",
            "description": "Update project core outline fields (premise, worldbuilding, synopsis, coreOutline, worldSetting, protagonistProfile, goldenFinger, globalGuidance).",
            "inputSchema": outline_schema
        },
        {
            "name": "leekwriter_save_blueprint",
            "description": "Create or update a chapter blueprint (title, purpose, keyEvents, suspenseHook, userGuidance, notes). Wish mode saves a numbered blueprint draft and returns slot.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "chapterNumber": { "type": "integer", "minimum": 1 },
                    "title": { "type": "string" },
                    "purpose": { "type": "string" },
                    "keyEvents": { "type": "string" },
                    "suspenseHook": { "type": "string" },
                    "userGuidance": { "type": "string" },
                    "notes": { "type": "string" }
                },
                "required": ["chapterNumber"]
            }
        },
        {
            "name": "leekwriter_read_characters",
            "description": "Read the complete character roster including personality, relationships, and currentState.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "leekwriter_save_character",
            "description": "Update by canonical name. Set currentState.updatedAtChapter with changes. If supplied, relationships replaces all outgoing ties. Include the complete list of {target, relation} objects using existing names.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "role": { "type": "string" },
                    "gender": { "type": "string" },
                    "age": { "type": "string" },
                    "appearance": { "type": "string" },
                    "personality": { "type": "string" },
                    "background": { "type": "string" },
                    "abilities": { "type": "string" },
                    "motivation": { "type": "string" },
                    "arc": { "type": "string" },
                    "notes": { "type": "string" },
                    "currentState": { "type": "object" },
                    "relationships": { "type": "array" }
                },
                "required": ["name"]
            }
        },
        {
            "name": "leekwriter_read_chapter_codex",
            "description": "Match names and aliases in the current finalized chapter or supplied text. Pass chapterNumber to omit later character state. Use leekwriter_read_writing_context for world rules and local references.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "chapterNumber": { "type": "integer", "minimum": 1 },
                    "text": { "type": "string" }
                }
            }
        },
        {
            "name": "leekwriter_read_plot",
            "description": "Read narrative threads (foreshadowing) and the plot tree snapshot.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "leekwriter_save_plot_tree",
            "description": "Read and merge before replacing the complete snapshot. Provide nonempty tracks with title, startChapter, endChapter, optional id, role (main/subplot), summary and events. Each event needs chapterNumber and summary. Use planned by default. Only mark occurred with finalized evidence.",
            "inputSchema": {
                "type": "object",
                "properties": { "snapshot": { "type": "object" } },
                "required": ["snapshot"]
            }
        },
        {
            "name": "leekwriter_save_thread",
            "description": "Create a thread plan or update it by id. Omitted optional fields are preserved.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "title": { "type": "string" },
                    "type": { "type": "string", "maxLength": 64 },
                    "targetStartChapter": { "type": "integer", "minimum": 1 },
                    "targetEndChapter": { "type": "integer", "minimum": 1 },
                    "authorIntent": { "type": "string" }
                },
                "required": ["title"]
            }
        },
        {
            "name": "leekwriter_confirm_thread_event",
            "description": "Confirm a foreshadowing/narrative thread progression event (planted, progressing, resolved, abandoned) with a verbatim excerpt (up to 240 characters) from the current finalized draft.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "planId": { "type": "integer" },
                    "draftId": { "type": "integer" },
                    "type": { "type": "string", "enum": ["planted", "progressing", "resolved", "abandoned"] },
                    "evidence": { "type": "string" },
                    "reason": { "type": "string" }
                },
                "required": ["planId", "draftId", "type", "evidence"]
            }
        },
        {
            "name": "leekwriter_open_view",
            "description": "Navigate the LeekWriter UI to a specific view (setup, architecture, blueprint, manuscript, chapter, characters, plot, threads, knowledge, etc.).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "view": {
                        "type": "string",
                        "enum": [
                            "setup", "architecture", "characters", "blueprint", "manuscript", "chapter",
                            "plot", "threads", "knowledge", "history", "trash",
                            "import", "export", "library", "open-book", "new-book",
                            "skills", "backup", "nutstore", "appearance", "mcp", "about", "run", "diagnostics"
                        ]
                    },
                    "chapterNumber": { "type": "integer", "minimum": 1 }
                },
                "required": ["view"]
            }
        },
        {
            "name": "leekwriter_add_reference",
            "description":"Add a text document to this book's local searchable library with the writing lock.",
            "inputSchema":{"type":"object","required":["title","content"],"properties":{
                "title":{"type":"string"},"content":{"type":"string","maxLength":250000}
            }}
        },
        {
            "name": "leekwriter_read_writing_context",
            "description": "Read before drafting or revising. Get setup, approved outline and plans, separate finalizedHistory and provisional workingHistory, cast and relationships, open/due threads with this chapter's assignments, plot tracks and local reference hits. Defaults to the next chapter.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "chapterNumber":{"type":"integer","minimum":1},
                    "query": { "type": "string" },
                    "topK": { "type": "integer", "minimum": 1, "maximum": 20 }
                }
            }
        }
    ])
}

fn is_write_tool(name: &str) -> bool {
    matches!(
        name,
        "leekwriter_finalize"
            | "leekwriter_save_draft"
            | "leekwriter_add_chapter"
            | "leekwriter_save_creative_variant"
            | "leekwriter_add_reference"
            | "leekwriter_set_image"
            | "leekwriter_save_outline"
            | "leekwriter_save_blueprint"
            | "leekwriter_save_character"
            | "leekwriter_save_plot_tree"
            | "leekwriter_save_thread"
            | "leekwriter_confirm_thread_event"
    )
}

fn compute_draft_revision(draft_id: i64, version: i64, body: &str) -> String {
    sha256_hex(&format!("{draft_id}:{version}:{}", sha256_hex(body)))
}

async fn begin_writing_with_handshake(
    app: &AppHandle,
    state: &AppState,
    writer: &str,
    request: Option<mode::Request>,
) -> Result<Value, String> {
    let (lock_id, book_name, session_json, lock_view, ack_rx) = {
        let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
        expire_stale_writing_lock_in_memory(&mut inner, Utc::now());

        if let Some(req) = &request {
            if let Some(result) = req.switch(&mut inner, writer)? {
                let view = inner.writing_lock.as_ref().map(lock_to_view_json);
                drop(inner);
                emit_mcp_change(app, json!({"resource":"writing","lock":view}));
                emit_mcp_change(app, json!({"resource":"activity"}));
                return Ok(result);
            }
        }

        if let Some(existing) = inner.writing_lock.as_ref() {
            if existing.writer != writer {
                return Err(format!(
                    "WRITING_LOCK_HELD: book '{}' is currently locked by another Agent session.",
                    existing.book
                ));
            }
            if existing.acknowledged {
                return Ok(json!({
                    "ok": true,
                    "lockId": existing.id,
                    "mode": mode::label(existing.finalization_access),
                    "finalizationAccess": existing.finalization_access,
                    "book": existing.book,
                    "projectSession": {
                        "projectId": existing.project_id,
                        "leaseId": existing.lease_id,
                        "projectPath": existing.path,
                    }
                }));
            }
            return Err("WRITING_LOCK_HANDSHAKE_IN_PROGRESS".into());
        }

        let proj = inner
            .open_project
            .as_ref()
            .ok_or_else(|| "No project is currently open in LeekWriter.".to_string())?;
        let root_path = proj.root_path.clone();
        let path_str = root_path.to_string_lossy().to_string();
        let project_id = proj.project_id.clone();
        let lease_id = proj.lease_id.clone();
        let book_name = proj.name.clone();
        let dedicated_db = open_existing_project_db(&root_path)?;

        let lock_id = Uuid::new_v4().to_string();
        let now = now_iso();
        let (ack_tx, ack_rx) = oneshot::channel::<bool>();
        let lock = WritingLockState {
            id: lock_id.clone(),
            writer: writer.to_string(),
            project_id: project_id.clone(),
            lease_id: lease_id.clone(),
            root_path,
            path: path_str.clone(),
            book: book_name.clone(),
            started_at: now.clone(),
            last_activity_at: now,
            finalization_access: request.as_ref().map(mode::Request::access).unwrap_or_default(),
            acknowledged: false,
            ack_tx: Some(ack_tx),
            db: dedicated_db,
        };
        let lock_view = lock.to_view_json();
        let session_json = json!({
            "projectId": project_id,
            "leaseId": lease_id,
            "projectPath": path_str,
        });
        inner.writing_lock = Some(lock);
        (lock_id, book_name, session_json, lock_view, ack_rx)
    };

    // Signal renderer (`agent-writing.ts`) with `preparing: true` so it checks unsaved edits,
    // closes the book to the library, and responds via `leekwriter-mcp:ack`.
    emit_mcp_change(app, json!({ "resource": "writing", "lock": lock_view }));

    let accepted = tokio::time::timeout(Duration::from_secs(12), ack_rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or(false);

    if !accepted {
        if let Ok(mut inner) = state.inner.lock() {
            if inner.writing_lock.as_ref().is_some_and(|l| l.id == lock_id) {
                inner.writing_lock = None;
            }
        }
        emit_mcp_change(app, json!({ "resource": "writing", "lock": Value::Null }));
        return Err(
            "HANDOFF_REJECTED: Please save unsaved edits, close open dialogs, and finish active tasks in LeekWriter before starting Agent writing."
                .into(),
        );
    }

    if let Ok(mut inner) = state.inner.lock() {
        AppState::record_activity(
            &mut inner,
            WritingActivity {
                at: Utc::now().timestamp_millis(),
                book: book_name.clone(),
                action: request.as_ref().map(|r| mode::label(r.access())).unwrap_or("started").into(),
                chapter: None,
                delta: None,
                failed: None,
            },
        );
    }
    emit_mcp_change(app, json!({ "resource": "activity" }));

    let access = state.inner.lock().map_err(|e|e.to_string())?.writing_lock.as_ref()
        .filter(|l| l.id == lock_id && l.acknowledged).ok_or("WRITING_LOCK_RELEASED")?.finalization_access;
    Ok(json!({
        "ok": true,
        "lockId": lock_id,
        "mode": mode::label(access),
        "finalizationAccess": access,
        "book": book_name,
        "projectSession": session_json,
    }))
}

pub async fn execute_mcp_tool(
    app: &AppHandle,
    state: &AppState,
    writer: &str,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    if name == "leekwriter_begin_writing" {
        return begin_writing_with_handshake(app, state, writer, None).await;
    }
    if name == "leekwriter_set_mode" {
        let request = mode::Request::parse(args)?;
        return begin_writing_with_handshake(app, state, writer, Some(request)).await;
    }

    let (result, expired_before) = execute_mcp_tool_sync(state, writer, name, args)?;
    if expired_before {
        emit_mcp_change(app, json!({ "resource": "writing", "lock": Value::Null }));
    }
    match result {
        Ok((val, change_evt)) => {
            if let Some(evt) = change_evt {
                emit_mcp_change(app, evt);
            }
            emit_mcp_change(app, json!({ "resource": "activity" }));
            let _ = current_session_json(state);
            Ok(val)
        }
        Err(e) => {
            emit_mcp_change(app, json!({ "resource": "activity" }));
            Err(e)
        }
    }
}

pub type McpToolSyncOutcome = (Result<(Value, Option<Value>), String>, bool);

pub fn execute_mcp_tool_sync(
    state: &AppState,
    writer: &str,
    name: &str,
    args: &Value,
) -> Result<McpToolSyncOutcome, String> {
    let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
    let expired_before = expire_stale_writing_lock_in_memory(&mut inner, Utc::now());

    if name == "leekwriter_create_book" {
        let result = new_book::documents().and_then(|dir| new_book::create(&mut inner, writer, args, &dir));
        return Ok((result, expired_before));
    }

    // Handle lock lifecycle commands first (they don't require open_project).
    if name == "leekwriter_writing_heartbeat" {
        let ok = if let Some(lock) = inner.writing_lock.as_mut() {
            if lock.writer == writer && lock.acknowledged {
                lock.last_activity_at = now_iso();
                true
            } else {
                false
            }
        } else {
            false
        };
        if !ok {
            return Ok((Err("WRITING_LOCK_REQUIRED: No active writing lock held by this session.".into()), expired_before));
        }
        return Ok((Ok((json!({ "ok": true }), None)), expired_before));
    }

    if name == "leekwriter_pause_writing" || name == "leekwriter_finish_writing" {
        let action_label = if name == "leekwriter_pause_writing" { "paused" } else { "finished" };
        if let Some(lock) = inner.writing_lock.as_ref() {
            if lock.writer != writer {
                return Ok((Err("WRITING_LOCK_HELD_BY_ANOTHER_AGENT".into()), expired_before));
            }
        }
        if let Some(lock) = inner.writing_lock.take() {
            AppState::record_activity(
                &mut inner,
                WritingActivity {
                    at: Utc::now().timestamp_millis(),
                    book: lock.book,
                    action: action_label.to_string(),
                    chapter: None,
                    delta: None,
                    failed: None,
                },
            );
        }
        return Ok((
            Ok((json!({ "ok": true }), Some(json!({ "resource": "writing", "lock": Value::Null })))),
            expired_before,
        ));
    }

    // Enforce writing lock on all mutating tools; route operations to the lock's dedicated DB
    // whenever this writer holds the lock (so the human can safely close the book or open another).
    let uses_locked_db = match inner.writing_lock.as_ref() {
        Some(lock) if lock.writer == writer && lock.acknowledged => true,
        _ => {
            if is_write_tool(name) {
                return Ok((
                    Err("WRITING_LOCK_REQUIRED: Verify the book with leekwriter_read_project and use leekwriter_set_mode before modifying it.".into()),
                    expired_before,
                ));
            }
            false
        }
    };

    let (book_name, project_id, lease_id, project_path, db_ref): (String, String, String, String, &rusqlite::Connection) =
        if uses_locked_db {
            let lock = inner.writing_lock.as_ref().unwrap();
            (
                lock.book.clone(),
                lock.project_id.clone(),
                lock.lease_id.clone(),
                lock.path.clone(),
                &lock.db,
            )
        } else {
            let Some(proj) = inner.open_project.as_ref() else {
                return Ok((Err("No project is currently open in LeekWriter.".to_string()), expired_before));
            };
            (
                proj.name.clone(),
                proj.project_id.clone(),
                proj.lease_id.clone(),
                proj.root_path.to_string_lossy().to_string(),
                &proj.db,
            )
        };

    let session_json = json!({
        "projectId": project_id,
        "leaseId": lease_id,
        "projectPath": project_path,
    });

    let wish = uses_locked_db && inner.writing_lock.as_ref().is_some_and(|lock|
        mode::label(lock.finalization_access) == "wish");
    let mut word_delta: Option<i64> = None;

    let result: Result<(Value, Option<Value>), String> = (|| -> Result<(Value, Option<Value>), String> {
        match name {
        "leekwriter_read_project" => {
            let core = read_project_core_value(db_ref).unwrap_or_else(|| json!({}));
            let tbl = draft_table_name(db_ref);
            let chapter_count: i64 = db_ref
                .query_row(
                    &format!("SELECT COUNT(DISTINCT chapter_number) FROM {tbl} WHERE status IS NOT 'deleted'"),
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let mut blueprints = Vec::new();
            if let Ok(mut stmt) = db_ref.prepare(
                "SELECT chapter_number, title, purpose FROM blueprints ORDER BY chapter_number ASC LIMIT 200",
            ) {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok(json!({
                        "chapterNumber": r.get::<_, i64>(0)?,
                        "title": r.get::<_, String>(1).unwrap_or_default(),
                        "purpose": r.get::<_, String>(2).unwrap_or_default(),
                    }))
                }) {
                    blueprints.extend(rows.flatten());
                }
            }
            let intro: Option<String> = db_ref.query_row(
                "SELECT json_extract(data,'$.content') FROM book_extras WHERE key='introduction' AND json_valid(data)",
                [], |r| r.get(0)).optional().map_err(|e|e.to_string())?.flatten()
                .filter(|s: &String| !s.trim().is_empty());
            let mut result = json!({
                    "name": book_name,
                    "projectSession": session_json,
                    "mode": if uses_locked_db { inner.writing_lock.as_ref().map(|l|mode::label(l.finalization_access)).unwrap_or("discussion") } else { "discussion" },
                    "chapterCount": chapter_count,
                    "core": core,
                    "blueprints": blueprints,
                    "nextChapterNumber": context::next_chapter(db_ref).map_err(|e| e.to_string())?,
                    "hasIntroduction": intro.is_some(),
                });
            if args["includeIntroduction"] == true {
                result["introduction"] = json!(intro);
            }
            Ok((result,None))
        }

        "leekwriter_read_chapter" => {
            let ch = args["chapterNumber"].as_i64().filter(|n| (1..=9_007_199_254_740_991).contains(n)).ok_or("INVALID_CHAPTER_NUMBER")?;
            let bp = db_ref
                .query_row(
                    "SELECT title, purpose, key_events, suspense_hook, user_guidance, notes FROM blueprints WHERE chapter_number = ?1",
                    [ch],
                    |r| {
                        Ok(json!({
                            "chapterNumber": ch,
                            "title": r.get::<_, String>(0).unwrap_or_default(),
                            "purpose": r.get::<_, String>(1).unwrap_or_default(),
                            "keyEvents": r.get::<_, String>(2).unwrap_or_default(),
                            "suspenseHook": r.get::<_, String>(3).unwrap_or_default(),
                            "userGuidance": r.get::<_, String>(4).unwrap_or_default(),
                            "notes": r.get::<_, String>(5).unwrap_or_default(),
                        }))
                    },
                )
                .optional()
                .ok()
                .flatten();
            let finalized = finalize::draft(db_ref,ch,true)?;
            let working = finalize::draft(db_ref,ch,false)?;
            let draft = finalized.as_ref().or(working.as_ref());
            Ok((
                json!({ "chapterNumber": ch, "blueprint": bp, "draft": draft,
                    "workingDraft": if finalized.is_some() { working.as_ref() } else { None },
                    "writingContext": context::read(db_ref,&json!({"chapterNumber":ch})).map_err(|e|e.to_string())? }),
                None,
            ))
        }

        "leekwriter_finalize" => {
            let lock = inner.writing_lock.as_ref().ok_or("WRITING_LOCK_REQUIRED")?;
            finalize::run(lock,args).map(|v| {
                let resource=match v["kind"].as_str() {
                    Some("outline") => "outline", Some("blueprint") => "blueprints", _ => "drafts"
                };
                let mut event=json!({"resource":resource,"projectSession":session_json});
                if let Some(id)=v.get("draftId") { event["draftId"]=id.clone(); }
                (v,Some(event))
            })
        }

        "leekwriter_save_draft" => {
            let ch = args["chapterNumber"].as_i64().filter(|n| (1..=9_007_199_254_740_991).contains(n)).ok_or("INVALID_CHAPTER_NUMBER")?;
            let content = args["content"].as_str().ok_or("DRAFT_CONTENT_REQUIRED")?;
            let expected_rev = args
                .get("expectedRevision")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty());
            let title_opt = args.get("title").and_then(Value::as_str).filter(|s| !s.trim().is_empty());
            let wc = count_draft_units(content);
            let tbl = draft_table_name(db_ref);
            let existing: Option<(i64, i64, i64, i64, String)> = db_ref
                .query_row(
                    &format!(
                        "SELECT d.id, d.version, d.content_id, d.word_count, c.body
                         FROM {tbl} d JOIN contents c ON c.id = d.content_id
                         WHERE d.chapter_number = ?1 AND d.status IN ('draft','reviewed','revised')
                         ORDER BY d.version DESC LIMIT 1"
                    ),
                    [ch],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;

            if expected_rev.is_none() && existing.as_ref().is_some_and(|(_,_,_,_,old)| !old.is_empty() && old != content) {
                return Err("DRAFT_REVISION_REQUIRED: Read the current working draft before replacing its text.".into());
            }
            // Validate expectedRevision BEFORE mutating blueprints or drafts (including finalized chapters).
            if let Some(exp) = expected_rev {
                if let Some((did, ver, _, _, ref old_body)) = existing {
                    let current_rev = compute_draft_revision(did, ver, old_body);
                    if exp != current_rev {
                        return Err("DRAFT_REVISION_CONFLICT: Reread the chapter with leekwriter_read_chapter before saving.".into());
                    }
                } else {
                    let finalized_baseline: Option<(i64, i64, String)> = db_ref
                        .query_row(
                            &format!(
                                "SELECT d.id, d.version, c.body
                                 FROM {tbl} d JOIN contents c ON c.id = d.content_id
                                 WHERE d.chapter_number = ?1 AND d.status = 'finalized'
                                 ORDER BY d.version DESC, d.id DESC LIMIT 1"
                            ),
                            [ch],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                        )
                        .optional()
                        .map_err(|e| e.to_string())?;
                    let baseline_matches = finalized_baseline
                        .as_ref()
                        .is_some_and(|(did, ver, body)| exp == compute_draft_revision(*did, *ver, body));
                    if !baseline_matches {
                        return Err("DRAFT_REVISION_CONFLICT: Reread the chapter with leekwriter_read_chapter before saving.".into());
                    }
                }
            }

            let tx = db_ref.unchecked_transaction().map_err(|e| e.to_string())?;
            if let Some(title) = title_opt {
                tx.execute(
                    "INSERT INTO blueprints (chapter_number, title, updated_at) VALUES (?1, ?2, datetime('now'))
                     ON CONFLICT(chapter_number) DO UPDATE SET title = excluded.title, updated_at = datetime('now')",
                    params![ch, title],
                )
                .map_err(|e| e.to_string())?;
            } else {
                // Direct-to-prose writing still needs a chapter in the sidebar.
                candidates::ensure_chapter(&tx, ch)?;
            }
            let (draft_id, ver) = if let Some((did, ver, cid, old_wc, old_body)) = existing {
                if wish && old_body != content {
                    candidates::store(&tx, "draft", &format!("chapter:{ch}"), &old_body)?;
                }
                word_delta = Some(wc - old_wc);
                tx.execute("UPDATE contents SET body = ?1 WHERE id = ?2", params![content, cid])
                    .map_err(|e| e.to_string())?;
                tx.execute(
                    &format!("UPDATE {tbl} SET word_count = ?1, updated_at = datetime('now') WHERE id = ?2"),
                    params![wc, did],
                )
                .map_err(|e| e.to_string())?;
                (did, ver)
            } else {
                word_delta = Some(wc);
                let did = create_draft_record(&tx, ch, "write", content)?;
                let ver: i64 = tx
                    .query_row(&format!("SELECT version FROM {tbl} WHERE id = ?1"), [did], |r| r.get(0))
                    .unwrap_or(1);
                (did, ver)
            };
            let slot = if wish {
                if content.trim().is_empty() { return Err("VARIANT_CONTENT_REQUIRED".into()); }
                candidates::store(&tx,"draft",&format!("chapter:{ch}"),content)?
            } else { None };
            tx.commit().map_err(|e| e.to_string())?;
            let new_rev = compute_draft_revision(draft_id, ver, content);
            Ok((
                json!({
                    "success": true,
                    "draftId": draft_id,
                    "chapterNumber": ch,
                    "wordCount": wc,
                    "draftRevision": new_rev, "slot":slot,
                }),
                Some(json!({ "resource": "drafts", "draftId": draft_id, "projectSession": session_json })),
            ))
        }

        "leekwriter_add_chapter" => {
            let tbl = draft_table_name(db_ref);
            let max_bp: i64 = db_ref
                .query_row("SELECT COALESCE(MAX(chapter_number), 0) FROM blueprints", [], |r| r.get(0))
                .unwrap_or(0);
            let max_dr: i64 = db_ref
                .query_row(
                    &format!("SELECT COALESCE(MAX(chapter_number), 0) FROM {tbl} WHERE status IS NOT 'deleted'"),
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let ch = max_bp.max(max_dr) + 1;
            let title = args
                .get("title")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(String::from)
                .unwrap_or_else(|| format!("第{ch}章"));
            let tx = db_ref.unchecked_transaction().map_err(|e|e.to_string())?;
            let mut bp = args.clone();
            if let Some(m) = bp.as_object_mut() {
                m.insert("chapterNumber".into(), json!(ch));
                m.insert("title".into(), json!(title));
            }
            upsert_blueprint_one(&tx, &bp)?;
            let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
            let draft_id = create_draft_record(&tx, ch, "write", content)?;
            let scope = format!("chapter:{ch}");
            let (slot,blueprint_slot) = if wish {
                (candidates::store(&tx,"draft",&scope,content)?,candidates::store(&tx,"blueprint",&scope,&candidates::plan(args))?)
            }else{(None,None)};
            tx.commit().map_err(|e|e.to_string())?;
            Ok((
                json!({ "success": true, "chapterNumber": ch, "draftId": draft_id, "title": title, "slot":slot, "blueprintSlot":blueprint_slot }),
                Some(json!({ "resource": "drafts", "draftId": draft_id, "projectSession": session_json })),
            ))
        }

        "leekwriter_read_creative_variants" => {
            let kind = args["kind"].as_str().ok_or("VARIANT_KIND_REQUIRED")?;
            let scope = args["scopeKey"].as_str().ok_or("VARIANT_SCOPE_REQUIRED")?;
            finalize::chapter_number(kind, scope).map_err(|_| "INVALID_VARIANT_SCOPE")?;
            Ok((finalize::variants(db_ref, kind, scope), None))
        }

        "leekwriter_save_creative_variant" => {
            let kind = args["kind"].as_str().ok_or("VARIANT_KIND_REQUIRED")?;
            let saved = candidates::save(db_ref,args,wish)?;
            let resource = match kind {
                "outline" => "outline",
                "blueprint" => "blueprints",
                _ => "drafts",
            };
            Ok((
                json!({ "success": true, "variant": saved }),
                Some(json!({ "resource": resource, "projectSession": session_json })),
            ))
        }

        "leekwriter_set_image" => {
            let stored=images::save(db_ref,args)?;
            let event=json!({"resource":"image","projectSession":session_json,"characterId":stored["characterId"]});
            Ok((stored,Some(event)))
        }
        "leekwriter_save_outline" => {
            let mut patch=args.clone();
            let fields=patch.as_object_mut().ok_or("INVALID_SETUP")?;
            fields.remove("projectName");
            let defaults=match fields.get("lengthPreset").and_then(Value::as_str){
                Some("long")=>Some((100,3000)),Some("medium")=>Some((30,2000)),
                Some("short")=>Some((1,5000)),Some("script")=>Some((60,600)),
                Some("custom")|None=>None,_=>return Err("INVALID_LENGTH_PRESET".into())
            };
            if let Some((n,w))=defaults {
                fields.entry("totalChapters").or_insert(json!(n));
                fields.entry("wordsPerChapter").or_insert(json!(w));
            }
            for k in ["totalChapters","wordsPerChapter","narrativeThreadDormantChapterThreshold"] {
                if fields.get(k).is_some_and(|v|v.as_i64().unwrap_or(0)<1){return Err("INVALID_LENGTH".into())}
            }
            let tx=db_ref.unchecked_transaction().map_err(|e|e.to_string())?;
            let outline = ["synopsis", "coreOutline"].iter().filter_map(|key| patch[*key].as_str()).find(|v| !v.trim().is_empty()).unwrap_or("");
            let slot = if wish { candidates::store(&tx,"outline","book",outline)? } else { None };
            context::record_setup_sources(&tx,&patch)?;
            update_project_core_from_json(&tx, &patch)?;
            tx.commit().map_err(|e|e.to_string())?;
            let mut config=patch;
            config.as_object_mut().unwrap().remove("synopsis");
            Ok((
                json!({ "success": true, "slot":slot }),
                Some(json!({ "resource": "outline", "projectSession": session_json, "config": config })),
            ))
        }

        "leekwriter_save_blueprint" => {
            if !args["chapterNumber"].as_i64().is_some_and(|n| (1..=9_007_199_254_740_991).contains(&n)) {
                return Err("INVALID_CHAPTER_NUMBER".into());
            }
            let tx=db_ref.unchecked_transaction().map_err(|e|e.to_string())?;
            upsert_blueprint_one(&tx, args)?;
            let scope=format!("chapter:{}",args["chapterNumber"]);
            let slot=if wish { candidates::store(&tx,"blueprint",&scope,&candidates::plan(args))? } else {None};
            tx.commit().map_err(|e|e.to_string())?;
            Ok((
                json!({ "success": true, "slot":slot }),
                Some(json!({ "resource": "blueprints", "projectSession": session_json })),
            ))
        }

        "leekwriter_read_characters" => Ok((read_character_roster_snapshot(db_ref), None)),

        "leekwriter_save_character" => {
            let res = upsert_single_character_from_mcp(db_ref, args)?;
            Ok((
                res,
                Some(json!({ "resource": "characters", "projectSession": session_json })),
            ))
        }

        "leekwriter_read_chapter_codex" => {
            let mut text = args
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let chapter = args["chapterNumber"].as_i64().filter(|n| *n>0);
            if text.trim().is_empty() {
                let ch = chapter.ok_or("CHAPTER_OR_TEXT_REQUIRED")?;
                let current = match finalize::draft(db_ref,ch,true)? {
                    Some(d) => Some(d),
                    None => finalize::draft(db_ref,ch,false)?,
                };
                text = current.and_then(|d| d["content"].as_str().map(str::to_owned)).unwrap_or_default();
            }
            let roster = read_character_roster_snapshot(db_ref);
            let mut matched = Vec::new();
            if let Some(entries) = roster.get("entries").and_then(|v| v.as_array()) {
                for entry in entries {
                    let cname = entry.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    if (!cname.is_empty() && text.contains(cname)) || context::matches_alias(&roster,entry,&text) {
                        let mut item = entry.clone();
                        if let Some(ch)=chapter {context::omit_later_state(&mut item,ch);}
                        matched.push(item);
                    }
                }
            }
            Ok((json!({ "matchedCount": matched.len(), "entries": matched }), None))
        }

        "leekwriter_read_plot" => Ok((read_plot_tree_bundle(db_ref), None)),

        "leekwriter_save_plot_tree" => {
            let mut snap = crate::handlers::db_cast_plot::normalize_plot(args["snapshot"].clone())?;
            let sources = read_plot_tree_bundle(db_ref);
            snap["version"] = json!(1);
            snap["generatedAt"] = json!(now_iso());
            snap["writingLanguage"] = sources["writingLanguage"].clone();
            snap["sourceRevision"] = sources["sourceRevision"].clone();
            let serialized = serde_json::to_string(&snap).map_err(|e| e.to_string())?;
            db_ref
                .execute(
                    "UPDATE project_core SET plot_tree_snapshot = ?1, updated_at = datetime('now') WHERE id = 'main'",
                    [&serialized],
                )
                .map_err(|e| e.to_string())?;
            Ok((
                json!({ "success": true }),
                Some(json!({ "resource": "plot", "projectSession": session_json })),
            ))
        }

        "leekwriter_save_thread" => {
            let title = args.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
            if title.is_empty() {
                return Err("THREAD_TITLE_REQUIRED".into());
            }
            let kind: Option<&str> = match args.get("type") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => {
                    let trimmed = s.trim();
                    if trimmed.chars().count() > 64 {
                        return Err("INVALID_THREAD_TYPE".into());
                    }
                    if trimmed.is_empty() { None } else { Some(trimmed) }
                }
                Some(_) => return Err("INVALID_THREAD_TYPE".into()),
            };
            let parse_opt_chapter = |key: &str| -> Result<Option<i64>, String> {
                match args.get(key) {
                    None | Some(Value::Null) => Ok(None),
                    Some(v) => v
                        .as_i64()
                        .filter(|&n| (1..=9_007_199_254_740_991).contains(&n))
                        .map(Some)
                        .ok_or_else(|| "INVALID_CHAPTER_RANGE".to_string()),
                }
            };
            let start = parse_opt_chapter("targetStartChapter")?;
            let end = parse_opt_chapter("targetEndChapter")?;
            let intent = args["authorIntent"].as_str();
            let now = now_sqlite();
            if let Some(value) = args.get("id") {
                let id = value.as_i64().ok_or("INVALID_PLAN_ID")?;
                let existing: Option<(i64, i64)> = db_ref
                    .query_row(
                        "SELECT target_start_chapter, target_end_chapter FROM narrative_thread_plans WHERE id = ?1",
                        params![id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?;
                let (old_start, old_end) = existing.ok_or("THREAD_NOT_FOUND")?;
                let eff_start = start.unwrap_or(old_start);
                let eff_end = end.unwrap_or(old_end);
                if eff_start < 1 || eff_end < eff_start {
                    return Err("INVALID_CHAPTER_RANGE".into());
                }
                let changed = db_ref.execute(
                    "UPDATE narrative_thread_plans SET title=?1, type=coalesce(?2,type),
                     target_start_chapter=?3, target_end_chapter=?4,
                     author_intent=coalesce(?5,author_intent), updated_at=?6 WHERE id=?7",
                    params![title, kind, eff_start, eff_end, intent, now, id],
                ).map_err(|e| e.to_string())?;
                if changed == 0 { return Err("THREAD_NOT_FOUND".into()); }
            } else {
                let eff_start = start.unwrap_or(1);
                let eff_end = end.unwrap_or(999_999);
                if eff_start < 1 || eff_end < eff_start {
                    return Err("INVALID_CHAPTER_RANGE".into());
                }
                db_ref.execute(
                    "INSERT INTO narrative_thread_plans (title,type,target_start_chapter,target_end_chapter,author_intent,created_at,updated_at)
                     VALUES (?1,?2,?3,?4,?5,?6,?6)",
                    params![title, kind.unwrap_or("foreshadowing"), eff_start, eff_end, intent.unwrap_or(""), now],
                ).map_err(|e| e.to_string())?;
            }
            Ok((
                json!({ "success": true, "threads": list_narrative_threads(db_ref) }),
                Some(json!({ "resource": "plot", "projectSession": session_json })),
            ))
        }

        "leekwriter_confirm_thread_event" => {
            let event = crate::handlers::db_cast_plot::confirm_thread_event(db_ref,args)?;
            Ok((
                json!({ "success": true, "event":event, "threads": list_narrative_threads(db_ref) }),
                Some(json!({ "resource": "plot", "projectSession": session_json })),
            ))
        }

        "leekwriter_open_view" => {
            const ALLOWED_VIEWS: &[&str] = &[
                "setup", "architecture", "characters", "blueprint", "manuscript", "chapter",
                "plot", "threads", "knowledge", "history", "trash",
                "import", "export", "library", "open-book", "new-book",
                "skills", "backup", "nutstore", "appearance", "mcp", "about", "run", "diagnostics",
            ];
            let view = args
                .get("view")
                .and_then(|v| v.as_str())
                .filter(|v| ALLOWED_VIEWS.contains(v))
                .ok_or("INVALID_VIEW")?;
            let chapter_number = match args.get("chapterNumber") {
                None | Some(Value::Null) => None,
                Some(v) => Some(
                    v.as_i64()
                        .filter(|&n| (1..=9_007_199_254_740_991).contains(&n))
                        .ok_or("INVALID_CHAPTER_NUMBER")?,
                ),
            };
            if view == "chapter" && chapter_number.is_none() {
                return Err("INVALID_CHAPTER_NUMBER".into());
            }
            let mut evt = json!({
                "resource": "view",
                "view": view,
                "projectSession": session_json,
            });
            if let Some(ch) = chapter_number {
                evt["chapterNumber"] = json!(ch);
            }
            Ok((json!({ "success": true, "view": view }), Some(evt)))
        }

        "leekwriter_add_reference" => {
            let title=args["title"].as_str().unwrap_or_default().trim();
            let content=args["content"].as_str().unwrap_or_default();
            if title.is_empty() || content.trim().is_empty() || content.chars().count()>250000 {
                return Err("INVALID_REFERENCE".into())
            }
            let (id,chunks)=insert_kb_doc(db_ref,title,title,"reference",content)?;
            Ok((json!({"documentId":id,"chunkCount":chunks}),Some(json!({"resource":"knowledge","projectSession":session_json}))))
        }
        "leekwriter_read_writing_context" =>
            Ok((context::read(db_ref,args).map_err(|e|e.to_string())?, None)),

        _ => Err(format!("Unknown MCP tool: {name}")),
        }
    })();

    if let Some(lock) = inner.writing_lock.as_mut() {
        if lock.writer == writer {
            lock.last_activity_at = now_iso();
        }
    }
    let ch_opt = args.get("chapterNumber").and_then(|v| v.as_i64()).or_else(||
        args["scopeKey"].as_str()?.strip_prefix("chapter:")?.parse().ok());
    let failed = result.is_err();
    AppState::record_activity(
        &mut inner,
        WritingActivity {
            at: Utc::now().timestamp_millis(),
            book: book_name,
            action: name.to_string(),
            chapter: ch_opt,
            delta: word_delta,
            failed: if failed { Some(true) } else { None },
        },
    );

    Ok((result, expired_before))
}
