use std::fs;
use std::path::PathBuf;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

use crate::state::{resolve_safe_subpath, AppState, GrantKind};

pub async fn handle(
    app: &AppHandle,
    window: &WebviewWindow,
    state: &AppState,
    channel: &str,
    args: &[Value],
) -> Result<Value, String> {
    if matches!(channel, "fs:read-file"|"fs:write-file"|"fs:read-json"|"fs:write-json"|"fs:mkdir"|"fs:check-exists"|"fs:list-dir") {
        let inner=state.inner.lock().map_err(|e|e.to_string())?;
        let (open, params)=inner.project_request(args)?;
        if crate::state::is_book_file(&open.root_path) {
            return super::book_files::handle(open,channel,params)
        }
    }
    match channel {
        "startup:get-state" => {
            let inner = state.inner.lock().map_err(|e| e.to_string())?;
            Ok(json!({
                "state": "ready",
                "globalGeneration": inner.global_generation,
                "appearanceRevisionFloor": inner.appearance_revision_floor
            }))
        }
        "startup:appearance-ack" => {
            let rev = args
                .first()
                .and_then(|v| v.get("profileRevision"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            if rev > inner.appearance_revision_floor {
                inner.appearance_revision_floor = rev;
            }
            Ok(json!(true))
        }
        "window:minimize" => {
            let _ = window.minimize();
            Ok(json!({ "success": true }))
        }
        "window:toggle-maximize" => {
            let is_max = window.is_maximized().unwrap_or(false);
            if is_max {
                let _ = window.unmaximize();
            } else {
                let _ = window.maximize();
            }
            Ok(json!({ "success": true, "maximized": !is_max }))
        }
        "window:close" => {
            request_window_close(window, state);
            Ok(json!({ "success": true }))
        }
        "window:resolve-close" => {
            let request_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let decision = args.get(1).and_then(|v| v.as_str()).unwrap_or("cancel");
            let mut matched = false;
            if let Ok(mut inner) = state.inner.lock() {
                if inner.pending_close_request_id.as_deref() == Some(request_id) && !request_id.is_empty() {
                    matched = true;
                    inner.pending_close_request_id = None;
                    inner.close_attempt_count = 0;
                    if decision == "proceed" {
                        inner.allow_window_close = true;
                    }
                }
            }
            if matched && decision == "proceed" {
                let _ = window.destroy();
                app.exit(0);
            }
            Ok(json!({ "success": matched }))
        }
        "window:notify-stage" => {
            let payload = args.first().cloned().unwrap_or_else(|| json!({}));
            let title = payload
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("LeekWriter")
                .trim()
                .to_string();
            let body = payload
                .get("body")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let shown = send_desktop_notification(&title, &body);
            Ok(json!({ "shown": shown }))
        }
        "config:get" => {
            let inner = state.inner.lock().map_err(|e| e.to_string())?;
            Ok(inner.config.clone())
        }
        "config:set" => {
            let patch = args.first().cloned().unwrap_or_else(|| json!({}));
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            if let (Some(dst), Some(src)) = (inner.config.as_object_mut(), patch.as_object()) {
                for (k, v) in src {
                    if k == "leekwriterMcpEnabled" || k == "stageModelIds" {
                        continue;
                    }
                    dst.insert(k.clone(), v.clone());
                }
            }
            AppState::persist_config(&inner)?;
            Ok(json!({ "success": true }))
        }
        "prompt:load-global" => {
            let inner = state.inner.lock().map_err(|e| e.to_string())?;
            let path = inner.app_data_dir.join("prompts.json");
            let templates = fs::read_to_string(&path)
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default();
            Ok(json!({ "templates": templates, "diagnostics": [] }))
        }
        "prompt:save-global" => {
            let tpl = args.first().cloned().unwrap_or_else(|| json!({}));
            let inner = state.inner.lock().map_err(|e| e.to_string())?;
            let path = inner.app_data_dir.join("prompts.json");
            let mut list: Vec<Value> = fs::read_to_string(&path)
                .ok()
                .and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok())
                .unwrap_or_default();
            let key = tpl.get("key").and_then(|v| v.as_str()).unwrap_or("");
            let lang = tpl
                .get("writingLanguage")
                .and_then(|v| v.as_str())
                .unwrap_or("zh-CN");
            list.retain(|item| {
                !(item.get("key").and_then(|v| v.as_str()) == Some(key)
                    && item
                        .get("writingLanguage")
                        .and_then(|v| v.as_str())
                        .unwrap_or("zh-CN")
                        == lang)
            });
            list.push(tpl);
            let text = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
            fs::write(&path, text).map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }
        "prompt:delete-global" => {
            let key = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let lang = args.get(1).and_then(|v| v.as_str()).unwrap_or("zh-CN");
            let inner = state.inner.lock().map_err(|e| e.to_string())?;
            let path = inner.app_data_dir.join("prompts.json");
            let mut list: Vec<Value> = fs::read_to_string(&path)
                .ok()
                .and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok())
                .unwrap_or_default();
            list.retain(|item| {
                !(item.get("key").and_then(|v| v.as_str()) == Some(key)
                    && item
                        .get("writingLanguage")
                        .and_then(|v| v.as_str())
                        .unwrap_or("zh-CN")
                        == lang)
            });
            let text = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
            fs::write(&path, text).map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }
        "dialog:select-folder" if args.first().and_then(Value::as_str)==Some("project-open") => {
            let Some(path) = pick_single_file(app, &[("LeekWriter", &["leek"])]).await else {return Ok(Value::Null)};
            if !crate::state::is_book_file(&path) || path.is_symlink() { return Err("PROJECT_DIRECTORY_UNSAFE".into()); }
            let grant_id = Uuid::new_v4().to_string();
            let name = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
            state.inner.lock().map_err(|e|e.to_string())?.insert_grant(grant_id.clone(),path,GrantKind::BookFile);
            Ok(json!({"grantId":grant_id,"displayName":name}))
        }
        "dialog:select-folder"
        | "dialog:select-export-directory"
        | "dialog:select-legacy-project"
        | "dialog:select-knowledge-folder"
        | "dialog:select-project-restore-target" => {
            let picked = pick_folder(app).await;
            let Some(path) = picked else {
                return Ok(Value::Null);
            };
            let display_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("folder")
                .to_string();
            let grant_kind = match channel {
                "dialog:select-knowledge-folder" | "dialog:select-legacy-project" => GrantKind::ReadDir,
                _ => GrantKind::ReadWriteDir,
            };
            let grant_id = Uuid::new_v4().to_string();
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            inner.insert_grant(grant_id.clone(), path, grant_kind);
            Ok(json!({ "grantId": grant_id, "displayName": display_name }))
        }
        "dialog:select-project-archive-export" => {
            let suggested = args
                .first()
                .and_then(|v| v.as_str())
                .unwrap_or("LeekWriter-backup.zip")
                .to_string();
            let picked = pick_save_file(app, &suggested, &[("Archive", &["zip"])]).await;
            let Some(path) = picked else {
                return Ok(Value::Null);
            };
            let display_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&suggested)
                .to_string();
            let grant_id = Uuid::new_v4().to_string();
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            inner.insert_grant(grant_id.clone(), path, GrantKind::WriteFile);
            Ok(json!({ "grantId": grant_id, "displayName": display_name }))
        }
        "dialog:select-project-archive" => {
            let picked = pick_single_file(app, &[("Archive", &["zip"])]).await;
            let Some(path) = picked else {
                return Ok(Value::Null);
            };
            let display_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("backup.zip")
                .to_string();
            let grant_id = Uuid::new_v4().to_string();
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            inner.insert_grant(grant_id.clone(), path, GrantKind::ReadFile);
            Ok(json!({ "grantId": grant_id, "displayName": display_name }))
        }
        "dialog:select-novel-files" => {
            let picked = pick_single_file(app, &[("Manuscript", &["txt", "md", "markdown", "epub"])]).await;
            let Some(path) = picked else {
                return Ok(json!([]));
            };
            let display_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("manuscript.txt")
                .to_string();
            let grant_id = Uuid::new_v4().to_string();
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            inner.insert_grant(grant_id.clone(), path, GrantKind::ReadFile);
            Ok(json!([{ "grantId": grant_id, "displayName": display_name }]))
        }
        "dialog:select-knowledge-files" => {
            let picked = pick_multi_files(app, &[("Documents", &["txt", "md", "markdown", "json", "epub"])]).await;
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            let mut grants = Vec::new();
            for path in picked {
                let display_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("document.txt")
                    .to_string();
                let grant_id = Uuid::new_v4().to_string();
                inner.insert_grant(grant_id.clone(), path, GrantKind::ReadFile);
                grants.push(json!({ "grantId": grant_id, "displayName": display_name }));
            }
            Ok(json!(grants))
        }
        "fs:grant-read-file" => {
            let grant_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let rel = args.get(1).and_then(|v| v.as_str());
            let grant = {
                let inner = state.inner.lock().map_err(|e| e.to_string())?;
                inner
                    .grants
                    .get(grant_id)
                    .cloned()
                    .ok_or_else(|| "GRANT_NOT_FOUND".to_string())?
            };
            if !grant.allows_read() {
                return Err("GRANT_PERMISSION_DENIED".to_string());
            }
            let target = match rel {
                Some(r) if !r.trim().is_empty() => {
                    if !grant.is_dir_grant() {
                        return Err("GRANT_KIND_MISMATCH".to_string());
                    }
                    resolve_safe_subpath(&grant.path, r)?
                }
                _ => {
                    if grant.is_dir_grant() {
                        return Err("GRANT_KIND_MISMATCH".to_string());
                    }
                    grant.path
                }
            };
            match crate::handlers::import_run::extract_manuscript_text(&target) {
                Ok(content) => Ok(json!({ "success": true, "content": content })),
                Err(e) => Ok(json!({ "success": false, "content": "", "error": e })),
            }
        }
        "fs:grant-write-file" => {
            let grant_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let rel = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let content = args.get(2).and_then(|v| v.as_str()).unwrap_or("");
            let grant = {
                let inner = state.inner.lock().map_err(|e| e.to_string())?;
                inner
                    .grants
                    .get(grant_id)
                    .cloned()
                    .ok_or_else(|| "GRANT_NOT_FOUND".to_string())?
            };
            if !grant.allows_write() {
                return Err("GRANT_WRITE_DENIED".to_string());
            }
            let target = if rel.trim().is_empty() {
                if grant.is_dir_grant() {
                    return Err("GRANT_KIND_MISMATCH".to_string());
                }
                grant.path
            } else {
                if !grant.is_dir_grant() {
                    return Err("GRANT_KIND_MISMATCH".to_string());
                }
                resolve_safe_subpath(&grant.path, rel)?
            };
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            match fs::write(&target, content) {
                Ok(_) => Ok(json!({ "success": true })),
                Err(e) => Ok(json!({
                    "success": false,
                    "commitState": "not_committed",
                    "error": e.to_string()
                })),
            }
        }
        "fs:grant-mkdir" => {
            let grant_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let rel = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let grant = {
                let inner = state.inner.lock().map_err(|e| e.to_string())?;
                inner
                    .grants
                    .get(grant_id)
                    .cloned()
                    .ok_or_else(|| "GRANT_NOT_FOUND".to_string())?
            };
            if !grant.allows_write() || !grant.is_dir_grant() {
                return Err("GRANT_WRITE_DENIED".to_string());
            }
            let target = resolve_safe_subpath(&grant.path, rel)?;
            match fs::create_dir_all(&target) {
                Ok(_) => Ok(json!({ "success": true })),
                Err(e) => Ok(json!({ "success": false, "error": e.to_string() })),
            }
        }
        "fs:read-file" => {
            let file_path = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let root = open_root(state, args)?;
            let target = resolve_safe_subpath(&root, file_path)?;
            match fs::read_to_string(&target) {
                Ok(content) => Ok(json!({ "success": true, "content": content })),
                Err(e) => Ok(json!({ "success": false, "content": "", "error": e.to_string() })),
            }
        }
        "fs:write-file" => {
            let file_path = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let content = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let root = open_root(state, args)?;
            let target = resolve_safe_subpath(&root, file_path)?;
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            match fs::write(&target, content) {
                Ok(_) => Ok(json!({ "success": true, "commitState": "committed" })),
                Err(e) => Ok(json!({ "success": false, "commitState": "not_committed", "error": e.to_string() })),
            }
        }
        "fs:mkdir" => {
            let dir_path = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let root = open_root(state, args)?;
            let target = resolve_safe_subpath(&root, dir_path)?;
            match fs::create_dir_all(&target) {
                Ok(_) => Ok(json!({ "success": true })),
                Err(e) => Ok(json!({ "success": false, "error": e.to_string() })),
            }
        }
        "fs:check-exists" => {
            let file_path = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let root = open_root(state, args)?;
            let exists = resolve_safe_subpath(&root, file_path)
                .map(|p| p.exists())
                .unwrap_or(false);
            Ok(json!(exists))
        }
        "fs:list-dir" => {
            let dir_path = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let root = open_root(state, args)?;
            let target = resolve_safe_subpath(&root, dir_path)?;
            let mut nodes = Vec::new();
            if let Ok(entries) = fs::read_dir(&target) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let name = entry.file_name().to_string_lossy().to_string();
                    let is_dir = path.is_dir();
                    nodes.push(json!({
                        "name": name,
                        "path": path.to_string_lossy(),
                        "isDir": is_dir
                    }));
                }
            }
            Ok(json!(nodes))
        }
        "fs:read-json" => {
            let file_path = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let root = open_root(state, args)?;
            let target = resolve_safe_subpath(&root, file_path)?;
            match fs::read_to_string(&target)
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            {
                Some(data) => Ok(json!({ "success": true, "data": data })),
                None => Ok(json!({ "success": false, "data": null })),
            }
        }
        "fs:write-json" => {
            let file_path = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let data = args.get(1).cloned().unwrap_or(Value::Null);
            let root = open_root(state, args)?;
            let target = resolve_safe_subpath(&root, file_path)?;
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let text = serde_json::to_string_pretty(&data).unwrap_or_else(|_| "null".into());
            match fs::write(&target, text) {
                Ok(_) => Ok(json!({ "success": true })),
                Err(e) => Ok(json!({ "success": false, "error": e.to_string() })),
            }
        }
        _ => Err(format!("UNHANDLED_WINDOW_CONFIG_CHANNEL:{channel}")),
    }
}

