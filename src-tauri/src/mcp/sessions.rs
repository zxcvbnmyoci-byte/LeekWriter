use super::*;
use crate::state::{read_project_id_readonly, same_project_path, AppInner, FinalizationAccess};

pub(super) fn default_minutes(access: FinalizationAccess) -> i64 {
    if access == FinalizationAccess::None {
        10
    } else {
        60
    }
}

pub(super) fn idle_minutes(args: &Value, access: FinalizationAccess) -> Result<i64, String> {
    match args.get("idleMinutes") {
        None => Ok(default_minutes(access)),
        Some(n) => n
            .as_i64()
            .filter(|m| (1..=1440).contains(m))
            .ok_or("INVALID_IDLE_MINUTES".into()),
    }
}

// A single counter protects shared, mutable book data within one handoff.
// Chapter prose, plans and numbered candidates have separate revisions.
pub(super) fn edits_metadata(name: &str) -> bool {
    matches!(
        name,
        "leekwriter_save_outline"
            | "leekwriter_set_image"
            | "leekwriter_save_character"
            | "leekwriter_save_plot_tree"
            | "leekwriter_save_thread"
            | "leekwriter_confirm_thread_event"
    )
}

pub(super) fn register(tools: &mut Vec<Value>) {
    tools.push(json!({
        "name":"leekwriter_list_books","description":"List known shelf books with projectId, projectPath and availability. Does not switch the editor or reveal session keys.",
        "inputSchema":{"type":"object","properties":{},"additionalProperties":false}
    }));
    tools.push(json!({
        "name":"leekwriter_open_book","description":"Resume an existing idle shelf book by projectId from leekwriter_list_books, optionally disambiguate by projectPath. Never retry an author stop. Does not switch the editor. Pass the returned private sessionKey on every call for this book.",
        "inputSchema":{"type":"object","required":["projectId"],"additionalProperties":false,"properties":{
            "projectId":{"type":"string","minLength":1},"projectPath":{"type":"string"},
            "mode":{"type":"string","enum":["collaboration","wish"],"default":"collaboration"}
        }}
    }));
    for tool in tools {
        let name = tool["name"].as_str().unwrap().to_owned();
        let props = &mut tool["inputSchema"]["properties"];
        if matches!(
            name.as_str(),
            "leekwriter_create_book" | "leekwriter_open_book" | "leekwriter_set_mode"
        ) {
            props["idleMinutes"] = json!({"type":"integer","minimum":1,"maximum":1440,
                "description":"Idle timeout in minutes. Default 60 in wish mode, 10 in collaboration."});
        }
        if !matches!(
            name.as_str(),
            "leekwriter_list_books" | "leekwriter_create_book" | "leekwriter_open_book"
        ) {
            props["projectId"] = json!({"type":"string","minLength":1,
                "description":"Always pair sessionKey with the intended book's projectSession.projectId."});
            props["sessionKey"] = json!({"type":"string","minLength":1,
                "description":"Private key from create_book, open_book or set_mode. Always pass for the target book after handoff, including parallel calls and reconnections."});
        }
        if matches!(
            name.as_str(),
            "leekwriter_save_draft" | "leekwriter_save_blueprint"
        ) {
            props["expectedBlueprintRevision"] = json!({"type":"string","minLength":1,
                "description":"Before changing an existing title or plan, read_chapter and pass blueprint.revision. A stale plan cancels the entire save."});
        }
        if is_write_tool(&name)
            || matches!(
                name.as_str(),
                "leekwriter_writing_heartbeat"
                    | "leekwriter_pause_writing"
                    | "leekwriter_finish_writing"
            )
        {
            let schema = &mut tool["inputSchema"];
            if schema.get("required").is_none() {
                schema["required"] = json!([]);
            }
            schema["required"]
                .as_array_mut()
                .unwrap()
                .extend([json!("projectId"), json!("sessionKey")]);
            if edits_metadata(&name) {
                schema["properties"]["expectedMetadataRevision"] = json!({"type":"integer","minimum":0,
                    "description":"Use metadataRevision from read_project or the preceding successful metadata save in this handoff. On conflict reread the book and merge changes."});
                schema["required"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("expectedMetadataRevision"));
            }
        }
    }
}

