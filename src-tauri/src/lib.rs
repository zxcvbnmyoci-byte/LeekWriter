pub mod db;
pub mod handlers;
pub mod mcp;
pub mod security;
pub mod state;

use serde_json::Value;
use tauri::{AppHandle, Manager, State, WebviewWindow};

use crate::state::AppState;

#[tauri::command]
async fn ipc_dispatch(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    channel: String,
    args: Vec<Value>,
) -> Result<Value, String> {
    let app_state = state.inner().clone();
    dispatch_channel(&app, &window, &app_state, &channel, &args).await
}

async fn dispatch_channel(
    app: &AppHandle,
    window: &WebviewWindow,
    state: &AppState,
    channel: &str,
    args: &[Value],
) -> Result<Value, String> {
    if channel.starts_with("startup:")
        || channel.starts_with("window:")
        || channel.starts_with("config:")
        || channel.starts_with("prompt:")
        || channel.starts_with("dialog:")
        || channel.starts_with("fs:")
    {
        return handlers::window_config::handle(app, window, state, channel, args).await;
    }

    if channel.starts_with("project:") {
        return handlers::project::handle(Some(app), state, channel, args);
    }

    if channel == "db:global-search" || channel == "db:global-replace" {
        return handlers::global_search::handle(state, channel, args);
    }

    if channel.starts_with("character-avatar:")
        || channel.starts_with("character-identity:")
        || channel.starts_with("character-proposal:")
        || channel.starts_with("finalized-character:")
        || channel.starts_with("finalization:")
        || channel.starts_with("chapter:")
        || channel.starts_with("db:character-")
        || channel.starts_with("db:narrative-thread-")
        || channel.starts_with("db:plot-tree-")
        || channel.starts_with("db:consistency-exemption-")
        || channel.starts_with("db:continuity-")
        || channel == "db:blueprint-relationship-hints"
    {
        return handlers::db_cast_plot::handle(app, state, channel, args).await;
    }

    if channel.starts_with("db:") {
        return handlers::db_core::handle(state, channel, args);
    }

    if channel.starts_with("kb:") {
        return handlers::knowledge::handle(state, channel, args);
    }

    if channel.starts_with("cloud-backup:") {
        return handlers::cloud_backup::handle(state, channel, args).await;
    }

    if channel.starts_with("leekwriter-mcp:") {
        return mcp::handle_ipc(app, state, channel, args).await;
    }

    Err(format!("IPC_CHANNEL_NOT_ALLOWED:{channel}"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app_state = AppState::initialize();
    let auto_start_mcp = app_state
        .inner
        .lock()
        .map(|i| i.mcp_enabled)
        .unwrap_or(false);
    let close_state = app_state.clone();
    let exit_state = app_state.clone();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(app_state.clone())
        .on_window_event(move |window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let allowed = close_state
                    .inner
                    .lock()
                    .map(|i| i.allow_window_close)
                    .unwrap_or(true);
                if !allowed {
                    api.prevent_close();
                    if let Some(webview) = window.app_handle().get_webview_window(window.label()) {
                        handlers::window_config::request_window_close(&webview, &close_state);
                    }
                }
            }
        })
        .setup(move |app| {
            if auto_start_mcp {
                let handle = app.handle().clone();
                let st = app_state.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = mcp::start_server(&handle, &st).await;
                });
            }
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![ipc_dispatch])
        .build(tauri::generate_context!())
        .expect("error while building LeekWriter Tauri application");

    app.run(move |app_handle, event| {
        if let tauri::RunEvent::ExitRequested { api, .. } = event {
            let allowed = exit_state
                .inner
                .lock()
                .map(|i| i.allow_window_close)
                .unwrap_or(true);
            if !allowed {
                api.prevent_exit();
                if let Some(webview) = app_handle.get_webview_window("main") {
                    handlers::window_config::request_window_close(&webview, &exit_state);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use super::*;
    use crate::db::open_or_init_project_db;
    use crate::handlers::db_cast_plot::{
        commit_character_roster, list_narrative_threads, read_character_roster_snapshot,
        read_plot_tree_bundle,
    };
    use crate::handlers::db_core::{
        create_draft_record, get_book_variant_word_stats, get_creative_variant_group,
        read_project_core_value, save_creative_variant_slot, update_project_core_from_json,
        upsert_blueprint_one,
    };
    use crate::handlers::global_search::{run_global_replace, run_global_search};
    use crate::handlers::knowledge::search_kb_docs;
    use uuid::Uuid;

    fn temp_db() -> (std::path::PathBuf, rusqlite::Connection) {
        let dir = std::env::temp_dir().join(format!("leekwriter-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = open_or_init_project_db(&dir).unwrap();
        (dir, conn)
    }

    #[test]
    fn schema_v15_and_core_crud_work() {
        let (dir, conn) = temp_db();
        let ver: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 15);

        update_project_core_from_json(
            &conn,
            &json!({
                "projectName": "九世修仙录",
                "premise": "主角楚天生重生九世。",
                "synopsis": "九世轮回，重踏仙途。"
            }),
        )
        .unwrap();
        let core = read_project_core_value(&conn).unwrap();
        assert_eq!(core["projectName"], "九世修仙录");
        assert_eq!(core["premise"], "主角楚天生重生九世。");

        upsert_blueprint_one(
            &conn,
            &json!({
                "chapterNumber": 1,
                "title": "九世初醒",
                "purpose": "引出楚天生觉醒灵根",
                "keyEvents": "河边捉到碧水金蟾"
            }),
        )
        .unwrap();

        let body = "楚天生站在河边，看着手中的碧水金蟾。";
        let draft_id = create_draft_record(&conn, 1, "write", body).unwrap();
        assert!(draft_id > 0);

        // 4-slot creative variants
        save_creative_variant_slot(&conn, "draft", "chapter:1", 1, "草稿一", "楚天生初试拳法。").unwrap();
        save_creative_variant_slot(&conn, "draft", "chapter:1", 2, "草稿二", "楚天生河畔悟道，心神大震。").unwrap();
        let group = get_creative_variant_group(&conn, "draft", "chapter:1");
        assert_eq!(group["slots"].as_object().unwrap().len(), 6);
        assert_eq!(group["slots"]["1"]["title"], "草稿一");
        assert_eq!(group["slots"]["2"]["title"], "草稿二");

        let stats = get_book_variant_word_stats(&conn);
        assert!(stats["draftSlotTotals"]["1"].as_i64().unwrap() > 0);
        assert!(stats["draftSlotTotals"]["2"].as_i64().unwrap() > 0);
        assert!(stats["manuscriptTotalWords"].as_i64().unwrap() > 0);

        // Verify MCP tool definitions are complete
        let tools = crate::mcp::tool_definitions();
        assert!(tools.as_array().unwrap().len() >= 18);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cast_threads_plot_and_global_search_replace_work() {
        let (dir, conn) = temp_db();

        // Characters commit & read
        let commit_res = commit_character_roster(
            &conn,
            &json!({
                "operationId": "op-1",
                "entries": [
                    {
                        "characterId": "draft:1",
                        "name": "楚天生",
                        "role": "protagonist",
                        "personality": "坚韧果断",
                        "relationships": [{ "target": "严老", "relation": "师徒" }]
                    },
                    {
                        "characterId": "draft:2",
                        "name": "严老",
                        "role": "supporting",
                        "personality": "深藏不露"
                    }
                ]
            }),
        )
        .unwrap();
        assert_eq!(commit_res["success"], true);
        let roster = read_character_roster_snapshot(&conn);
        assert_eq!(roster["entries"].as_array().unwrap().len(), 2);

        // Draft + global search + global replace (rename)
        let body = "楚天生向严老行礼，楚天生决定启程。";
        create_draft_record(&conn, 1, "write", body).unwrap();
        let search = run_global_search(
            &conn,
            &json!({
                "query": "楚天生",
                "isRegex": false,
                "caseSensitive": false,
                "scope": {
                    "prose": true,
                    "includeFinalized": false,
                    "outlineAndBlueprints": true,
                    "draftVariants": false,
                    "characters": true
                }
            }),
        )
        .unwrap();
        assert_eq!(search["totalMatches"], 3);

        let replace = run_global_replace(
            &conn,
            &json!({
                "query": "楚天生",
                "replacement": "楚云生",
                "isRegex": false,
                "caseSensitive": false,
                "scope": {
                    "prose": true,
                    "includeFinalized": false,
                    "outlineAndBlueprints": true,
                    "draftVariants": false,
                    "characters": true
                }
            }),
        )
        .unwrap();
        assert_eq!(replace["success"], true);
        assert_eq!(replace["replacedOccurrences"], 3);

        let roster_after = read_character_roster_snapshot(&conn);
        assert_eq!(roster_after["entries"][0]["name"], "楚云生");

        // Narrative threads & plot tree
        conn.execute(
            "INSERT INTO narrative_thread_plans (title, type, target_start_chapter, target_end_chapter, author_intent)
             VALUES ('碧水金蟾来历', 'foreshadowing', 1, 999999, '后续揭晓上古血脉')",
            [],
        )
        .unwrap();
        let threads = list_narrative_threads(&conn);
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0]["overdue"], false);

        let plot = read_plot_tree_bundle(&conn);
        assert_eq!(plot["narrativeThreads"].as_array().unwrap().len(), 1);

        // KB search
        conn.execute(
            "INSERT INTO knowledge_documents (id, title, source_name, category, content, char_count)
             VALUES ('doc-1', '宗门境界.md', '宗门境界.md', 'reference', '炼气、筑基、金丹、元婴四大境界。', 17)",
            [],
        )
        .unwrap();
        let hits = search_kb_docs(&conn, "金丹境界", 5);
        assert!(!hits.is_empty());

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn copied_guides_match_the_registered_mcp_tools() {
        use std::collections::BTreeSet;
        let definitions = crate::mcp::tool_definitions();
        let tools = definitions.as_array().unwrap();
        let names: BTreeSet<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), tools.len());
        for guide in [
            include_str!("../../src/components/stage/agent-guide.zh-CN.md"),
            include_str!("../../src/components/stage/agent-guide.en-US.md"),
        ] {
            assert_eq!(guide.matches("<!-- MCP_CONFIG -->").count(), 1);
            let mentioned = guide.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .filter(|s| s.starts_with("leekwriter_")).collect::<BTreeSet<_>>();
            assert_eq!(mentioned, names);
        }
    }

    #[test]
    fn p0_mcp_config_and_export_snapshot_contracts_match_frontend() {
        // 1. leekwriter-mcp:config must be pure JSON pointing to native Rust --mcp-stdio binary
        let raw = crate::mcp::format_mcp_config_json(std::path::Path::new("/Applications/LeekWriter.app/Contents/MacOS/leekwriter"), 43129);
        let parsed: Value = serde_json::from_str(&raw).expect("config must be valid JSON");
        assert_eq!(parsed["mcpServers"]["leekwriter"]["command"], "/Applications/LeekWriter.app/Contents/MacOS/leekwriter");
        assert_eq!(parsed["mcpServers"]["leekwriter"]["args"], json!(["--mcp-stdio"]));
        assert_eq!(parsed["mcpServers"]["leekwriter"]["env"]["LEEKWRITER_MCP_PORT"], "43129");

        // 2. db:draft-export-snapshot array & authority receipt boolean
        let (dir, conn) = temp_db();
        upsert_blueprint_one(&conn, &json!({ "chapterNumber": 1, "title": "初入青霖" })).unwrap();
        upsert_blueprint_one(&conn, &json!({ "chapterNumber": 2, "title": "金蟾初现" })).unwrap();
        let d1 = create_draft_record(&conn, 1, "write", "第一章正文内容。").unwrap();
        let _d2 = create_draft_record(&conn, 2, "write", "第二章草稿内容。").unwrap();
        conn.execute("UPDATE drafts_all SET status = 'finalized' WHERE id = ?1", [d1]).unwrap();

        let md_snap = crate::handlers::db_core::build_export_snapshot(&conn, None).unwrap();
        assert_eq!(md_snap.len(), 1);
        assert_eq!(md_snap[0]["chapterNumber"], 1);
        assert_eq!(md_snap[0]["title"], "初入青霖");
        assert_eq!(md_snap[0]["contentHash"].as_str().unwrap().len(), 64);

        let txt_snap = crate::handlers::db_core::build_export_snapshot(&conn, Some("txt")).unwrap();
        assert_eq!(txt_snap.len(), 2);
        assert!(crate::handlers::db_core::matches_export_receipt(&conn, &json!(txt_snap), Some("txt")));
        assert!(!crate::handlers::db_core::matches_export_receipt(&conn, &json!([]), Some("txt")));

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn p1_security_and_data_integrity_guards_work() {
        let (dir, conn) = temp_db();

        // 1. resolve_safe_subpath rejects traversal even via nonexistent nested directories
        assert!(crate::state::resolve_safe_subpath(&dir, "sub/ok.txt").is_ok());
        assert!(crate::state::resolve_safe_subpath(&dir, "nonexistent/../../etc/passwd").is_err());
        assert!(crate::state::resolve_safe_subpath(&dir, "../outside.txt").is_err());
        assert!(crate::state::resolve_safe_subpath(&dir, "/etc/passwd").is_err());

        // 2. sha256_bytes hashes full payload (not truncated to 64KB)
        let mut a = vec![0u8; 70_000];
        let mut b = vec![0u8; 70_000];
        a[69_999] = 1;
        b[69_999] = 2;
        assert_ne!(crate::state::sha256_bytes(&a), crate::state::sha256_bytes(&b));

        // 3. DB guards via AppState: notes conflict, draft expectedSaved conflict, finalized delete guard, annotation commit
        let state = AppState::initialize();
        {
            let mut inner = state.inner.lock().unwrap();
            inner.open_project = Some(crate::state::OpenProject {
                project_id: "proj-1".into(),
                lease_id: "lease-1".into(),
                root_path: dir.clone(),
                name: "TestBook".into(),
                db: conn,
            });
        }

        // project:delete must reject wrong lease/projectId
        let bad_del = crate::handlers::project::handle(
            None,
            &state,
            "project:delete",
            &[json!(dir.to_string_lossy()), json!("wrong-id"), json!("wrong-lease")],
        )
        .unwrap();
        assert_eq!(bad_del["success"], false);
        assert!(dir.exists());

        let session = json!({
            "projectId": "proj-1", "leaseId": "lease-1", "projectPath": dir
        });
        // notes optimistic lock conflict
        let ok_notes = crate::handlers::db_core::handle(&state, "db:notes-save", &[json!(""), json!("[\"a\"]"), session.clone()]).unwrap();
        assert_eq!(ok_notes["success"], true);
        let conflict_notes = crate::handlers::db_core::handle(&state, "db:notes-save", &[json!("stale"), json!("[\"b\"]"), session.clone()]).unwrap();
        assert_eq!(conflict_notes["success"], false);
        assert_eq!(conflict_notes["errorCode"], "NOTES_CONFLICT");

        // draft expectedSaved conflict + annotation commit + finalized delete protection
        let created = crate::handlers::db_core::handle(
            &state,
            "db:draft-create",
            &[json!({ "chapterNumber": 1, "source": "write", "content": "初始正文" }), session.clone()],
        )
        .unwrap();
        let did = created["id"].as_i64().unwrap();

        let conflict_save = crate::handlers::db_core::handle(
            &state,
            "db:draft-update-content",
            &[json!(did), json!("新正文"), json!(3), json!(dir.to_string_lossy()), json!("旧的错误内容"), session.clone()],
        )
        .unwrap();
        assert_eq!(conflict_save["success"], false);

        let ann = crate::handlers::db_core::handle(
            &state,
            "db:annotation-commit",
            &[json!({
                "draftId": did,
                "expectedSaved": "初始正文",
                "before": "初始正文",
                "after": "润色后正文",
                "annotations": [{ "id": "a1", "comment": "更好" }]
            }), session.clone()],
        )
        .unwrap();
        assert_eq!(ann["success"], true);
        let ann_list = crate::handlers::db_core::handle(&state, "db:annotation-history-list", &[json!(did), session.clone()]).unwrap();
        assert_eq!(ann_list.as_array().unwrap().len(), 1);
        assert_eq!(ann_list[0]["after"], "润色后正文");

        let _ = crate::handlers::db_core::handle(&state, "db:draft-update-status", &[json!(did), json!("finalized"), session.clone()]).unwrap();
        let fin_del = crate::handlers::db_core::handle(&state, "db:draft-delete", &[json!(did), session.clone()]).unwrap();
        assert_eq!(fin_del["success"], false);
        assert_eq!(fin_del["errorCode"], "FINALIZED_DRAFT_DELETE_REQUIRED");

        // 4. MCP idle lock timeout expiration
        {
            let mut inner = state.inner.lock().unwrap();
            let old_ts = (chrono::Utc::now() - chrono::Duration::minutes(11)).to_rfc3339();
            let lock_db = open_or_init_project_db(&dir).unwrap();
            inner.writing_locks.push(crate::state::WritingLockState {
                metadata_revision: 0,
                session_key: "test-key".into(), idle_minutes: 10,
                id: "lock-1".into(),
                writer: "agent-a".into(),
                project_id: "proj-1".into(),
                lease_id: "lease-1".into(),
                root_path: dir.clone(),
                path: dir.to_string_lossy().to_string(),
                book: "TestBook".into(),
                started_at: old_ts.clone(),
                last_activity_at: old_ts,
                finalization_access: Default::default(),
                acknowledged: true,
                ack_tx: None,
                db: lock_db,
            });
            assert!(crate::mcp::expire_stale_writing_lock_in_memory(&mut inner, chrono::Utc::now()));
            assert!(inner.writing_locks.is_empty());
        }

        // Release DB handle before removing dir
        state.inner.lock().unwrap().open_project = None;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn p0_finalization_reopen_trash_and_mcp_lock_isolation_work() {
        let (dir, conn) = temp_db();
        upsert_blueprint_one(&conn, &json!({ "chapterNumber": 1, "title": "初入宗门" })).unwrap();
        let d1 = create_draft_record(&conn, 1, "write", "第一章原文内容。").unwrap();

        // 1. finalization:commit must return committed=true + contentRevision
        let fin = crate::handlers::db_cast_plot::commit_finalization(
            &conn,
            &json!({
                "draftId": d1,
                "chapterNumber": 1,
                "chapterTitle": "初入宗门",
                "content": "第一章定稿内容。",
                "contentRevision": 3
            }),
        )
        .unwrap();
        assert_eq!(fin["success"], true);
        assert_eq!(fin["committed"], true);
        assert_eq!(fin["contentRevision"], 3);
        let fin_id = fin["finalizationId"].as_str().unwrap().to_string();

        // finalization:retry takes string finalizationId
        let retry = crate::handlers::db_cast_plot::retry_finalization(&conn, Some(&json!(fin_id))).unwrap();
        assert_eq!(retry["success"], true);
        assert_eq!(retry["committed"], true);

        // 2. chapter:reopen returns created=true then reuses with created=false
        let r1 = crate::handlers::db_cast_plot::reopen_chapter(&conn, &json!({ "chapterNumber": 1 })).unwrap();
        assert_eq!(r1["success"], true);
        assert_eq!(r1["created"], true);
        let r2 = crate::handlers::db_cast_plot::reopen_chapter(&conn, &json!({ "chapterNumber": 1 })).unwrap();
        assert_eq!(r2["success"], true);
        assert_eq!(r2["created"], false);
        assert_eq!(r2["draftId"], r1["draftId"]);

        // 3. chapter:delete-finalized -> trash-list (entries + into-gap) -> trash-restore -> delete -> purge
        let del = crate::handlers::db_cast_plot::delete_finalized_chapter(
            &conn,
            &json!({ "draftId": d1, "chapterNumber": 1 }),
        )
        .unwrap();
        assert_eq!(del["success"], true);
        assert_eq!(del["committed"], true);
        let del_id = del["operation"]["operationId"].as_str().unwrap().to_string();

        let trash = crate::handlers::db_cast_plot::list_trashed_chapters(&conn).unwrap();
        let entries = trash["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["restoreMode"], "into-gap");
        assert_eq!(entries[0]["versionCount"], 1);

        // Mismatched expectedMode rejected
        let bad_restore = crate::handlers::db_cast_plot::restore_trashed_chapter(
            &conn,
            &json!({ "deletionId": del_id, "draftId": d1, "expectedMode": "as-history" }),
        )
        .unwrap();
        assert_eq!(bad_restore["success"], false);
        assert_eq!(bad_restore["error"], "CHAPTER_RESTORE_MODE_CHANGED");

        // Matching restore succeeds with outcome='restored'
        let ok_restore = crate::handlers::db_cast_plot::restore_trashed_chapter(
            &conn,
            &json!({ "deletionId": del_id, "draftId": d1, "expectedMode": "into-gap" }),
        )
        .unwrap();
        assert_eq!(ok_restore["success"], true);
        assert_eq!(ok_restore["outcome"], "restored");

        // Delete again and purge via { deletionIds: [...] }
        let del2 = crate::handlers::db_cast_plot::delete_finalized_chapter(
            &conn,
            &json!({ "draftId": d1, "chapterNumber": 1 }),
        )
        .unwrap();
        let del2_id = del2["operation"]["operationId"].as_str().unwrap().to_string();
        let purge = crate::handlers::db_cast_plot::purge_trash(&conn, &json!({ "deletionIds": [del2_id] })).unwrap();
        assert_eq!(purge["success"], true);
        assert_eq!(purge["purged"].as_array().unwrap().len(), 1);

        // 4. MCP write-lock enforcement + dedicated DB isolation + expectedRevision + projectSession guard
        let state = AppState::initialize();
        {
            let mut inner = state.inner.lock().unwrap();
            inner.open_project = Some(crate::state::OpenProject {
                project_id: "proj-a".into(),
                lease_id: "lease-a".into(),
                root_path: dir.clone(),
                name: "BookA".into(),
                db: conn,
            });
        }

        // projectSession mismatch must be rejected
        let stale_session = json!({
            "projectId": "proj-a",
            "leaseId": "stale-lease",
            "projectPath": dir.to_string_lossy()
        });
        assert!(state.inner.lock().unwrap().verified_project(&stale_session).is_err());

        // MCP write tool without lock must fail
        let (no_lock_res, _) = crate::mcp::execute_mcp_tool_sync(
            &state,
            "agent-1",
            "leekwriter_save_draft",
            &json!({ "chapterNumber": 2, "content": "未锁书写入" }),
        )
        .unwrap();
        assert!(no_lock_res.is_err());

        // Acquire acknowledged dedicated lock, then close UI open_project (simulating handoff to Library)
        {
            let mut inner = state.inner.lock().unwrap();
            let dedicated = open_or_init_project_db(&dir).unwrap();
            inner.writing_locks.push(crate::state::WritingLockState {
                metadata_revision: 0,
                session_key: "test-key".into(), idle_minutes: 10,
                id: "lock-a".into(),
                writer: "agent-1".into(),
                project_id: "proj-a".into(),
                lease_id: "lease-a".into(),
                root_path: dir.clone(),
                path: dir.to_string_lossy().to_string(),
                book: "BookA".into(),
                started_at: crate::state::now_iso(),
                last_activity_at: crate::state::now_iso(),
                finalization_access: Default::default(),
                acknowledged: true,
                ack_tx: None,
                db: dedicated,
            });
            inner.open_project = None;
        }

        // Human cannot reopen locked book while Agent holds lock
        let blocked_open = crate::handlers::project::handle(
            None,
            &state,
            "project:open",
            &[json!(dir.to_string_lossy()), json!("tok-1")],
        )
        .unwrap();
        assert_eq!(blocked_open["success"], false);
        assert_eq!(blocked_open["errorCode"], "PROJECT_LOCKED_BY_AGENT");

        // Agent CAN write to locked book even though UI open_project is None!
        let (saved_res, _) = crate::mcp::execute_mcp_tool_sync(
            &state,
            "agent-1",
            "leekwriter_save_draft",
            &json!({"sessionKey":"test-key","projectId":"proj-a", "chapterNumber": 2, "content": "AI 锁书期间写入的第二章。" }),
        )
        .unwrap();
        let (saved_val, _) = saved_res.unwrap();
        let rev1 = saved_val["draftRevision"].as_str().unwrap().to_string();

        // Wrong expectedRevision rejected
        let (bad_rev, _) = crate::mcp::execute_mcp_tool_sync(
            &state,
            "agent-1",
            "leekwriter_save_draft",
            &json!({"sessionKey":"test-key","projectId":"proj-a", "chapterNumber": 2, "content": "冲突覆盖", "expectedRevision": "wrong-rev" }),
        )
        .unwrap();
        assert!(bad_rev.is_err());

        // Correct expectedRevision succeeds
        let (ok_rev, _) = crate::mcp::execute_mcp_tool_sync(
            &state,
            "agent-1",
            "leekwriter_save_draft",
            &json!({"sessionKey":"test-key","projectId":"proj-a", "chapterNumber": 2, "content": "AI 更新后的第二章。", "expectedRevision": rev1 }),
        )
        .unwrap();
        assert!(ok_rev.is_ok());

        // Read-only peek must not create project.id on an empty directory
        let empty_dir = std::env::temp_dir().join(format!("leekwriter-peek-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&empty_dir).unwrap();
        assert!(crate::db::open_project_db_readonly(&empty_dir).is_err());
        assert!(!empty_dir.join(".ai-novel").exists());
        let _ = std::fs::remove_dir_all(empty_dir);

        state.inner.lock().unwrap().writing_locks.clear();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn audit_security_and_integrity_regressions_work() {
        use crate::handlers::cloud_backup::{
            validate_cloud_endpoint, validate_generation_id,
        };
        use crate::state::{
            constant_time_eq, copy_legacy_app_data_files, is_safe_identifier, save_keychain_secret,
            GrantEntry, GrantKind,
        };

        // 1. Keychain account_id injection & identifier validation
        assert!(!is_safe_identifier("acct\ndelete-generic-password", 64));
        assert!(!is_safe_identifier("../escape", 64));
        assert!(is_safe_identifier("acct_01-ok", 64));
        assert!(!save_keychain_secret("bad\naccount", "secret"));
        assert!(constant_time_eq(b"abcdef", b"abcdef"));
        assert!(!constant_time_eq(b"abcdef", b"abcdeg"));
        assert!(!constant_time_eq(b"abc", b"abcd"));

        // 2. Cloud backup endpoint HTTPS + SSRF + generationId validation
        assert!(validate_cloud_endpoint("https://dav.jianguoyun.com/dav").is_ok());
        assert_eq!(
            validate_cloud_endpoint("http://dav.jianguoyun.com/dav"),
            Err("CLOUD_BACKUP_ENDPOINT_HTTPS_REQUIRED")
        );
        assert_eq!(
            validate_cloud_endpoint("https://127.0.0.1/dav"),
            Err("CLOUD_BACKUP_ENDPOINT_PRIVATE_HOST_BLOCKED")
        );
        assert_eq!(
            validate_cloud_endpoint("https://localhost:8443/dav"),
            Err("CLOUD_BACKUP_ENDPOINT_PRIVATE_HOST_BLOCKED")
        );
        assert_eq!(
            validate_cloud_endpoint("https://192.168.1.10/dav"),
            Err("CLOUD_BACKUP_ENDPOINT_PRIVATE_HOST_BLOCKED")
        );
        assert!(validate_generation_id("gen-1234_abcd").is_ok());
        assert_eq!(
            validate_generation_id("../other-book/gen-1"),
            Err("CLOUD_BACKUP_GENERATION_ID_INVALID")
        );

        // 3. Zip traversal rejection in restore_copy
        let mut zip_buf = std::io::Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut zip_buf);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("../escape.txt", opts).unwrap();
            std::io::Write::write_all(&mut zw, b"evil").unwrap();
            zw.finish().unwrap();
        }
        let zip_target = std::env::temp_dir().join(format!("leekwriter-zip-{}", Uuid::new_v4()));
        assert_eq!(
            crate::handlers::archive::restore_copy(zip_buf, &zip_target),
            Err("ARCHIVE_PATH_TRAVERSAL_REJECTED".to_string())
        );
        let _ = std::fs::remove_dir_all(&zip_target);

        // 4. Grant capability boundaries
        let ro_file = GrantEntry {
            path: std::path::PathBuf::from("/tmp/a.txt"),
            kind: GrantKind::ReadFile,
        };
        assert!(ro_file.allows_read());
        assert!(!ro_file.allows_write());
        assert!(!ro_file.is_dir_grant());

        // 5. project:open rejects arbitrary non-recent paths & project:delete respects writing_lock
        let (dir, conn) = temp_db();
        let ungranted_dir = std::env::temp_dir().join(format!("leekwriter-ungranted-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&ungranted_dir).unwrap();

        let state = AppState::initialize();
        {
            let mut inner = state.inner.lock().unwrap();
            inner.open_project = Some(crate::state::OpenProject {
                project_id: "proj-sec".into(),
                lease_id: "lease-sec".into(),
                root_path: dir.clone(),
                name: "SecBook".into(),
                db: conn,
            });
        }
        let denied_open = crate::handlers::project::handle(
            None,
            &state,
            "project:open",
            &[json!(ungranted_dir.to_string_lossy()), json!("tok-ungranted")],
        )
        .unwrap();
        assert_eq!(denied_open["success"], false);
        assert_eq!(denied_open["errorCode"], "PROJECT_OPEN_GRANT_REQUIRED");

        // Preview capabilities survive repeated recent-list calls
        {
            let mut inner = state.inner.lock().unwrap();
            inner.recent_projects.push(crate::state::RecentProject {
                name: "SecBook".into(),
                path: dir.to_string_lossy().to_string(),
                updated_at: crate::state::now_iso(),
                project_id: Some("proj-sec".into()),
                preview_capability_id: None,
                author_stopped: false,
            });
        }
        let recents_1 = crate::handlers::project::handle(None, &state, "project:recent-list", &[]).unwrap();
        let cap_1 = recents_1[0]["previewCapabilityId"].as_str().unwrap().to_string();
        let recents_2 = crate::handlers::project::handle(None, &state, "project:recent-list", &[]).unwrap();
        let cap_2 = recents_2[0]["previewCapabilityId"].as_str().unwrap().to_string();
        assert_eq!(cap_1, cap_2);

        // Acquire writing_lock and verify project:delete is blocked even with matching lease
        {
            let mut inner = state.inner.lock().unwrap();
            let lock_db = open_or_init_project_db(&dir).unwrap();
            inner.writing_locks.push(crate::state::WritingLockState {
                metadata_revision: 0,
                session_key: "test-key".into(), idle_minutes: 10,
                id: "lock-sec".into(),
                writer: "agent-sec".into(),
                project_id: "proj-sec".into(),
                lease_id: "lease-sec".into(),
                root_path: dir.clone(),
                path: dir.to_string_lossy().to_string(),
                book: "SecBook".into(),
                started_at: crate::state::now_iso(),
                last_activity_at: crate::state::now_iso(),
                finalization_access: Default::default(),
                acknowledged: true,
                ack_tx: None,
                db: lock_db,
            });
        }
        let locked_del = crate::handlers::project::handle(
            None,
            &state,
            "project:delete",
            &[json!(dir.to_string_lossy()), json!("proj-sec"), json!("lease-sec")],
        )
        .unwrap();
        assert_eq!(locked_del["success"], false);
        assert_eq!(locked_del["errorCode"], "PROJECT_LOCKED_BY_AGENT");
        assert!(dir.exists());

        // 6. MCP leekwriter_save_draft validates expectedRevision against finalized chapter without mutating title
        {
            let inner = state.inner.lock().unwrap();
            let db = &inner.writing_locks.first().unwrap().db;
            upsert_blueprint_one(db, &json!({ "chapterNumber": 1, "title": "原标题" })).unwrap();
            let d1 = create_draft_record(db, 1, "write", "定稿正文").unwrap();
            db.execute("UPDATE drafts_all SET status = 'finalized' WHERE id = ?1", [d1])
                .unwrap();
        }
        let (read_res, _) = crate::mcp::execute_mcp_tool_sync(
            &state,
            "agent-sec",
            "leekwriter_read_chapter",
            &json!({"sessionKey":"test-key","projectId":"proj-sec", "chapterNumber": 1 }),
        )
        .unwrap();
        let (ch_val, _) = read_res.unwrap();
        let plan_rev = ch_val["blueprint"]["revision"].clone();
        let fin_rev = ch_val["draft"]["draftRevision"].as_str().unwrap().to_string();

        let (bad_save, _) = crate::mcp::execute_mcp_tool_sync(
            &state,
            "agent-sec",
            "leekwriter_save_draft",
            &json!({"sessionKey":"test-key","projectId":"proj-sec",
                "chapterNumber": 1,
                "title": "被错误篡改的标题",
                "content": "冲突内容",
                "expectedRevision": "wrong-finalized-rev"
            }),
        )
        .unwrap();
        assert!(bad_save.is_err());
        {
            let inner = state.inner.lock().unwrap();
            let db = &inner.writing_locks.first().unwrap().db;
            let title: String = db
                .query_row("SELECT title FROM blueprints WHERE chapter_number = 1", [], |r| r.get(0))
                .unwrap();
            assert_eq!(title, "原标题");
        }

        let (ok_save, _) = crate::mcp::execute_mcp_tool_sync(
            &state,
            "agent-sec",
            "leekwriter_save_draft",
            &json!({"sessionKey":"test-key","projectId":"proj-sec",
                "chapterNumber": 1,
                "title": "修订标题",
                "expectedBlueprintRevision": plan_rev,
                "content": "基于定稿的修订正文",
                "expectedRevision": fin_rev
            }),
        )
        .unwrap();
        assert!(ok_save.is_ok());

        // 7. Incomplete legacy Electron DB must NOT have user_version stamped to 14
        let legacy_db = rusqlite::Connection::open_in_memory().unwrap();
        legacy_db
            .execute_batch(
                "CREATE TABLE project_core (id TEXT PRIMARY KEY DEFAULT 'main', project_name TEXT DEFAULT '');
                 CREATE TABLE characters (character_id TEXT PRIMARY KEY, name TEXT NOT NULL);
                 PRAGMA user_version = 5;",
            )
            .unwrap();
        crate::db::schema::ensure_schema(&legacy_db).unwrap();
        let legacy_ver: i64 = legacy_db
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(legacy_ver, 5);

        // 8. Legacy Electron app data migration copies config files read-only
        let legacy_home = std::env::temp_dir().join(format!("leekwriter-legacy-{}", Uuid::new_v4()));
        let new_home = std::env::temp_dir().join(format!("leekwriter-new-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&legacy_home).unwrap();
        std::fs::write(legacy_home.join("config.json"), r#"{"theme":"dark"}"#).unwrap();
        std::fs::write(legacy_home.join("recent-projects.json"), r#"[{"name":"Old","path":"/tmp/old","updatedAt":"2026-01-01T00:00:00Z"}]"#).unwrap();
        copy_legacy_app_data_files(&legacy_home, &new_home);
        assert!(new_home.join("config.json").is_file());
        assert!(new_home.join("recent-projects.json").is_file());
        assert!(legacy_home.join("config.json").is_file());

        state.inner.lock().unwrap().writing_locks.clear();
        state.inner.lock().unwrap().open_project = None;
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&ungranted_dir);
        let _ = std::fs::remove_dir_all(&legacy_home);
        let _ = std::fs::remove_dir_all(&new_home);
    }

    #[test]
    fn full_rust_backend_modules_work() {
        use crate::handlers::import_run::{extract_epub_text, handle as handle_import};
        use crate::handlers::review_workflow::handle as handle_review;
        use crate::security::{
            delete_vault_secret_in, load_vault_secret_in, open_secret, save_vault_secret_in,
            seal_secret,
        };

        // 1. Cross-platform authenticated encrypted vault roundtrip & tamper detection
        let vault_dir = std::env::temp_dir().join(format!("leekwriter-vault-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&vault_dir).unwrap();
        assert!(save_vault_secret_in(&vault_dir, "acc_win_01", "super-secret-token"));
        assert_eq!(
            load_vault_secret_in(&vault_dir, "acc_win_01").as_deref(),
            Some("super-secret-token")
        );
        let mut sealed = seal_secret(b"master-key-32-bytes-placeholder!", "acc_win_01", "hello");
        assert_eq!(
            open_secret(b"master-key-32-bytes-placeholder!", "acc_win_01", &sealed).as_deref(),
            Some("hello")
        );
        sealed.mac_hex = "0".repeat(64);
        assert!(open_secret(b"master-key-32-bytes-placeholder!", "acc_win_01", &sealed).is_none());
        delete_vault_secret_in(&vault_dir, "acc_win_01");
        assert!(load_vault_secret_in(&vault_dir, "acc_win_01").is_none());
        let _ = std::fs::remove_dir_all(&vault_dir);

        // 2. Pure-Rust EPUB extraction
        let epub_path = std::env::temp_dir().join(format!("leekwriter-book-{}.epub", Uuid::new_v4()));
        {
            let f = std::fs::File::create(&epub_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("OEBPS/ch01.xhtml", opts).unwrap();
            std::io::Write::write_all(
                &mut zw,
                "<html><body><h1>第一章</h1><p>青霖宗的山门在晨雾中若隐若现。</p></body></html>".as_bytes(),
            )
            .unwrap();
            zw.finish().unwrap();
        }
        let epub_text = extract_epub_text(&epub_path).unwrap();
        assert!(epub_text.contains("青霖宗的山门"));
        let _ = std::fs::remove_file(&epub_path);

        // 3. Import run lifecycle + finalized batch import
        let (dir, conn) = temp_db();
        let prep = handle_import(
            &conn,
            "db:import-run-prepare-inspection",
            &[json!({ "runId": "run-1", "projectPath": dir.to_string_lossy(), "sourceFiles": ["a.epub"] })],
        )
        .unwrap();
        assert_eq!(prep["success"], true);
        let parsed = handle_import(
            &conn,
            "db:import-run-finalize-parsing",
            &[json!({
                "runId": "run-1",
                "chapters": [{ "chapterNumber": 1, "title": "第一章", "content": "开篇正文。" }]
            })],
        )
        .unwrap();
        assert_eq!(parsed["totalChapters"], 1);
        let preview = handle_import(&conn, "db:import-run-author-preview", &[json!("run-1")]).unwrap();
        assert_eq!(preview["chapterCount"], 1);
        let batch = handle_import(
            &conn,
            "db:draft-import-finalized-batch",
            &[json!([{ "chapterNumber": 1, "title": "第一章", "content": "批量导入定稿正文。" }])],
        )
        .unwrap();
        assert_eq!(batch["importedCount"], 1);

        // 4. Review, revision merge, post-process, recovery candidates, LLM call stats
        let d2 = create_draft_record(&conn, 2, "write", "第二章初稿内容。").unwrap();
        let rev_res = handle_review(
            &conn,
            "db:review-create",
            &[json!({
                "baseDraftId": d2,
                "content": "节奏偏慢，建议精简对话。",
                "expectedSource": { "id": d2, "chapterNumber": 2, "version": 1, "status": "draft", "content": "第二章初稿内容。" }
            })],
        )
        .unwrap();
        let review_id = rev_res["id"].as_i64().unwrap();
        let cycle = handle_review(&conn, "db:review-cycle-get", &[json!(review_id)]).unwrap();
        assert_eq!(cycle["revisionStatus"], "review-committed");

        let revision = handle_review(
            &conn,
            "db:revision-create",
            &[json!({ "baseDraftId": d2, "reviewSourceId": review_id, "content": "第二章精修稿。" })],
        )
        .unwrap();
        let revision_id = revision["id"].as_i64().unwrap();
        let merged = handle_review(
            &conn,
            "db:revision-merge",
            &[json!({
                "revisionId": revision_id,
                "targetDraftId": d2,
                "expectedDraftContent": "第二章初稿内容。",
                "mergedContent": "第二章精修稿。"
            })],
        )
        .unwrap();
        assert_eq!(merged["success"], true);
        assert_eq!(merged["receipt"]["status"], "revised");
        assert_eq!(merged["receipt"]["idempotent"], false);

        let run_res = handle_review(
            &conn,
            "db:post-process-create-run",
            &[json!({
                "triggerSourceType": "chapter_finalize",
                "triggerSourceId": "2",
                "sourceLabel": "第2章",
                "steps": [{ "key": "summary", "label": "摘要", "critical": true }]
            })],
        )
        .unwrap();
        assert_eq!(run_res["success"], true);
        let run_id_str = run_res["id"].as_str().unwrap().to_string();
        assert_eq!(
            handle_review(
                &conn,
                "db:post-process-is-all-passed",
                &[json!("chapter_finalize"), json!("2")]
            )
            .unwrap(),
            json!(false)
        );
        handle_review(&conn, "db:post-process-mark-step-ok", &[json!(run_id_str), json!("summary")]).unwrap();
        assert_eq!(
            handle_review(
                &conn,
                "db:post-process-is-all-passed",
                &[json!("chapter_finalize"), json!("2")]
            )
            .unwrap(),
            json!(true)
        );
        assert_eq!(
            handle_review(&conn, "db:post-process-is-all-passed", &[json!(run_id_str)]).unwrap(),
            json!(true)
        );

        handle_review(
            &conn,
            "db:log-llm-call",
            &[json!({ "modelId": "local", "promptTokens": 100, "completionTokens": 50 })],
        )
        .unwrap();
        let stats = handle_review(&conn, "db:get-llm-stats", &[]).unwrap();
        assert_eq!(stats["totalCalls"], 1);
        assert_eq!(stats["totalTokens"], 150);

        // 5. Persistent local vector KB indexing & hybrid search
        let state = AppState::initialize();
        {
            let mut inner = state.inner.lock().unwrap();
            inner.open_project = Some(crate::state::OpenProject {
                project_id: "proj-full".into(),
                lease_id: "lease-full".into(),
                root_path: dir.clone(),
                name: "FullRustBook".into(),
                db: conn,
            });
        }
        let session = json!({
            "projectId": "proj-full", "leaseId": "lease-full", "projectPath": dir
        });
        let kb_in = crate::handlers::knowledge::handle(
            &state,
            "kb:import-text",
            &[json!("青霖宗护山大阵由九座灵脉阵眼维系，一旦灵脉枯竭则阵法崩塌。"), json!("阵法设定.md"), session.clone()],
        )
        .unwrap();
        assert_eq!(kb_in["success"], true);
        let kb_stats = crate::handlers::knowledge::handle(&state, "kb:stats", &[session.clone()]).unwrap();
        assert_eq!(kb_stats["documentCount"], 1);
        assert_eq!(kb_stats["vectorDimension"], crate::handlers::knowledge::LOCAL_VECTOR_DIM);
        let kb_status = crate::handlers::knowledge::handle(&state, "kb:get-vector-rebuild-status", &[session.clone()]).unwrap();
        assert_eq!(kb_status["embeddingConfigured"], true);
        assert_eq!(kb_status["vectorlessCount"], 0);
        let kb_hits = crate::handlers::knowledge::handle(&state, "kb:search", &[json!("灵脉阵眼"), json!(5), session.clone()]).unwrap();
        assert!(!kb_hits.as_array().unwrap().is_empty());

        state.inner.lock().unwrap().open_project = None;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn audit_regression_fixes_work() {
        use crate::handlers::cloud_backup::{is_safe_meta_filename, is_valid_sha256_hex};
        use crate::handlers::db_cast_plot::handle_db as handle_cast_plot;
        use crate::handlers::db_core::upsert_blueprint_one;
        use crate::handlers::import_run::strip_html_tags;
        use crate::handlers::review_workflow::handle as handle_review;
        use crate::security::load_vault_secret_in;
        use crate::state::write_private_json;

        // 1. UTF-8 safe HTML stripping & entity decoding (Chinese inside script/style/comment/attrs)
        let stripped = strip_html_tags(
            "<script>const title = '第一章隐藏脚本';</script>\
             <style>/* 样式注释 */ p { color: red; }</style>\
             <!-- 这是中文注释 -->\
             <p title=\"第一章属性\">你好&amp;世界&#x21;&#33;&lt;ok&gt;</p>",
        );
        assert!(stripped.contains("你好&世界!!<ok>"), "unexpected stripped: {stripped}");
        assert!(!stripped.contains("隐藏脚本"));
        assert!(!stripped.contains("样式注释"));
        assert!(!stripped.contains("中文注释"));
        assert!(!stripped.contains("第一章属性"));
        assert!(!stripped.contains("<p"));

        // 2. Reading missing secret never creates .vault-key
        let empty_vault = std::env::temp_dir().join(format!("leekwriter-empty-vault-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&empty_vault).unwrap();
        assert!(load_vault_secret_in(&empty_vault, "nonexistent").is_none());
        assert!(!empty_vault.join(".vault-key").exists());
        let _ = std::fs::remove_dir_all(&empty_vault);

        // 3. Atomic write_private_json roundtrip & mode 0600 on Unix
        let cfg_dir = std::env::temp_dir().join(format!("leekwriter-cfg-{}", Uuid::new_v4()));
        let cfg_path = cfg_dir.join("secret.json");
        write_private_json(&cfg_path, &json!({ "ok": true })).unwrap();
        assert_eq!(crate::state::read_json_or(&cfg_path, json!({}))["ok"], true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&cfg_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = std::fs::remove_dir_all(&cfg_dir);

        // 4. Cloud backup filename & SHA-256 validators
        assert!(is_safe_meta_filename("backup-2026.meta.json"));
        assert!(!is_safe_meta_filename("../escape.meta.json"));
        assert!(!is_safe_meta_filename("sub/dir.meta.json"));
        assert!(!is_safe_meta_filename("archive.zip"));
        assert!(is_valid_sha256_hex(&"a".repeat(64)));
        assert!(!is_valid_sha256_hex(&"A".repeat(64)));
        assert!(!is_valid_sha256_hex("deadbeef"));

        // 5. Partial blueprint upsert preserves omitted fields
        let (dir, conn) = temp_db();
        upsert_blueprint_one(
            &conn,
            &json!({
                "chapterNumber": 1,
                "title": "初章",
                "purpose": "立住主角人设",
                "keyEvents": "山门遇险",
                "characters": ["林川", "苏晚"],
                "notes": "作者备注"
            }),
        )
        .unwrap();
        upsert_blueprint_one(&conn, &json!({ "chapterNumber": 1, "title": "新标题" })).unwrap();
        let (title, purpose, key_events, chars, notes): (String, String, String, String, String) = conn
            .query_row(
                "SELECT title, purpose, key_events, characters, notes FROM blueprints WHERE chapter_number = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(title, "新标题");
        assert_eq!(purpose, "立住主角人设");
        assert_eq!(key_events, "山门遇险");
        assert!(chars.contains("林川"));
        assert_eq!(notes, "作者备注");

        // 6. expectedSource conflict & revision-merge receipt / target check / idempotency
        let d1 = create_draft_record(&conn, 1, "write", "初始正文。").unwrap();
        let stale_rev = handle_review(
            &conn,
            "db:review-create",
            &[json!({
                "baseDraftId": d1,
                "content": "审校意见",
                "expectedSource": { "id": d1, "chapterNumber": 1, "version": 1, "status": "draft", "content": "过期正文。" }
            })],
        )
        .unwrap();
        assert_eq!(stale_rev["success"], false);
        assert_eq!(stale_rev["errorCode"], "SOURCE_DRAFT_CHANGED");

        let ok_rev = handle_review(
            &conn,
            "db:review-create",
            &[json!({
                "baseDraftId": d1,
                "content": "审校意见",
                "expectedSource": { "id": d1, "chapterNumber": 1, "version": 1, "status": "draft", "content": "初始正文。" }
            })],
        )
        .unwrap();
        let review_id = ok_rev["id"].as_i64().unwrap();

        let stale_revision = handle_review(
            &conn,
            "db:revision-create",
            &[json!({
                "baseDraftId": d1,
                "reviewSourceId": review_id,
                "content": "精修正文。",
                "expectedSource": { "id": d1, "chapterNumber": 1, "version": 1, "status": "draft", "content": "过期正文。" }
            })],
        )
        .unwrap();
        assert_eq!(stale_revision["success"], false);
        assert_eq!(stale_revision["errorCode"], "SOURCE_DRAFT_CHANGED");

        let ok_revision = handle_review(
            &conn,
            "db:revision-create",
            &[json!({
                "baseDraftId": d1,
                "reviewSourceId": review_id,
                "content": "精修正文。",
                "expectedSource": { "id": d1, "chapterNumber": 1, "version": 1, "status": "draft", "content": "初始正文。" }
            })],
        )
        .unwrap();
        let revision_id = ok_revision["id"].as_i64().unwrap();

        let wrong_target = handle_review(
            &conn,
            "db:revision-merge",
            &[json!({
                "revisionId": revision_id,
                "targetDraftId": d1 + 999,
                "mergedContent": "精修正文。"
            })],
        )
        .unwrap();
        assert_eq!(wrong_target["success"], false);
        assert_eq!(wrong_target["error"], "REVISION_TARGET_CHANGED");

        let first_merge = handle_review(
            &conn,
            "db:revision-merge",
            &[json!({
                "revisionId": revision_id,
                "targetDraftId": d1,
                "expectedDraftContent": "初始正文。",
                "mergedContent": "精修正文。"
            })],
        )
        .unwrap();
        assert_eq!(first_merge["success"], true);
        assert_eq!(first_merge["receipt"]["status"], "revised");
        assert_eq!(first_merge["receipt"]["idempotent"], false);
        assert_eq!(first_merge["receipt"]["chapterNumber"], 1);
        assert_eq!(first_merge["receipt"]["reviewCycle"]["disposition"], "not-required");

        let replay_merge = handle_review(
            &conn,
            "db:revision-merge",
            &[json!({
                "revisionId": revision_id,
                "targetDraftId": d1,
                "mergedContent": "精修正文。"
            })],
        )
        .unwrap();
        assert_eq!(replay_merge["success"], true);
        assert_eq!(replay_merge["receipt"]["idempotent"], true);
        assert_eq!(replay_merge["receipt"]["reviewCycle"]["disposition"], "completed");

        // 7. chapter:remove-replaced-* accepts draftId and rejects empty/missing impactId
        let empty_imp = handle_cast_plot(
            &conn,
            &dir,
            "chapter:remove-replaced-knowledge",
            &[json!({ "impactId": "" })],
        )
        .unwrap();
        assert_eq!(empty_imp["success"], false);
        assert_eq!(empty_imp["error"], "IMPACT_ID_REQUIRED");
        let missing_imp = handle_cast_plot(
            &conn,
            &dir,
            "chapter:remove-replaced-manuscripts",
            &[json!({ "impactId": "missing-id" })],
        )
        .unwrap();
        assert_eq!(missing_imp["success"], false);
        assert_eq!(missing_imp["error"], "IMPACT_NOT_FOUND");
        conn.execute(
            "INSERT INTO replaced_chapter_impacts (impact_id, chapter_number, knowledge_cleaned, manuscript_cleaned) VALUES ('imp-1', 1, 0, 0)",
            [],
        )
        .unwrap();
        assert_eq!(
            handle_cast_plot(&conn, &dir, "chapter:remove-replaced-knowledge", &[json!(d1), json!("")])
                .unwrap()["success"],
            true
        );
        assert_eq!(
            handle_cast_plot(&conn, &dir, "chapter:remove-replaced-manuscripts", &[json!(d1), json!("")])
                .unwrap()["success"],
            true
        );
        let (kc, mc): (i64, i64) = conn
            .query_row(
                "SELECT knowledge_cleaned, manuscript_cleaned FROM replaced_chapter_impacts WHERE impact_id = 'imp-1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((kc, mc), (1, 1));

        // 8. kb:save-document-copy fails on missing doc; long single paragraph chunks into >1 chunk
        let state = AppState::initialize();
        {
            let mut inner = state.inner.lock().unwrap();
            inner.open_project = Some(crate::state::OpenProject {
                project_id: "proj-reg".into(),
                lease_id: "lease-reg".into(),
                root_path: dir.clone(),
                name: "RegBook".into(),
                db: conn,
            });
        }
        let session = json!({
            "projectId": "proj-reg", "leaseId": "lease-reg", "projectPath": dir
        });
        let missing_save = crate::handlers::knowledge::handle(
            &state,
            "kb:save-document-copy",
            &[json!("no-such-doc"), json!("内容"), session.clone()],
        )
        .unwrap();
        assert_eq!(missing_save["success"], false);
        assert_eq!(missing_save["error"], "DOCUMENT_NOT_FOUND");

        let long_para = "青霖宗山门之外云海翻涌，九座灵脉阵眼昼夜不停地吞吐天地灵气。".repeat(40);
        let imported = crate::handlers::knowledge::handle(
            &state,
            "kb:import-text",
            &[json!(long_para), json!("长段落测试.md"), session.clone()],
        )
        .unwrap();
        assert_eq!(imported["success"], true);
        let kb_stats = crate::handlers::knowledge::handle(&state, "kb:stats", &[session.clone()]).unwrap();
        assert!(
            kb_stats["totalChunks"].as_i64().unwrap_or(0) > 1,
            "expected >1 chunks, got {kb_stats}"
        );

        state.inner.lock().unwrap().open_project = None;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
