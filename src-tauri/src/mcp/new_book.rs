use super::*;
use crate::handlers::project;
use crate::state::{AppInner, FinalizationAccess};

pub(super) fn definition() -> Value {
    json!({
        "name":"leekwriter_create_book",
        "description":"Use when the author asks to create a NEW book, even with no open project. Prefer MCP over UI automation. Creates Documents/LeekWriter/<name>.leek without replacing any file or switching the author's editor. Returns a private sessionKey. Pass both projectSession.projectId (as projectId) and sessionKey on every subsequent call for this book. Wish writes editable main prose. Check the returned projectSession with read_project, then write the requested content using MCP. Call finish_writing when done.",
        "inputSchema":{"type":"object","additionalProperties":false,"required":["name"],"properties":{
            "name":{"type":"string","minLength":1,"description":"Book title only, no path or extension"},
            "mode":{"type":"string","enum":["wish","collaboration"],"default":"wish"},
            "genre":{"type":"string"}, "targetAudience":{"type":"string"},"writingLanguage":{"type":"string"}
        }}
    })
}

pub(super) fn documents() -> Result<PathBuf, String> {
    directories::UserDirs::new()
        .and_then(|dirs| dirs.document_dir().map(Path::to_path_buf))
        .ok_or_else(|| "DOCUMENTS_UNAVAILABLE".into())
}

pub(super) fn create(
    inner: &mut AppInner,
    writer: &str,
    args: &Value,
    documents: &Path,
) -> Result<(Value, Option<Value>), String> {
    let fields = args.as_object().ok_or("INVALID_BOOK_REQUEST")?;
    if fields.iter().any(|(k, v)| {
        k != "idleMinutes"
            && (!matches!(
                k.as_str(),
                "name" | "mode" | "genre" | "targetAudience" | "writingLanguage"
            ) || !v.is_string())
    }) {
        return Err("INVALID_BOOK_REQUEST".into());
    }
    let raw = args["name"].as_str().ok_or("PROJECT_NAME_INVALID")?;
    if raw.contains(['/', '\\']) {
        return Err("PROJECT_NAME_INVALID".into());
    }
    let name = project::sanitize_project_name(raw.trim().trim_end_matches(".leek"))?;
    let access = match args["mode"].as_str().unwrap_or("wish") {
        "wish" => FinalizationAccess::DraftsOnly,
        "collaboration" => FinalizationAccess::None,
        _ => return Err("INVALID_MODE_REQUEST".into()),
    };
    let idle_minutes = sessions::idle_minutes(args, access)?;
    let parent = documents.join("LeekWriter");
    if !documents.is_absolute() || parent.is_symlink() {
        return Err("PROJECT_DIRECTORY_UNSAFE".into());
    }
    fs::create_dir_all(&parent).map_err(|_| "PROJECT_CREATE_ACCESS_DENIED")?;
    let (root, project_id, db) = project::create_book(&parent, &name, args)?;
    let listed = project::upsert_recent(inner, name.clone(), &root, project_id.clone());
    let now = now_iso();
    let lock = WritingLockState {
        metadata_revision: 0,
        session_key: Uuid::new_v4().to_string(),
        idle_minutes,
        id: Uuid::new_v4().to_string(),
        writer: writer.into(),
        project_id,
        lease_id: Uuid::new_v4().to_string(),
        path: root.to_string_lossy().into_owned(),
        root_path: root,
        book: name.clone(),
        db,
        acknowledged: true,
        ack_tx: None,
        started_at: now.clone(),
        last_activity_at: now,
        finalization_access: access,
    };
    let result = json!({"success":true,"metadataRevision":lock.metadata_revision,"book":name,"listed":listed,"mode":mode::label(access),
        "lockId":lock.id,"sessionKey":lock.session_key,"idleMinutes":idle_minutes,"finalizationAccess":access,
        "projectSession":{"projectId":lock.project_id,"projectPath":lock.path,"leaseId":lock.lease_id}});
    let event = json!({"resource":"writing","lock":lock.to_view_json(),"created":true});
    inner.writing_locks.push(lock);
    AppState::record_activity(
        inner,
        WritingActivity {
            at: Utc::now().timestamp_millis(),
            book: name,
            action: "create_book".into(),
            chapter: None,
            delta: None,
            failed: None,
        },
    );
    Ok((result, Some(event)))
}