// A bridge ID is just a transport identity. Explicit session keys are scoped to
// one handoff, including when a client starts a new stdio worker for each call.
pub(super) fn route(inner: &AppInner, writer: &str, args: &Value) -> Result<Option<usize>, String> {
    if let Some(key) = args.get("sessionKey") {
        let i = inner
            .writing_locks
            .iter()
            .position(|l| Some(l.session_key.as_str()) == key.as_str())
            .ok_or("STALE_WRITING_SESSION: Stop this task. Do not retry without the sessionKey.")?;
        if !inner.writing_locks[i].acknowledged {
            return Err("WRITING_LOCK_HANDSHAKE_IN_PROGRESS".into());
        }
        let lock = &inner.writing_locks[i];
        if args.get("projectId").is_none() {
            return Err(
                "PROJECT_ID_REQUIRED: Pair sessionKey with projectSession.projectId.".into(),
            );
        }
        if args["projectId"] != lock.project_id
            || args.get("projectPath").is_some_and(|p| p != &lock.path)
            || args.get("leaseId").is_some_and(|v| v != &lock.lease_id)
        {
            return Err("PROJECT_SESSION_MISMATCH: Stop and verify the book and handoff.".into());
        }
        if args.get("lockId").is_some_and(|v| v != &lock.id) {
            return Err("STALE_WRITING_LOCK".into());
        }
        return Ok(Some(i));
    }
    if inner.writing_locks.iter().any(|l| l.writer == writer) {
        return Err("SESSION_KEY_REQUIRED: Supply this book's projectId and sessionKey. Never guess the target.".into());
    }
    Ok(None)
}

pub(super) fn list(inner: &AppInner) -> Value {
    let books: Vec<_> = inner
        .recent_projects
        .iter()
        .filter_map(|b| {
            let id = b.project_id.as_deref()?;
            let status = if inner.stopped_books.contains(id) {
                "stopped"
            } else if inner
                .writing_locks
                .iter()
                .any(|l| l.project_id == id || same_project_path(&l.root_path, &b.path))
            {
                "writing"
            } else if inner
                .open_project
                .as_ref()
                .is_some_and(|p| p.project_id == id || same_project_path(&p.root_path, &b.path))
            {
                "editor"
            } else {
                "available"
            };
            Some(json!({"book":b.name,"projectId":id,"projectPath":b.path,"status":status}))
        })
        .collect();
    json!({"books":books})
}