pub fn request_window_close(window: &WebviewWindow, state: &AppState) {
    let force_close = if let Ok(mut inner) = state.inner.lock() {
        if inner.pending_close_request_id.is_some() {
            inner.close_attempt_count = inner.close_attempt_count.saturating_add(1);
            if inner.close_attempt_count >= 2 {
                inner.allow_window_close = true;
                inner.pending_close_request_id = None;
                true
            } else {
                false
            }
        } else {
            inner.close_attempt_count = 1;
            false
        }
    } else {
        true
    };

    if force_close {
        let _ = window.destroy();
        window.app_handle().exit(0);
        return;
    }

    let request_id = Uuid::new_v4().to_string();
    if let Ok(mut inner) = state.inner.lock() {
        inner.pending_close_request_id = Some(request_id.clone());
    }
    if window
        .emit("window:close-requested", json!({ "requestId": request_id }))
        .is_err()
    {
        if let Ok(mut inner) = state.inner.lock() {
            inner.allow_window_close = true;
            inner.pending_close_request_id = None;
        }
        let _ = window.destroy();
        window.app_handle().exit(0);
    }
}

fn open_root(state: &AppState, args: &[Value]) -> Result<PathBuf, String> {
    let inner = state.inner.lock().map_err(|e| e.to_string())?;
    let (open, _) = inner.project_request(args)?;
    Ok(open.root_path.clone())
}