#[test]
fn book_from_shelf_is_isolated_and_uses_numbered_drafts() {
    let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let state = AppState::initialize_in(root.join("settings"));
    let docs = root.join("Documents");
    let create_test =
        |args: Value| create(&mut state.inner.lock().unwrap(), "writer", &args, &docs);
    assert!(create_test(json!({"name":"../escape"})).is_err());
    assert!(create_test(json!({"name":"书","path":"elsewhere"})).is_err());
    let (book, _) = create_test(json!({"name":"渡口"})).unwrap();
    assert_eq!(
        book["projectSession"]["projectPath"],
        json!(docs.join("LeekWriter/渡口.leek"))
    );
    assert_eq!(book["finalizationAccess"], "draftsOnly");
    assert!(create_test(json!({"name":"第二本","idleMinutes":0})).is_err());
    let call = |name: &str, mut args: Value| {
        args["projectId"] = book["projectSession"]["projectId"].clone();
        args["sessionKey"] = book["sessionKey"].clone();
        execute_mcp_tool_sync(&state, "writer", &format!("leekwriter_{name}"), &args)
            .unwrap()
            .0
            .map(|r| r.0)
    };
    assert_eq!(call("read_project", json!({})).unwrap()["name"], "渡口");
    assert_eq!(
        call(
            "save_outline",
            json!({"synopsis":"主线","expectedMetadataRevision":0})
        )
        .unwrap()["slot"],
        1
    );
    assert_eq!(
        call(
            "save_blueprint",
            json!({"chapterNumber":1,"title":"渡口","notes":"明灯"})
        )
        .unwrap()["slot"],
        1
    );
    assert_eq!(
        call("save_draft", json!({"chapterNumber":1,"content":"灯火"})).unwrap()["destination"],
        "manuscript"
    );
    let empty = call(
        "read_creative_variants",
        json!({"kind":"draft","scopeKey":"chapter:1"}),
    )
    .unwrap();
    assert!(empty["slots"]
        .as_object()
        .unwrap()
        .values()
        .all(|s| s["content"] == ""));
    call(
        "save_creative_variant",
        json!({"kind":"draft","scopeKey":"chapter:1","slot":1,"content":"灯火"}),
    )
    .unwrap();
    for (kind, scope, first) in [
        ("outline", "book", "主线"),
        ("blueprint", "chapter:1", "明灯"),
        ("draft", "chapter:1", "灯火"),
    ] {
        for n in 2..=6 {
            call(
                "save_creative_variant",
                json!({"kind":kind,"scopeKey":scope,"slot":n,"content":format!("版本{n}")}),
            )
            .unwrap();
        }
        for n in [0, 1, 6, 7] {
            assert!(call(
                "save_creative_variant",
                json!({"kind":kind,"scopeKey":scope,"slot":n,"content":"误写"})
            )
            .is_err());
        }
        let group = call(
            "read_creative_variants",
            json!({"kind":kind,"scopeKey":scope}),
        )
        .unwrap();
        assert_eq!(group["slots"]["1"]["content"], first);
        assert_eq!(group["slots"]["6"]["content"], "版本6");
        assert!(group["finalization"].is_null());
        assert!(call("finalize",json!({"kind":kind,"scopeKey":scope,"slot":6,"lockId":book["lockId"],"expectedRevision":group["slots"]["6"]["revision"]})).is_err());
    }
    let draft = call("read_chapter", json!({"chapterNumber":1})).unwrap();
    assert_eq!(draft["draft"]["status"], "draft");
    call("save_draft",json!({"chapterNumber":1,"content":"新正文","expectedRevision":draft["draft"]["draftRevision"]})).unwrap();
    assert_eq!(
        call("read_chapter", json!({"chapterNumber":1})).unwrap()["draft"]["content"],
        "新正文"
    );
    let added = call("add_chapter", json!({"purpose":"告别","content":"风起"})).unwrap();
    assert_eq!(added["destination"], "manuscript");
    assert_eq!(added["blueprintSlot"], 1);
    // Author skips all planning, then revisits a chapter with a custom title.
    call("save_draft", json!({"chapterNumber":8,"content":"海潮"})).unwrap();
    let direct = call("read_chapter", json!({"chapterNumber":8})).unwrap();
    assert_eq!(direct["blueprint"]["title"], "第8章");
    call(
        "save_draft",
        json!({"chapterNumber":1,"content":"新正文","title":" "}),
    )
    .unwrap();
    assert_eq!(
        call("read_chapter", json!({"chapterNumber":1})).unwrap()["blueprint"]["title"],
        "渡口"
    );
    assert!(call(
        "read_creative_variants",
        json!({"kind":"draft","scopeKey":"book"})
    )
    .is_err());
    let mut candidate =
        json!({"kind":"blueprint","scopeKey":"book","slot":6,"title":"上卷","content":"相遇"});
    let first = call("save_creative_variant", candidate.clone()).unwrap();
    candidate["title"] = json!("错名");
    assert!(call("save_creative_variant", candidate.clone()).is_err());
    candidate.as_object_mut().unwrap().remove("title");
    candidate["content"] = json!("重逢");
    candidate["expectedRevision"] = first["variant"]["revision"].clone();
    let second = call("save_creative_variant", candidate.clone()).unwrap();
    assert_eq!(second["variant"]["title"], "上卷");
    assert!(call("save_creative_variant", candidate).is_err());
    call("finish_writing", json!({})).unwrap();
    assert_eq!(
        create_test(json!({"name":"渡口"})).unwrap_err(),
        "PROJECT_DIRECTORY_EXISTS"
    );
    assert_eq!(fs::read_dir(docs.join("LeekWriter")).unwrap().count(), 1);
    let db = open_existing_project_db(&docs.join("LeekWriter/渡口.leek")).unwrap();
    let stats = crate::handlers::db_core::get_book_variant_word_stats(&db);
    assert_eq!(stats["draftSlotChapterCounts"]["6"], 1);
    assert_eq!(stats["finalizedChapterCount"], 0);
    drop(db);
    fs::remove_dir_all(root).unwrap();
}