pub(super) fn open(
    inner: &mut AppInner,
    writer: &str,
    args: &Value,
) -> Result<(Value, Option<Value>), String> {
    let id = args["projectId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("PROJECT_ID_REQUIRED")?;
    let fields = args.as_object().ok_or("INVALID_BOOK_REQUEST")?;
    if fields.keys().any(|k| {
        !matches!(
            k.as_str(),
            "projectId" | "projectPath" | "mode" | "idleMinutes"
        )
    }) {
        return Err("INVALID_BOOK_REQUEST".into());
    }
    let access = match args.get("mode").map(Value::as_str) {
        None | Some(Some("collaboration")) => FinalizationAccess::None,
        Some(Some("wish")) => FinalizationAccess::DraftsOnly,
        _ => return Err("INVALID_MODE_REQUEST".into()),
    };
    let minutes = idle_minutes(args, access)?;
    if inner.stopped_books.contains(id) {
        return Err("AUTHOR_STOPPED: Wait for the author to reopen this book.".into());
    }
    let mut found = inner.recent_projects.iter().filter(|b| {
        b.project_id.as_deref() == Some(id)
            && args
                .get("projectPath")
                .is_none_or(|p| p.as_str() == Some(b.path.as_str()))
    });
    let book = found.next().ok_or("BOOK_NOT_ON_SHELF")?;
    if found.next().is_some() {
        return Err("AMBIGUOUS_BOOK: Specify projectPath.".into());
    }
    if inner
        .open_project
        .as_ref()
        .is_some_and(|p| p.project_id == id || same_project_path(&p.root_path, &book.path))
    {
        return Err(
            "BOOK_IN_EDITOR: Verify read_project and request a normal handoff with set_mode."
                .into(),
        );
    }
    if inner
        .writing_locks
        .iter()
        .any(|l| l.project_id == id || same_project_path(&l.root_path, &book.path))
    {
        return Err(
            "BOOK_ALREADY_WRITING: Reuse your sessionKey or wait for the current writer.".into(),
        );
    }
    let root = PathBuf::from(&book.path);
    if !root.is_absolute()
        || root.is_symlink()
        || !crate::state::is_book_file(&root)
        || read_project_id_readonly(&root).as_deref() != Some(id)
    {
        return Err("PROJECT_OPEN_RECENT_IDENTITY_CHANGED".into());
    }
    let db = open_existing_project_db(&root)?;
    let verified: String = db
        .query_row(
            "SELECT project_id FROM book_identity WHERE singleton=1",
            [],
            |r| r.get(0),
        )
        .map_err(|_| "PROJECT_ID_MISSING")?;
    if verified != id {
        return Err("PROJECT_OPEN_RECENT_IDENTITY_CHANGED".into());
    }
    let now = now_iso();
    let lock = WritingLockState {
        metadata_revision: 0,
        session_key: Uuid::new_v4().to_string(),
        idle_minutes: minutes,
        id: Uuid::new_v4().to_string(),
        writer: writer.into(),
        project_id: id.into(),
        lease_id: Uuid::new_v4().to_string(),
        path: book.path.clone(),
        root_path: root,
        book: book.name.clone(),
        db,
        acknowledged: true,
        ack_tx: None,
        started_at: now.clone(),
        last_activity_at: now,
        finalization_access: access,
    };
    let result = receipt(&lock);
    let event = json!({"resource":"writing","lock":lock.to_view_json()});
    let title = lock.book.clone();
    inner.writing_locks.push(lock);
    activity(inner, title, "open_book");
    Ok((result, Some(event)))
}

pub(super) fn receipt(l: &WritingLockState) -> Value {
    json!({"ok":true,"metadataRevision":l.metadata_revision,"book":l.book,"lockId":l.id,"sessionKey":l.session_key,"idleMinutes":l.idle_minutes,
        "mode":mode::label(l.finalization_access),"finalizationAccess":l.finalization_access,
        "projectSession":{"projectId":l.project_id,"leaseId":l.lease_id,"projectPath":l.path}})
}

pub(super) fn activity(inner: &mut AppInner, book: String, action: &str) {
    AppState::record_activity(
        inner,
        WritingActivity {
            at: Utc::now().timestamp_millis(),
            book,
            action: action.into(),
            chapter: None,
            delta: None,
            failed: None,
        },
    );
}

pub(super) fn author_stop(inner: &mut AppInner, id: &str) -> bool {
    let Some(i) = inner.writing_locks.iter().position(|l| l.id == id) else {
        return false;
    };
    let lock = inner.writing_locks.remove(i);
    for book in &mut inner.recent_projects {
        if book.project_id.as_ref() == Some(&lock.project_id) {
            book.author_stopped = true;
        }
    }
    inner.stopped_books.insert(lock.project_id);
    // Revocation in this process must work even on a read-only disk.
    let _ = AppState::persist_recent(inner);
    activity(inner, lock.book, "paused");
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_requests_never_follow_the_bridge_to_the_next_book() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let state = AppState::initialize_in(root.join("settings"));
        let create = |name: &str| {
            new_book::create(
                &mut state.inner.lock().unwrap(),
                "bridge",
                &json!({"name":name}),
                &root,
            )
            .unwrap()
            .0
        };
        let call = |name: &str, args: Value| {
            execute_mcp_tool_sync(&state, "bridge", &format!("leekwriter_{name}"), &args)
                .unwrap()
                .0
                .map(|v| v.0)
        };
        let a = create("甲");
        let aid = &a["projectSession"]["projectId"];
        let old = json!({"sessionKey":a["sessionKey"],"projectId":aid});
        call("pause_writing", old.clone()).unwrap();
        let b = create("乙");
        let bid = &b["projectSession"]["projectId"];
        let key = &b["sessionKey"];
        for mut bad in [
            json!({}),
            old,
            json!({"sessionKey":key}),
            json!({"projectId":aid,"sessionKey":key}),
            json!({"projectId":bid,"sessionKey":a["sessionKey"]}),
        ] {
            bad["chapterNumber"] = json!(1);
            bad["content"] = json!("迟到");
            for op in [
                "save_draft",
                "finish_writing",
                "writing_heartbeat",
                "pause_writing",
            ] {
                assert!(call(op, bad.clone()).is_err());
            }
        }
        let target = |name: &str, mut args: Value| {
            args["projectId"] = bid.clone();
            args["sessionKey"] = key.clone();
            call(name, args)
        };
        assert!(target("read_chapter", json!({"chapterNumber":1})).unwrap()["draft"].is_null());
        target("save_blueprint", json!({"chapterNumber":1,"notes":"甲版"})).unwrap();
        let rev = target("read_chapter", json!({"chapterNumber":1})).unwrap()["blueprint"]
            ["revision"]
            .clone();
        assert!(target(
            "save_blueprint",
            json!({"chapterNumber":1,"notes":"未授权覆盖"})
        )
        .is_err());
        target(
            "save_blueprint",
            json!({"chapterNumber":1,"notes":"乙版","expectedBlueprintRevision":rev}),
        )
        .unwrap();
        assert!(target("save_draft",json!({"chapterNumber":1,"content":"正文","blueprint":{"notes":"迟到"},"expectedBlueprintRevision":rev})).is_err());
        let ch = target("read_chapter", json!({"chapterNumber":1})).unwrap();
        assert_eq!(ch["blueprint"]["notes"], "乙版");
        assert!(ch["draft"].is_null());
        let result = target(
            "save_outline",
            json!({"expectedMetadataRevision":0,"premise":"主线"}),
        )
        .unwrap();
        assert_eq!(result["metadataRevision"], 1);
        assert!(target(
            "save_outline",
            json!({"expectedMetadataRevision":0,"premise":"旧版"})
        )
        .is_err());
        let project = target("read_project", json!({})).unwrap();
        assert_eq!(project["core"]["premise"], "主线");
        assert_eq!(project["metadataRevision"], 1);
        target("finish_writing", json!({})).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn independent_sessions_resume_stop_and_expire_per_book() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let state = AppState::initialize_in(root.join("settings"));
        let create = |writer: &str, name: &str, minutes: i64| {
            new_book::create(
                &mut state.inner.lock().unwrap(),
                writer,
                &json!({"name":name,"idleMinutes":minutes}),
                &root,
            )
            .unwrap()
            .0
        };
        let call = |writer: &str, name: &str, args: Value| {
            execute_mcp_tool_sync(&state, writer, &format!("leekwriter_{name}"), &args)
                .unwrap()
                .0
                .map(|v| v.0)
        };
        let a = create("alice", "岛", 60);
        let b = create("alice", "山", 1);
        let c = create("bob", "月", 120);
        let ka = &a["sessionKey"];
        let kb = &b["sessionKey"];
        let kc = &c["sessionKey"];
        let aid = &a["projectSession"]["projectId"];
        let bid = &b["projectSession"]["projectId"];
        assert_ne!(ka, kb);
        let shelf = call("other", "list_books", json!({})).unwrap();
        assert_eq!(shelf["books"].as_array().unwrap().len(), 3);
        assert!(!shelf.to_string().contains("sessionKey"));
        assert!(call("other", "open_book", json!({"projectId":aid})).is_err());
        assert!(call("alice", "finish_writing", json!({})).is_err());
        assert!(call(
            "bob",
            "save_draft",
            json!({"sessionKey":"stale","chapterNumber":1,"content":"错书"})
        )
        .is_err());
        for (k, pid, content) in [
            (ka, aid, "岛"),
            (kb, bid, "山"),
            (kc, &c["projectSession"]["projectId"], "月"),
        ] {
            call("worker","save_draft",json!({"sessionKey":k,"projectId":pid,"chapterNumber":1,"content":content,"blueprint":{"notes":"开篇"}})).unwrap();
            let read = call(
                "second",
                "read_chapter",
                json!({"sessionKey":k,"projectId":pid,"chapterNumber":1}),
            )
            .unwrap();
            assert_eq!(read["draft"]["content"], content);
            assert_eq!(read["blueprint"]["notes"], "开篇");
            let group = call(
                "worker",
                "read_creative_variants",
                json!({"sessionKey":k,"projectId":pid,"kind":"draft","scopeKey":"chapter:1"}),
            )
            .unwrap();
            assert_eq!(group["mainDraftId"], read["draft"]["id"]);
            assert!(group["slots"]
                .as_object()
                .unwrap()
                .values()
                .all(|v| v["content"] == ""));
        }
        let bad = json!({"projectId":aid,"sessionKey":ka,"chapterNumber":2,"title":"不会留下","content":" ","blueprint":{"notes":"应回滚"}});
        assert!(call("worker", "save_draft", bad).is_err());
        let check = call(
            "worker",
            "read_chapter",
            json!({"projectId":aid,"sessionKey":ka,"chapterNumber":2}),
        )
        .unwrap();
        assert!(check["blueprint"].is_null() && check["draft"].is_null());
        {
            let mut inner = state.inner.lock().unwrap();
            assert!(expire_stale_writing_lock_in_memory(
                &mut inner,
                Utc::now() + chrono::Duration::minutes(2)
            ));
            assert_eq!(inner.writing_locks.len(), 2);
            assert!(!author_stop(&mut inner, ""));
            assert!(author_stop(&mut inner, a["lockId"].as_str().unwrap()));
            let restarted = AppState::initialize_in(root.join("settings"));
            assert!(restarted
                .inner
                .lock()
                .unwrap()
                .stopped_books
                .contains(aid.as_str().unwrap()));
        }
        assert!(call(
            "worker",
            "save_draft",
            json!({"projectId":aid,"sessionKey":ka,"chapterNumber":2,"content":"禁止写入"})
        )
        .is_err());
        assert!(call("alice", "open_book", json!({"projectId":aid}))
            .unwrap_err()
            .contains("AUTHOR_STOPPED"));
        assert!(call(
            "alice",
            "open_book",
            json!({"projectId":bid,"projectPath":"/tmp/wrong.leek"})
        )
        .is_err());
        let resumed = call("alice", "open_book", json!({"projectId":bid,"mode":"wish"})).unwrap();
        assert_ne!(kb, &resumed["sessionKey"]);
        assert_eq!(resumed["finalizationAccess"], "draftsOnly");
        assert!(call(
            "alice",
            "read_project",
            json!({"projectId":bid,"sessionKey":kb})
        )
        .is_err());
        assert_eq!(
            call(
                "w",
                "read_chapter",
                json!({"projectId":bid,"sessionKey":resumed["sessionKey"],"chapterNumber":1})
            )
            .unwrap()["draft"]["content"],
            "山"
        );
        assert!(call(
            "worker",
            "pause_writing",
            json!({"projectId":bid,"sessionKey":resumed["sessionKey"]})
        )
        .is_ok());
        assert_eq!(
            call(
                "bob",
                "read_project",
                json!({"projectId":c["projectSession"]["projectId"],"sessionKey":kc})
            )
            .unwrap()["name"],
            "月"
        );
        assert!(call(
            "bob",
            "finish_writing",
            json!({"projectId":c["projectSession"]["projectId"],"sessionKey":kc})
        )
        .is_ok());
        drop(state);
        fs::remove_dir_all(root).unwrap();
    }
}