pub async fn pick_folder(app: &AppHandle) -> Option<PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |picked| {
        let path = picked.and_then(|f| f.into_path().ok());
        let _ = tx.send(path);
    });
    rx.await.ok().flatten()
}

pub async fn pick_single_file(app: &AppHandle, filters: &[(&str, &[&str])]) -> Option<PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut builder = app.dialog().file();
    for (name, exts) in filters {
        builder = builder.add_filter(*name, exts);
    }
    builder.pick_file(move |picked| {
        let path = picked.and_then(|f| f.into_path().ok());
        let _ = tx.send(path);
    });
    rx.await.ok().flatten()
}

pub async fn pick_multi_files(app: &AppHandle, filters: &[(&str, &[&str])]) -> Vec<PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut builder = app.dialog().file();
    for (name, exts) in filters {
        builder = builder.add_filter(*name, exts);
    }
    builder.pick_files(move |picked| {
        let paths = picked
            .unwrap_or_default()
            .into_iter()
            .filter_map(|f| f.into_path().ok())
            .collect();
        let _ = tx.send(paths);
    });
    rx.await.ok().unwrap_or_default()
}

pub async fn pick_save_file(
    app: &AppHandle,
    file_name: &str,
    filters: &[(&str, &[&str])],
) -> Option<PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut builder = app.dialog().file().set_file_name(file_name);
    for (name, exts) in filters {
        builder = builder.add_filter(*name, exts);
    }
    builder.save_file(move |picked| {
        let path = picked.and_then(|f| f.into_path().ok());
        let _ = tx.send(path);
    });
    rx.await.ok().flatten()
}

fn send_desktop_notification(title: &str, body: &str) -> bool {
    if title.is_empty() && body.is_empty() {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        use std::process::{Command, Stdio};
        let esc = |s: &str| {
            s.replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace(['\r', '\n', '\0'], " ")
        };
        let script = format!(
            "display notification \"{}\" with title \"{}\"",
            esc(body),
            esc(title)
        );
        return Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok();
    }
    #[cfg(target_os = "linux")]
    {
        use std::process::{Command, Stdio};
        return Command::new("notify-send")
            .args([title, body])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok();
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (title, body);
        false
    }
}
