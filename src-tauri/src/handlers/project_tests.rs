use std::fs;
use std::io::{Cursor, Write};
use std::path::PathBuf;

use serde_json::{json, Value};
use uuid::Uuid;

use super::{archive, cloud_backup, db_core, project};
use crate::db::{open_existing_project_db, open_project_db_readonly};
use crate::state::{read_project_id_readonly, AppState, GrantKind};

struct Workspace {
    dir: PathBuf,
    state: AppState,
}

impl Workspace {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("leekwriter-test-{}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let state = AppState::initialize_in(dir.join("settings"));
        state.inner.lock().unwrap().insert_grant(
            "parent".into(),
            dir.clone(),
            GrantKind::ReadWriteDir,
        );
        Self { dir, state }
    }

    fn call(&self, channel: &str, args: &[Value]) -> Value {
        project::handle(None, &self.state, channel, args).unwrap()
    }

    fn legacy(&self) -> Value {
        let root = self.dir.join("灯塔");
        let db = crate::db::open_or_init_project_db(&root).unwrap();
        let id = crate::state::ensure_project_id(&root).unwrap();
        db_core::update_project_core_from_json(&db, &json!({"genre":"悬疑","projectName":"灯塔"}))
            .unwrap();
        self.state
            .inner
            .lock()
            .unwrap()
            .insert_grant("old".into(), root, GrantKind::ReadDir);
        let book = self.call("project:open", &[json!({"grantId":"old"}), json!("open")])["project"]
            .clone();
        assert_eq!(book["id"], id);
        json!({"projectId":book["id"],"leaseId":book["sessionLease"],"projectPath":book["path"]})
    }

    fn create(&self) -> Value {
        let created = self.call("project:create", &[json!({
            "name": "灯塔", "parentGrantId": "parent", "genre": "悬疑", "targetAudience": "全龄"
        }), json!("create"), Value::Null]);
        assert_eq!(created["success"], true);
        let opened = self.call(
            "project:open",
            &[created["projectPath"].clone(), json!("open"), Value::Null],
        );
        assert_eq!(opened["success"], true);
        let book = &opened["project"];
        assert_eq!(book["novelConfig"]["genre"], "悬疑");
        json!({"projectId": book["id"], "leaseId": book["sessionLease"], "projectPath": book["path"]})
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if let Ok(mut inner) = self.state.inner.lock() {
            inner.open_project = None;
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn ordinary_directory_and_unrelated_or_newer_databases_are_not_initialized() {
    let w = Workspace::new();
    let session = w.create();
    let failed = w.call("project:open", &[json!({"grantId":"parent"}), json!("bad")]);
    assert_eq!(failed["success"], false);
    assert_eq!(failed["activeProjectPath"], session["projectPath"]);
    assert_eq!(failed["databaseRestored"], true);
    assert!(!w.dir.join(".ai-novel").exists());
    let db = rusqlite::Connection::open(w.dir.join("project.db")).unwrap();
    db.execute_batch("CREATE TABLE unrelated (id INTEGER)")
        .unwrap();
    assert_eq!(
        open_existing_project_db(&w.dir).unwrap_err(),
        "UNRECOGNIZED_SCHEMA"
    );
    db.execute_batch("PRAGMA user_version=999").unwrap();
    assert_eq!(
        open_existing_project_db(&w.dir).unwrap_err(),
        "NEWER_SCHEMA_READ_ONLY"
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM sqlite_master", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn save_reopen_and_reject_old_or_missing_sessions() {
    let w = Workspace::new();
    let s = w.create();
    let patch = json!({"novelConfig":{"narrativePOV":"first_person"}, "characterStates":"出海", "aiSources":{"genre":"生成"}});
    let result = w.call(
        "project:save",
        &[
            s["projectId"].clone(),
            patch,
            s["projectPath"].clone(),
            s.clone(),
        ],
    );
    assert_eq!(result["success"], true);
    let reopened = w.call("project:open", &[s["projectPath"].clone(), json!("reopen")]);
    let book = &reopened["project"];
    assert_eq!(book["novelConfig"]["narrativePOV"], "first_person");
    assert_eq!(book["characterStates"], "出海");
    assert_eq!(book["aiSources"]["genre"], "生成");
    let mut current = s.clone();
    current["leaseId"] = book["sessionLease"].clone();
    for stale in [s.clone(), json!({"projectId":s["projectId"]}), Value::Null] {
        assert!(db_core::handle(
            &w.state,
            "db:close",
            &[s["projectPath"].clone(), stale.clone()]
        )
        .is_err());
        assert!(db_core::handle(
            &w.state,
            "db:project-core-update",
            &[json!({"genre":"错误"}), stale]
        )
        .is_err());
    }
    let core = db_core::handle(&w.state, "db:project-core-get", &[current.clone()]).unwrap();
    assert_eq!(core["genre"], "悬疑");
    let path = w.dir.join("灯塔.leek");
    assert!(path.is_file());
    assert!(!w.dir.join("灯塔").exists());
    open_existing_project_db(&path)
        .unwrap()
        .execute("UPDATE book_identity SET project_id='different'", [])
        .unwrap();
    let denied = w.call(
        "project:delete",
        &[
            json!(path),
            book["id"].clone(),
            book["sessionLease"].clone(),
            current,
        ],
    );
    assert_eq!(denied["success"], false);
    assert!(path.exists());
}

#[test]
fn legacy_import_matches_renderer_contract_and_copies_committed_wal() {
    let w = Workspace::new();
    let s = w.legacy();
    let root = w.dir.join("灯塔");
    w.state
        .inner
        .lock()
        .unwrap()
        .insert_grant("legacy".into(), root.clone(), GrantKind::ReadDir);
    let result = w.call(
        "project:import-legacy-copy",
        &[json!("legacy"), json!("parent")],
    );
    assert_eq!(result["state"], "ready");
    assert_ne!(result["projectId"], s["projectId"]);
    let opened = w.call(
        "project:open",
        &[result["targetRoot"].clone(), json!("open")],
    );
    assert_eq!(opened["project"]["novelConfig"]["genre"], "悬疑");
    assert_eq!(read_project_id_readonly(&root).unwrap(), s["projectId"]);
}

#[test]
fn local_and_cloud_archives_preserve_wal_and_restore_independent_copies() {
    let w = Workspace::new();
    let s = w.legacy();
    let root = w.dir.join("灯塔");
    fs::write(root.join("notes.txt"), "保留附件").unwrap();
    let target = w.dir.join("saved.zip");
    let snapshot = {
        let mut inner = w.state.inner.lock().unwrap();
        inner.insert_grant("zip".into(), target.clone(), GrantKind::WriteFile);
        let open = inner.verified_project(&s).unwrap();
        open.db
            .execute_batch(
                "PRAGMA wal_autocheckpoint=0; UPDATE project_core SET synopsis='写入日志'",
            )
            .unwrap();
        assert!(
            root.join(".ai-novel/project.db-wal")
                .metadata()
                .unwrap()
                .len()
                > 0
        );
        archive::Snapshot::capture(open).unwrap()
    };
    fs::write(&target, "旧备份").unwrap();
    assert_eq!(
        snapshot.export(&root.join("self.zip")).unwrap_err(),
        "PORTABLE_TARGET_INSIDE_SOURCE"
    );
    assert!(!root.join("self.zip").exists());
    let mut stale = json!({"targetArchiveGrantId":"zip","projectSession":s});
    stale["projectSession"]["leaseId"] = json!("wrong");
    assert!(project::handle(None, &w.state, "project:archive-export", &[stale]).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "旧备份");
    let export = w.call(
        "project:archive-export",
        &[json!({"targetArchiveGrantId":"zip","projectSession":s})],
    );
    assert_eq!(
        export["receipt"]["targetSha256"],
        crate::state::sha256_bytes(&fs::read(&target).unwrap())
    );
    let local = w.call(
        "project:archive-restore",
        &[json!({"archiveGrantId":"zip","targetGrantId":"parent"})],
    );
    let cloud = archive::restore_copy(Cursor::new(snapshot.bytes().unwrap()), &w.dir.join("cloud"))
        .unwrap();
    assert_ne!(
        cloud["targetProjectId"],
        local["receipt"]["targetProjectId"]
    );
    for receipt in [&local["receipt"], &cloud] {
        let path = PathBuf::from(receipt["targetProjectRoot"].as_str().unwrap());
        assert_eq!(receipt["originProjectId"], s["projectId"]);
        assert_ne!(receipt["targetProjectId"], s["projectId"]);
        assert_eq!(
            read_project_id_readonly(&path).unwrap(),
            receipt["targetProjectId"]
        );
        let conn = open_project_db_readonly(&path).unwrap();
        let attachment: Vec<u8> = conn
            .query_row(
                "SELECT data FROM legacy_attachments WHERE name='notes.txt'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(attachment, "保留附件".as_bytes());
        assert_eq!(
            db_core::read_project_core_value(&conn).unwrap()["synopsis"],
            "写入日志"
        );
    }
    assert_eq!(read_project_id_readonly(&root).unwrap(), s["projectId"]);
}

#[test]
fn invalid_archives_cannot_replace_existing_files_or_leave_empty_books() {
    let w = Workspace::new();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("notes.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    writer.write_all(b"wrong").unwrap();
    let data = writer.finish().unwrap();
    fs::write(w.dir.join("notes.txt"), "original").unwrap();
    assert_eq!(
        archive::restore_copy(data.clone(), &w.dir).unwrap_err(),
        "PORTABLE_RESTORE_TARGET_EXISTS"
    );
    assert_eq!(
        fs::read_to_string(w.dir.join("notes.txt")).unwrap(),
        "original"
    );
    let dest = w.dir.join("new");
    assert!(archive::restore_copy(data, &dest).is_err());
    assert!(!dest.exists());
}

#[tokio::test]
async fn cloud_backup_requires_consent_and_a_current_lease_before_network_io() {
    let w = Workspace::new();
    let mut session = w.create();
    let call = |req| async {
        cloud_backup::handle(&w.state, "cloud-backup:backup", &[req])
            .await
            .unwrap()
    };
    assert_eq!(
        call(json!({"projectSession": session})).await["errorCode"],
        "CLOUD_BACKUP_DISCLOSURE_CONFIRMATION_REQUIRED"
    );
    session["leaseId"] = json!("stale");
    assert_eq!(
        call(json!({"projectSession": session,"disclosureConfirmed":true})).await["errorCode"],
        "CLOUD_BACKUP_SOURCE_CHANGED"
    );
}

#[test]
fn opening_a_legacy_folder_offers_import_and_preserves_the_source() {
    let w = Workspace::new();
    let legacy = w.dir.join("old");
    fs::create_dir_all(legacy.join(".vela")).unwrap();
    let source = legacy.join(".vela/vela.db");
    let conn = rusqlite::Connection::open(&source).unwrap();
    crate::db::schema::ensure_schema(&conn).unwrap();
    conn.execute("UPDATE project_core SET project_name='旧作品'", [])
        .unwrap();
    drop(conn);
    let original = fs::read(&source).unwrap();
    w.state
        .inner
        .lock()
        .unwrap()
        .insert_grant("old".into(), legacy.clone(), GrantKind::ReadDir);
    let offered = w.call("project:open", &[json!({"grantId":"old"}), json!("open")]);
    assert_eq!(offered["errorCode"], "PROJECT_LEGACY_IMPORT_REQUIRED");
    let result = w.call(
        "project:import-legacy-copy",
        &[
            offered["legacyImportSource"]["grantId"].clone(),
            json!("parent"),
        ],
    );
    assert_eq!(result["state"], "ready");
    let opened = w.call(
        "project:open",
        &[result["targetRoot"].clone(), json!("open")],
    );
    assert_eq!(opened["project"]["name"], "旧作品");
    assert!(!legacy.join(".ai-novel").exists());
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[tokio::test]
async fn cloud_rebind_rejects_a_stale_revision_and_rolls_back_write_failure() {
    let w = Workspace::new();
    let session = w.create();
    let missing_acc_req = json!({"projectSession":session, "localEndpointAccountId":"missing", "cloudBookId":"book", "expectedRevision":Value::Null});
    let missing_res =
        cloud_backup::handle(&w.state, "cloud-backup:confirm-binding", &[missing_acc_req])
            .await
            .unwrap();
    assert_eq!(
        missing_res["errorCode"],
        "CLOUD_BACKUP_CREDENTIAL_UNAVAILABLE"
    );

    w.state.inner.lock().unwrap().cloud_accounts.insert(
        "test".into(),
        crate::state::CloudAccountRecord {
            account_id: "test".into(),
            endpoint: "https://dav.jianguoyun.com/dav/".into(),
            username: "author@example.com".into(),
            secret: "secret".into(),
            persistence: "session-only".into(),
        },
    );
    let bind = async |revision: Value| {
        let req = json!({"projectSession":session, "localEndpointAccountId":"test", "cloudBookId":"book", "expectedRevision":revision});
        cloud_backup::handle(&w.state, "cloud-backup:confirm-binding", &[req])
            .await
            .unwrap()
    };
    assert_eq!(bind(Value::Null).await["binding"]["revision"], 1);
    assert_eq!(
        bind(Value::Null).await["errorCode"],
        "CLOUD_BACKUP_BINDING_CONFLICT"
    );
    let file = w.dir.join("not_a_dir");
    fs::write(&file, "unrelated").unwrap();
    w.state.inner.lock().unwrap().app_data_dir = file;
    assert_eq!(
        bind(json!(1)).await["errorCode"],
        "CLOUD_BACKUP_LOCAL_STATE_NOT_SAVED"
    );
    let view = cloud_backup::handle(&w.state, "cloud-backup:view", &[session])
        .await
        .unwrap();
    assert_eq!(view["binding"]["revision"], 1);
}

#[test]
fn restore_copy_rejects_sqlite_sidecar_entries() {
    let w = Workspace::new();
    let s = w.create();
    let base_bytes = {
        let inner = w.state.inner.lock().unwrap();
        let open = inner.verified_project(&s).unwrap();
        archive::Snapshot::capture(open).unwrap().bytes().unwrap()
    };
    // Repack valid archive adding an untrusted SQLite WAL sidecar.
    let mut reader = zip::ZipArchive::new(Cursor::new(base_bytes)).unwrap();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for i in 0..reader.len() {
        let mut entry = reader.by_index(i).unwrap();
        writer.start_file(entry.name(), opts).unwrap();
        std::io::copy(&mut entry, &mut writer).unwrap();
    }
    writer.start_file(".ai-novel/project.db-wal", opts).unwrap();
    writer.write_all(b"forged-wal-bytes").unwrap();
    let tampered = writer.finish().unwrap();

    let dest = w.dir.join("tampered-restore");
    assert_eq!(
        archive::restore_copy(tampered, &dest).unwrap_err(),
        "PORTABLE_ARCHIVE_INVALID"
    );
    assert!(!dest.exists());
}

#[test]
fn project_create_rejects_dot_and_control_names() {
    let w = Workspace::new();
    for bad in [".", "..", "   ", "bad\0name"] {
        let res = w.call(
            "project:create",
            &[
                json!({ "name": bad, "parentGrantId": "parent" }),
                json!("create"),
                Value::Null,
            ],
        );
        assert_eq!(res["success"], false, "expected failure for {bad:?}");
        assert_eq!(res["error"], "PROJECT_NAME_INVALID", "for {bad:?}");
    }
}

#[tokio::test]
async fn cloud_backup_meta_validation_cancel_and_clear_credential_contract() {
    let valid_sha = "a".repeat(64);
    let good = serde_json::to_vec(&json!({
        "generationId": "gen-1234",
        "archiveSha256": valid_sha,
        "createdAt": "2026-12-30T00:00:00Z"
    }))
    .unwrap();
    assert!(cloud_backup::parse_valid_generation_meta(&good).is_some());
    assert!(cloud_backup::parse_valid_generation_meta(br#"{"error":"not found"}"#).is_none());
    assert!(cloud_backup::parse_valid_generation_meta(
        &serde_json::to_vec(&json!({ "generationId": "../bad", "archiveSha256": valid_sha }))
            .unwrap()
    )
    .is_none());
    assert!(cloud_backup::parse_valid_generation_meta(
        &serde_json::to_vec(&json!({ "generationId": "gen-1", "archiveSha256": "short" })).unwrap()
    )
    .is_none());

    let w = Workspace::new();
    let session = w.create();
    let cancel = cloud_backup::handle(&w.state, "cloud-backup:cancel", &[json!("op-1")])
        .await
        .unwrap();
    assert_eq!(cancel["success"], true);
    assert_eq!(cancel["cancelled"], true);

    w.state.inner.lock().unwrap().cloud_accounts.insert(
        "acc1".into(),
        crate::state::CloudAccountRecord {
            account_id: "acc1".into(),
            endpoint: "https://dav.jianguoyun.com/dav/".into(),
            username: "u".into(),
            secret: "s".into(),
            persistence: "session-only".into(),
        },
    );
    let bound = cloud_backup::handle(
        &w.state,
        "cloud-backup:confirm-binding",
        &[json!({"projectSession":session, "localEndpointAccountId":"acc1", "cloudBookId":"book", "expectedRevision":Value::Null})],
    )
    .await
    .unwrap();
    assert_eq!(bound["success"], true);

    // Simulate persist failure: clear-credential must fail closed and keep account in memory.
    let orig_dir = w.state.inner.lock().unwrap().app_data_dir.clone();
    let blocker = w.dir.join("blocker_file");
    fs::write(&blocker, "x").unwrap();
    w.state.inner.lock().unwrap().app_data_dir = blocker;
    let failed_clear =
        cloud_backup::handle(&w.state, "cloud-backup:clear-credential", &[json!("acc1")])
            .await
            .unwrap();
    assert_eq!(failed_clear["success"], false);
    assert_eq!(
        failed_clear["errorCode"],
        "CLOUD_BACKUP_LOCAL_STATE_NOT_SAVED"
    );
    assert!(w
        .state
        .inner
        .lock()
        .unwrap()
        .cloud_accounts
        .contains_key("acc1"));

    // Restore writable dir: clear-credential succeeds and reports affectedBindings.
    w.state.inner.lock().unwrap().app_data_dir = orig_dir;
    let ok_clear =
        cloud_backup::handle(&w.state, "cloud-backup:clear-credential", &[json!("acc1")])
            .await
            .unwrap();
    assert_eq!(ok_clear["success"], true);
    assert_eq!(ok_clear["state"], "unconfigured");
    assert_eq!(ok_clear["affectedBindings"], 1);
    assert!(!w
        .state
        .inner
        .lock()
        .unwrap()
        .cloud_accounts
        .contains_key("acc1"));
}

#[cfg(unix)]
#[test]
fn legacy_import_supports_readonly_directory_without_wal() {
    use std::os::unix::fs::PermissionsExt;
    let w = Workspace::new();
    let legacy = w.dir.join("ro-old");
    fs::create_dir_all(legacy.join(".vela")).unwrap();
    let source = legacy.join(".vela/vela.db");
    {
        let conn = rusqlite::Connection::open(&source).unwrap();
        crate::db::schema::ensure_schema(&conn).unwrap();
        conn.execute("UPDATE project_core SET project_name='只读旧作'", [])
            .unwrap();
    }
    fs::set_permissions(&source, fs::Permissions::from_mode(0o444)).unwrap();
    fs::set_permissions(legacy.join(".vela"), fs::Permissions::from_mode(0o555)).unwrap();
    fs::set_permissions(&legacy, fs::Permissions::from_mode(0o555)).unwrap();

    w.state
        .inner
        .lock()
        .unwrap()
        .insert_grant("ro".into(), legacy.clone(), GrantKind::ReadDir);
    let result = w.call(
        "project:import-legacy-copy",
        &[json!("ro"), json!("parent")],
    );

    // Restore permissions before asserting so Workspace::drop can always clean up.
    let _ = fs::set_permissions(&legacy, fs::Permissions::from_mode(0o755));
    let _ = fs::set_permissions(legacy.join(".vela"), fs::Permissions::from_mode(0o755));
    let _ = fs::set_permissions(&source, fs::Permissions::from_mode(0o644));

    assert_eq!(result["state"], "ready", "unexpected result: {result}");
    let opened = w.call(
        "project:open",
        &[result["targetRoot"].clone(), json!("open")],
    );
    assert_eq!(opened["project"]["name"], "只读旧作");
}

#[test]
fn chapter_frontier_uses_finalized_only_and_reports_duplicates() {
    let w = Workspace::new();
    let session = w.create();
    let sequence = || {
        db_core::handle(
            &w.state,
            "db:draft-authority-sequence",
            &[session["projectPath"].clone(), session.clone()],
        )
        .unwrap()
    };
    let db = open_existing_project_db(std::path::Path::new(
        session["projectPath"].as_str().unwrap(),
    ))
    .unwrap();
    db_core::upsert_blueprint_one(&db, &json!({"chapterNumber":52,"title":"待写"})).unwrap();
    db_core::create_draft_record(&db, 8, "write", "未定稿").unwrap();
    assert_eq!(sequence()["nextChapterNumber"], 1);
    for n in [1, 3, 3] {
        let id = db_core::create_draft_record(&db, n, "write", "已定稿").unwrap();
        db.execute("UPDATE drafts_all SET status='finalized' WHERE id=?1", [id])
            .unwrap();
        if n == 1 {
            assert_eq!(sequence()["nextChapterNumber"], 2);
        }
    }
    let bad = sequence();
    assert_eq!(bad["status"], "invalid");
    assert_eq!(bad["duplicateChapterNumbers"], json!([3]));
    assert_eq!(
        bad["gaps"],
        json!([{"from":2,"to":2,"cause":"unexplained"}])
    );
    assert!(bad.get("nextChapterNumber").is_none());
}

#[test]
fn single_book_roundtrip_with_agent_context_and_images() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let w = Workspace::new();
    let s = w.create();
    let root = PathBuf::from(s["projectPath"].as_str().unwrap());
    let agent = |name: &str, args: Value| {
        crate::mcp::execute_mcp_tool_sync(&w.state, "writer", name, &with_test_session(&w, args))
            .and_then(|(r, _)| r.map(|(v, _)| v))
    };
    assert!(agent("leekwriter_set_image", json!({}))
        .unwrap_err()
        .contains("LOCK_REQUIRED"));
    let db = open_existing_project_db(&root).unwrap();
    let did = db_core::create_draft_record(&db, 1, "write", "玉佩在她手里").unwrap();
    db.execute(
        "UPDATE drafts_all SET status='finalized' WHERE id=?1",
        [did],
    )
    .unwrap();
    db_core::create_draft_record(&db, 2, "write", "不能混入前文").unwrap();
    db_core::handle(
        &w.state,
        "db:creative-variant-finalize",
        &[
            json!({"kind":"outline","scopeKey":"book","content":"寻回玉佩"}),
            s.clone(),
        ],
    )
    .unwrap();
    db_core::handle(
        &w.state,
        "db:creative-variant-finalize",
        &[
            json!({"kind":"blueprint","scopeKey":"chapter:2","content":"小河渡江"}),
            s.clone(),
        ],
    )
    .unwrap();
    db_core::handle(
        &w.state,
        "db:book-extra-save",
        &[json!("volumeTitles"), json!({"1":"雨夜"}), s.clone()],
    )
    .unwrap();
    w.state.inner.lock().unwrap().writing_locks.push(crate::state::WritingLockState {
                metadata_revision: 0,
                session_key: "test-key".into(), idle_minutes: 10,
        id: "lock".into(),
        writer: "writer".into(),
        project_id: s["projectId"].as_str().unwrap().into(),
        lease_id: s["leaseId"].as_str().unwrap().into(),
        root_path: root.clone(),
        path: root.to_string_lossy().to_string(),
        book: "灯塔".into(),
        started_at: crate::state::now_iso(),
        last_activity_at: crate::state::now_iso(),
        finalization_access: Default::default(),
        acknowledged: true,
        ack_tx: None,
        db,
    });
    agent("leekwriter_save_outline",json!({"premise":"找人","worldbuilding":"江城","lengthPreset":"script","wordsPerChapter":700})).unwrap();
    agent("leekwriter_save_character", json!({"name":"阿远"})).unwrap();
    let person=agent("leekwriter_save_character",json!({"name":"小河","appearance":"红衣","relationships":[{"target":"阿远","relation":"师兄"}],"currentState":{"location":"江城","updatedAtChapter":1}})).unwrap();
    agent(
        "leekwriter_save_character",
        json!({"name":"小河","currentState":{"mentalState":"想家"}}),
    )
    .unwrap();
    assert!(agent(
        "leekwriter_save_character",
        json!({"name":"小河","relationships":[{"target":"无此人","relation":"友人"}]})
    )
    .is_err());
    agent(
        "leekwriter_save_thread",
        json!({"title":"失物","targetStartChapter":1,"targetEndChapter":2}),
    )
    .unwrap();
    agent(
        "leekwriter_save_plot_tree",
        json!({"snapshot":{"tracks":[{"title":"渡江","startChapter":1,"endChapter":2}]}}),
    )
    .unwrap();
    agent(
        "leekwriter_add_reference",
        json!({"title":"县志","content":"玉佩是江城的信物"}),
    )
    .unwrap();
    let mut png = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(16, 10)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    for (kind, dims) in [("cover", (800, 1200)), ("avatar", (320, 320))] {
        let saved=agent("leekwriter_set_image",json!({"kind":kind,"base64":STANDARD.encode(png.get_ref()),"characterId":person["characterId"]})).unwrap();
        assert_eq!(saved["width"], dims.0);
        assert_eq!(saved["height"], dims.1);
    }
    assert!(agent(
        "leekwriter_set_image",
        json!({"kind":"cover","base64":"AAAA"})
    )
    .is_err());
    agent("leekwriter_finish_writing", json!({})).unwrap();
    let backup =
        archive::Snapshot::capture(w.state.inner.lock().unwrap().verified_project(&s).unwrap())
            .unwrap()
            .bytes()
            .unwrap();
    let receipt = archive::restore_copy(Cursor::new(backup), &w.dir.join("还原")).unwrap();
    let restored = PathBuf::from(receipt["targetProjectRoot"].as_str().unwrap());
    assert!(restored.is_file());
    assert_ne!(receipt["targetProjectId"], s["projectId"]);
    let moved = w.dir.join("换位置.leek");
    fs::copy(&root, &moved).unwrap();
    w.state
        .inner
        .lock()
        .unwrap()
        .insert_grant("file".into(), moved, GrantKind::BookFile);
    let opened = w.call(
        "project:open",
        &[json!({"grantId":"file"}), json!("reopen")],
    );
    assert_eq!(opened["project"]["novelConfig"]["wordsPerChapter"], 700);
    assert_eq!(opened["project"]["novelConfig"]["totalChapters"], 60);
    assert_eq!(opened["project"]["bookExtras"]["volumeTitles"]["1"], "雨夜");
    let ctx = agent(
        "leekwriter_read_writing_context",
        json!({"chapterNumber":2,"query":"玉佩"}),
    )
    .unwrap();
    assert_eq!(ctx["setup"]["premise"], "找人");
    assert_eq!(ctx["planning"]["approvedOutline"], "寻回玉佩");
    assert_eq!(ctx["planning"]["approvedChapterPlan"], "小河渡江");
    assert_eq!(ctx["planning"]["plotTracks"][0]["title"], "渡江");
    assert_eq!(ctx["characters"][0]["appearance"], "红衣");
    assert_eq!(ctx["characters"][0]["relationships"][0]["relation"], "师兄");
    assert_eq!(ctx["characters"][0]["currentState"]["location"], "江城");
    assert_eq!(ctx["characters"][0]["currentState"]["mentalState"], "想家");
    assert_eq!(ctx["foreshadowing"][0]["due"], true);
    assert_eq!(ctx["hits"][0]["fileName"], "县志");
    assert_eq!(ctx["finalizedHistory"][0]["ending"], "玉佩在她手里");
    assert!(!ctx.to_string().contains("不能混入前文"));
    let db = open_project_db_readonly(&restored).unwrap();
    for (kind, w, h) in [("cover", 800, 1200), ("avatar", 320, 320)] {
        let img: Vec<u8> = db
            .query_row("SELECT jpeg FROM book_images WHERE kind=?1", [kind], |r| {
                r.get(0)
            })
            .unwrap();
        let decoded = image::load_from_memory(&img).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (w, h));
    }
    assert!(
        super::db_cast_plot::handle_db(&db, &restored, "character-avatar:commit", &[]).is_err()
    );
    assert!(!w.dir.join("灯塔.leek-wal").exists());
    assert!(!w.dir.join("灯塔.leek-shm").exists());
    assert!(!w.dir.join("灯塔.leek-journal").exists());
}

#[test]
fn virtual_files_are_inside_the_book_and_cannot_overwrite_it() {
    let w = Workspace::new();
    let s = w.create();
    let inner = w.state.inner.lock().unwrap();
    let open = inner.verified_project(&s).unwrap();
    let call = |channel: &str, args: &[Value]| super::book_files::handle(open, channel, args);
    assert!(call("fs:write-file", &[s["projectPath"].clone(), json!("bad")]).is_err());
    assert!(call("fs:write-file", &[json!("../outside.txt"), json!("bad")]).is_err());
    assert!(call(
        "fs:write-file",
        &[json!(".ai-novel/avatars/a.jpg"), json!("bad")]
    )
    .is_err());
    call(
        "fs:write-json",
        &[json!("prompts/plan.json"), json!({"name":"test"})],
    )
    .unwrap();
    assert_eq!(
        call("fs:read-json", &[json!("prompts/plan.json")]).unwrap()["data"]["name"],
        "test"
    );
    assert_eq!(
        call("fs:list-dir", &[json!("prompts")]).unwrap()[0]["name"],
        "plan.json"
    );
    assert!(!w.dir.join("prompts").exists());
}

fn with_test_session(w: &Workspace, mut args: Value) -> Value {
    if let Some(lock) = w.state.inner.lock().unwrap().writing_locks.first() {
        args["projectId"] = json!(lock.project_id);
        args["sessionKey"] = json!(lock.session_key);
        if args.get("mode").is_none() { args["expectedMetadataRevision"] = json!(lock.metadata_revision); }
    }
    args
}

mod agent_finalization {
    use super::*;
    use crate::state::{now_iso, FinalizationAccess, WritingLockState};

    fn locked(access: FinalizationAccess) -> Workspace {
        let w = Workspace::new();
        let s = w.create();
        let path = PathBuf::from(s["projectPath"].as_str().unwrap());
        w.state.inner.lock().unwrap().writing_locks.push(WritingLockState {
                metadata_revision: 0,
                session_key: "test-key".into(), idle_minutes: 10,
            id: "handoff".into(),
            writer: "agent".into(),
            project_id: s["projectId"].as_str().unwrap().into(),
            lease_id: s["leaseId"].as_str().unwrap().into(),
            book: "灯塔".into(),
            root_path: path.clone(),
            path: path.to_string_lossy().to_string(),
            started_at: now_iso(),
            last_activity_at: now_iso(),
            acknowledged: true,
            ack_tx: None,
            finalization_access: access,
            db: open_existing_project_db(&path).unwrap(),
        });
        w
    }
    fn call(w: &Workspace, name: &str, args: Value) -> Result<Value, String> {
        crate::mcp::execute_mcp_tool_sync(&w.state, "agent", &format!("leekwriter_{name}"), &with_test_session(w, args))
            .and_then(|(r, _)| r.map(|(v, _)| v))
    }
    fn candidate(w: &Workspace, kind: &str, scope: &str, text: &str) -> Value {
        let before = call(w, "read_creative_variants", json!({"kind":kind,"scopeKey":scope})).unwrap();
        let a = json!({"kind":kind,"scopeKey":scope,"slot":2,"title":"候选","content":text,
            "expectedRevision":before["slots"]["2"]["revision"]});
        let saved = call(w, "save_creative_variant", a.clone()).unwrap();
        let group = call(w, "read_creative_variants", a).unwrap();
        assert_eq!(
            group["slots"]["2"]["revision"],
            saved["variant"]["revision"]
        );
        json!({"kind":kind,"scopeKey":scope,"slot":2,"expectedRevision":saved["variant"]["revision"],"lockId":"handoff"})
    }

    #[test]
    fn audit190_no_accidental_erase_and_optional_planning() {
        let w = locked(FinalizationAccess::New);
        let first = call(&w,"save_draft",json!({"chapterNumber":1,"content":"正文必须保留"})).unwrap();
        for invalid in [json!({"chapterNumber":1}),json!({"content":"覆盖"}),json!({"chapterNumber":0,"content":"错章"}),
            json!({"chapterNumber":1,"content":"没有核对版本"})] {
            assert!(call(&w,"save_draft",invalid).is_err());
        }
        let current = call(&w,"read_chapter",json!({"chapterNumber":1})).unwrap();
        assert_eq!(current["draft"]["content"], "正文必须保留");
        call(&w,"finalize",json!({"kind":"draft","scopeKey":"chapter:1","lockId":"handoff","expectedRevision":first["draftRevision"]})).unwrap();
        call(&w,"save_draft",json!({"chapterNumber":5,"content":"跳章续写"})).unwrap();
        let c=call(&w,"read_writing_context",json!({})).unwrap();
        assert_eq!(c["chapterNumber"],6);
        assert_eq!(c["workingHistory"][0]["ending"],"跳章续写");
        assert_eq!(c["finalizedHistory"][0]["ending"],"正文必须保留");
        let earlier=call(&w,"read_writing_context",json!({"chapterNumber":4})).unwrap();
        assert!(!earlier.to_string().contains("跳章续写"));
    }

    #[test]
    fn audit190_foreshadowing_requires_current_evidence_and_honors_schedule() {
        let w=locked(FinalizationAccess::Replace);
        let saved=call(&w,"save_thread",json!({"title":"失踪的钥匙","targetStartChapter":2,"targetEndChapter":9,"authorIntent":"第九章才揭晓"})).unwrap();
        let plan=&saved["threads"][0]["id"];
        let d=call(&w,"save_draft",json!({"chapterNumber":2,"content":"钥匙落入井中。"})).unwrap();
        let event=json!({"planId":plan,"draftId":d["draftId"],"type":"planted","evidence":"钥匙落入井中"});
        assert!(call(&w,"confirm_thread_event",event.clone()).is_err());
        call(&w,"finalize",json!({"kind":"draft","scopeKey":"chapter:2","lockId":"handoff","expectedRevision":d["draftRevision"]})).unwrap();
        let mut false_event=event.clone();
        false_event["evidence"]=json!("钥匙已被捡起");
        assert!(call(&w,"confirm_thread_event",false_event).is_err());
        call(&w,"confirm_thread_event",event.clone()).unwrap();
        call(&w,"confirm_thread_event",event.clone()).unwrap();
        let saved=call(&w,"save_thread",json!({"id":plan,"title":"井底的钥匙"})).unwrap();
        assert_eq!(saved["threads"][0]["targetEndChapter"],9);
        assert_eq!(saved["threads"][0]["authorIntent"],"第九章才揭晓");
        assert!(call(&w,"save_thread",json!({"id":999,"title":"不存在"})).is_err());
        w.state.inner.lock().unwrap().writing_locks.first().unwrap().db.execute(
            "INSERT INTO narrative_thread_assignments(plan_id,chapter_number,kind,note) VALUES(?1,3,'advance','井旁脚印')",
            [plan.as_i64().unwrap()]).unwrap();
        let c=call(&w,"read_writing_context",json!({"chapterNumber":3})).unwrap();
        assert_eq!(c["foreshadowing"][0]["assignment"]["note"],"井旁脚印");
        assert_eq!(c["foreshadowing"][0]["status"],"planted");
        let mut replacement=candidate(&w,"draft","chapter:2","井口已经封住。");
        replacement["expectedFinalRevision"]=d["draftRevision"].clone();
        call(&w,"finalize",replacement).unwrap();
        let plot=call(&w,"read_plot",json!({})).unwrap();
        assert_eq!(plot["narrativeThreads"][0]["status"],"planned");
        assert!(call(&w,"confirm_thread_event",event).is_err());
    }

    #[test]
    fn audit190_plot_tree_safe_to_display_and_invalid_writes_keep_previous_tree() {
        let w=locked(FinalizationAccess::None);
        let args=json!({"snapshot":{"tracks":[{"title":"回家","startChapter":1,"endChapter":3},
            {"title":"旧事","startChapter":1,"endChapter":3,"events":[{"chapterNumber":2,"summary":"线索"}]}]}});
        call(&w,"save_plot_tree",args).unwrap();
        let original=call(&w,"read_plot",json!({})).unwrap();
        let tracks=&original["snapshot"]["tracks"];
        assert_eq!(tracks[0]["events"],json!([]));
        assert_eq!(tracks[1]["events"][0]["sources"],json!([]));
        assert_eq!(tracks[1]["events"][0]["status"],"planned");
        assert_eq!(original["sourceRevision"],original["snapshot"]["sourceRevision"]);
        for bad in [json!({}),json!({"snapshot":{"tracks":[null]}}),json!({"snapshot":{"tracks":[{"title":"X","events":42}]}})] {
            assert!(call(&w,"save_plot_tree",bad).is_err());
        }
        assert_eq!(call(&w,"read_plot",json!({})).unwrap()["snapshot"],original["snapshot"]);
    }

    #[test]
    fn audit190_long_series_and_aliases() {
        let w=locked(FinalizationAccess::None);
        let author = call(&w,"save_character",json!({"name":"沈青","currentState":{"updatedAtChapter":223,"location":"未来城"}})).unwrap();
        {
            let state=w.state.inner.lock().unwrap();
            let db=&state.writing_locks.first().unwrap().db;
            db.execute("INSERT INTO character_aliases(character_id,name,source_key,valid_from) VALUES(?1,'阿竹','manual',1)",[author["characterId"].as_str().unwrap()]).unwrap();
            for ch in 1..=220 {
                db_core::upsert_blueprint_one(db,&json!({"chapterNumber":ch,"title":format!("第{ch}章")})).unwrap();
            }
            db_core::update_project_core_from_json(db,&json!({"worldSetting":"渡口"})).unwrap();
        }
        call(&w,"save_outline",json!({"worldSetting":"渡口封冻","writingStyle":"冷峻"})).unwrap();
        let core=call(&w,"read_project",json!({})).unwrap()["core"].clone();
        assert_eq!(core["aiSources"]["worldSetting"]["kind"],"expanded");
        assert_eq!(core["aiSources"]["writingStyle"]["kind"],"filled");
        call(&w,"save_draft",json!({"chapterNumber":207,"content":"阿竹仍在渡口。"})).unwrap();
        assert_eq!(call(&w,"read_project",json!({})).unwrap()["nextChapterNumber"],208);
        let ch=call(&w,"read_chapter_codex",json!({"chapterNumber":207})).unwrap();
        assert_eq!(ch["entries"][0]["name"],"沈青");
        assert_eq!(ch["entries"][0]["laterStateOmitted"],true);
        assert!(!ch.to_string().contains("未来城"));
        assert_eq!(call(&w,"read_chapter_codex",json!({"chapterNumber":208})).unwrap()["matchedCount"],0);
        call(&w,"add_reference",json!({"title":"禁渡令","content":"每月初三例外。"})).unwrap();
        let c=call(&w,"read_writing_context",json!({"chapterNumber":208,"query":"禁渡令"})).unwrap();
        assert_eq!(c["hits"][0]["fileName"],"禁渡令");
        assert_eq!(c["planning"]["blueprint"]["title"],"第208章");
        assert_eq!(c["characters"][0]["laterStateOmitted"],true);
    }

    #[test]
    fn switch_modes_in_chat_without_a_desktop_grant() {
        use crate::mcp::mode::Request;
        let w = locked(FinalizationAccess::None);
        let lease = w
            .state
            .inner
            .lock()
            .unwrap()
            .writing_locks.first()
            .unwrap()
            .lease_id
            .clone();
        let change = |writer: &str, args: Value| {
            let args = if writer == "agent" { with_test_session(&w, args) } else { args };
            Request::parse(&args)?.switch(&mut w.state.inner.lock().unwrap(), writer)
        };
        let wish = json!({"mode":"wish","leaseId":lease});
        assert!(change("other", wish.clone()).is_err());
        assert!(change("agent", json!({"mode":"wish","leaseId":"wrong"})).is_err());
        assert!(change(
            "agent",
            json!({"mode":"collaboration","leaseId":lease,"allowReplace":true})
        )
        .is_err());
        assert!(change("agent", json!({"mode":"unknown","leaseId":lease})).is_err());
        let result = change("agent", wish.clone()).unwrap().unwrap();
        assert_eq!(result["finalizationAccess"], "draftsOnly");
        let req = candidate(&w, "outline", "book", "星光");
        assert!(call(&w, "finalize", req.clone()).unwrap_err().contains("PERMISSION"));
        let result = change("agent", json!({"mode":"wish","leaseId":lease,"allowFinalize":true})).unwrap().unwrap();
        assert_eq!(result["finalizationAccess"], "new");
        call(&w, "finalize", req.clone()).unwrap();
        assert!(call(&w, "finalize", req)
            .unwrap_err()
            .contains("REPLACEMENT"));
        let replace = change(
            "agent",
            json!({"mode":"wish","leaseId":lease,"allowFinalize":true,"allowReplace":true}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(replace["finalizationAccess"], "replace");
        let collab = change("agent", json!({"mode":"collaboration","leaseId":lease}))
            .unwrap()
            .unwrap();
        assert_eq!(collab["finalizationAccess"], "none");
        let req = candidate(&w, "blueprint", "chapter:1", "起航");
        assert!(call(&w, "finalize", req)
            .unwrap_err()
            .contains("PERMISSION"));
        change("agent", json!({"mode":"discussion","leaseId":lease})).unwrap();
        assert!(w.state.inner.lock().unwrap().writing_locks.is_empty());
        assert!(call(
            &w,
            "save_draft",
            json!({"chapterNumber":1,"content":"拒绝写入"})
        )
        .unwrap_err()
        .contains("LOCK_REQUIRED"));
        assert!(change("agent", wish).unwrap().is_none());
    }

    #[test]
    fn permission_is_bound_to_one_book_and_handoff() {
        let w = locked(FinalizationAccess::None);
        let mut req = candidate(&w, "outline", "book", "逆流");
        req["finalizationAccess"] = json!("replace");
        assert_eq!(
            call(&w, "finalize", req.clone()).unwrap_err(),
            "FINALIZATION_PERMISSION_REQUIRED"
        );
        let other =
            crate::mcp::execute_mcp_tool_sync(&w.state, "other", "leekwriter_finalize", &req)
                .unwrap()
                .0;
        assert!(other.unwrap_err().contains("LOCK_REQUIRED"));
        call(&w, "pause_writing", json!({})).unwrap();
        assert!(call(&w, "finalize", req)
            .unwrap_err()
            .contains("LOCK_REQUIRED"));
    }

    #[test]
    fn finalize_all_stages_and_read_back_after_release() {
        let w = locked(FinalizationAccess::New);
        for (kind, scope, content) in [
            ("outline", "book", "逆流"),
            ("blueprint", "book", "登岸"),
            ("blueprint", "chapter:1", "出海"),
        ] {
            let req = candidate(&w, kind, scope, content);
            assert_eq!(call(&w, "finalize", req.clone()).unwrap()["success"], true);
            assert!(call(&w, "finalize", req.clone())
                .unwrap_err()
                .contains("REPLACEMENT"));
            assert_eq!(
                call(&w, "read_creative_variants", req).unwrap()["finalization"]["content"],
                content
            );
        }
        let ch = call(&w, "read_chapter", json!({"chapterNumber":1})).unwrap();
        assert_eq!(ch["blueprint"]["notes"], "出海");
        assert_eq!(
            ch["writingContext"]["planning"]["approvedChapterPlan"],
            "出海"
        );
        let d = call(
            &w,
            "save_draft",
            json!({"chapterNumber":1,"content":"她出海了。"}),
        )
        .unwrap();
        let req = json!({"lockId":"handoff","kind":"draft","scopeKey":"chapter:1","expectedRevision":d["draftRevision"]});
        let result = call(&w, "finalize", req).unwrap();
        assert_eq!(result["draftId"], d["draftId"]);
        let second = candidate(&w, "draft", "chapter:2", "已经靠岸。");
        call(&w, "finalize", second).unwrap();
        call(&w, "finish_writing", json!({})).unwrap();
        let ctx = call(&w, "read_writing_context", json!({})).unwrap();
        assert_eq!(ctx["chapterNumber"], 3);
        assert_eq!(ctx["planning"]["approvedOutline"], "逆流");
        assert_eq!(ctx["planning"]["approvedBookPlan"], "登岸");
        assert_eq!(ctx["finalizedHistory"][1]["ending"], "她出海了。");
        let inner = w.state.inner.lock().unwrap();
        let db = &inner.open_project.as_ref().unwrap().db;
        assert_eq!(
            db_core::get_book_variant_word_stats(db)["finalizedChapterCount"],
            2
        );
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM finalization_outbox WHERE publication_status='published'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            2
        );
    }

    #[test]
    fn reject_wrong_scope_empty_or_changed_source_and_roll_back_failed_commit() {
        let w = locked(FinalizationAccess::New);
        let mut req = json!({"kind":"blueprint","scopeKey":"chapter:1","lockId":"handoff","slot":2,"expectedRevision":"empty"});
        assert!(call(&w, "finalize", req.clone())
            .unwrap_err()
            .contains("EMPTY"));
        req["scopeKey"] = json!("chapter:01");
        assert!(call(&w, "finalize", req).unwrap_err().contains("SCOPE"));
        let stale = candidate(&w, "draft", "chapter:1", "旧稿");
        let mut req = candidate(&w, "draft", "chapter:1", "新稿");
        assert!(call(&w, "finalize", stale)
            .unwrap_err()
            .contains("CONFLICT"));
        req["lockId"] = json!("old");
        assert!(call(&w, "finalize", req.clone())
            .unwrap_err()
            .contains("STALE"));
        req["lockId"] = json!("handoff");
        w.state.inner.lock().unwrap().writing_locks.first().unwrap().db.execute_batch(
            "CREATE TRIGGER fail_snapshot BEFORE INSERT ON creative_variant_finalizations BEGIN SELECT RAISE(ABORT,'snapshot failed'); END;"
        ).unwrap();
        assert!(call(&w, "finalize", req)
            .unwrap_err()
            .contains("snapshot failed"));
        let retained = call(&w, "read_chapter", json!({"chapterNumber":1})).unwrap();
        assert_eq!(retained["draft"]["status"],"draft");
        assert_eq!(retained["draft"]["content"],"新稿");
    }

    #[test]
    fn replacing_final_needs_exact_baseline_and_keeps_original() {
        let w = locked(FinalizationAccess::Replace);
        let req = candidate(&w, "draft", "chapter:4", "旧终稿");
        call(&w, "finalize", req).unwrap();
        let args = json!({"chapterNumber":4});
        let old = call(&w, "read_chapter", args.clone()).unwrap()["draft"].clone();
        let saved = call(
            &w,
            "save_draft",
            json!({"chapterNumber":4,"expectedRevision":old["draftRevision"],"content":"修订稿"}),
        )
        .unwrap();
        let current = call(&w, "read_chapter", args.clone()).unwrap();
        assert_eq!(
            current["workingDraft"]["draftRevision"],
            saved["draftRevision"]
        );
        let mut revise = json!({"kind":"draft","scopeKey":"chapter:4","lockId":"handoff","expectedRevision":saved["draftRevision"]});
        assert!(call(&w, "finalize", revise.clone())
            .unwrap_err()
            .contains("BASE_CONFLICT"));
        revise["expectedFinalRevision"] = old["draftRevision"].clone();
        call(&w, "finalize", revise).unwrap();
        let read = call(&w, "read_chapter", args).unwrap();
        assert_eq!(read["draft"]["content"], "修订稿");
        assert_eq!(read["draft"]["status"], "finalized");
        assert!(read["workingDraft"].is_null());
        let inner = w.state.inner.lock().unwrap();
        let db = &inner.open_project.as_ref().unwrap().db;
        assert_eq!(
            db.query_row(
                "SELECT content_snapshot FROM finalization_outbox WHERE draft_id=?1",
                [old["id"].as_i64().unwrap()],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "旧终稿"
        );
    }

    #[test]
    fn v184_audit_regressions_fixed() {
        // 1. character-proposal:approve with non-empty entries must not nest SQLite transactions.
        let w = Workspace::new();
        let s = w.create();
        let root = PathBuf::from(s["projectPath"].as_str().unwrap());
        {
            let inner = w.state.inner.lock().unwrap();
            let open = inner.verified_project(&s).unwrap();
            let staged = crate::handlers::db_cast_plot::handle_db(
                &open.db,
                &open.root_path,
                "character-proposal:stage",
                &[json!({ "proposalId": "prop-1", "chapterNumber": 1 })],
            )
            .unwrap();
            assert_eq!(staged["success"], true);
            let approved = crate::handlers::db_cast_plot::handle_db(
                &open.db,
                &open.root_path,
                "character-proposal:approve",
                &[json!({
                    "proposalId": "prop-1",
                    "entries": [{ "name": "沈青", "role": "supporting", "appearance": "青衫" }]
                })],
            )
            .unwrap();
            assert_eq!(approved["success"], true);
            assert_eq!(approved["status"], "approved");
            let count: i64 = open
                .db
                .query_row("SELECT COUNT(*) FROM characters WHERE name='沈青'", [], |r| r.get(0))
                .unwrap();
            assert_eq!(count, 1);

            // 2. UI finalization demotes previous finalized draft to 'superseded' (not 'draft'),
            // so Agent read_chapter never sees an old superseded version as workingDraft.
            let v1 = db_core::create_draft_record(&open.db, 1, "write", "第一章旧定稿").unwrap();
            let fin1 = crate::handlers::db_cast_plot::commit_finalization(&open.db, &json!({ "draftId": v1 })).unwrap();
            assert_eq!(fin1["committed"], true);
            let v2 = db_core::create_draft_record(&open.db, 1, "write", "第一章新定稿").unwrap();
            let fin2 = crate::handlers::db_cast_plot::commit_finalization(&open.db, &json!({ "draftId": v2 })).unwrap();
            assert_eq!(fin2["committed"], true);
            let v1_status: String = open
                .db
                .query_row("SELECT status FROM drafts_all WHERE id=?1", [v1], |r| r.get(0))
                .unwrap();
            assert_eq!(v1_status, "superseded");
        }
        let read_ch1 = crate::mcp::execute_mcp_tool_sync(
            &w.state,
            "reader",
            "leekwriter_read_chapter",
            &with_test_session(&w, json!({ "chapterNumber": 1 })),
        )
        .unwrap()
        .0
        .unwrap()
        .0;
        assert_eq!(read_ch1["draft"]["content"], "第一章新定稿");
        assert!(read_ch1["workingDraft"].is_null());

        // 3. Finalizing a candidate slot supersedes any unmerged editable working draft in that chapter.
        let w2 = locked(FinalizationAccess::New);
        call(&w2, "save_draft", json!({ "chapterNumber": 2, "content": "未定稿工作稿" })).unwrap();
        let slot_req = candidate(&w2, "draft", "chapter:2", "候选槽二正文");
        call(&w2, "finalize", slot_req).unwrap();
        let read_ch2 = call(&w2, "read_chapter", json!({ "chapterNumber": 2 })).unwrap();
        assert_eq!(read_ch2["draft"]["content"], "候选槽二正文");
        assert_eq!(read_ch2["draft"]["status"], "finalized");
        assert!(read_ch2["workingDraft"].is_null());

        // 4. Failed MCP tools must return Ok((Err(_), expired_before)) and log failed activity.
        let before_count = w2.state.inner.lock().unwrap().writing_activity.len();
        let (img_res, _) = crate::mcp::execute_mcp_tool_sync(
            &w2.state,
            "agent",
            "leekwriter_set_image",
            &with_test_session(&w2, json!({ "kind": "cover", "base64": "not-valid-image" })),
        )
        .unwrap();
        assert!(img_res.is_err());
        let (ref_res, _) = crate::mcp::execute_mcp_tool_sync(
            &w2.state,
            "agent",
            "leekwriter_add_reference",
            &with_test_session(&w2, json!({ "title": "", "content": "" })),
        )
        .unwrap();
        assert!(ref_res.is_err());
        let inner = w2.state.inner.lock().unwrap();
        assert_eq!(inner.writing_activity.len(), before_count + 2);
        assert_eq!(inner.writing_activity[0].action, "leekwriter_add_reference");
        assert_eq!(inner.writing_activity[0].failed, Some(true));
        assert_eq!(inner.writing_activity[1].action, "leekwriter_set_image");
        assert_eq!(inner.writing_activity[1].failed, Some(true));
        drop(inner);

        // 5. book_files rejects reserved internal paths; open_or_init_project_db handles brand-new .leek path.
        {
            let inner = w.state.inner.lock().unwrap();
            let open = inner.verified_project(&s).unwrap();
            assert!(crate::handlers::book_files::handle(open, "fs:write-file", &[json!(".ai-novel/project.db"), json!("x")]).is_err());
            assert!(crate::handlers::book_files::handle(open, "fs:write-file", &[json!(".ai-novel/project.id"), json!("x")]).is_err());
        }
        let brand_new_leek = w.dir.join("brand-new.leek");
        assert!(!brand_new_leek.exists());
        let conn = crate::db::open_or_init_project_db(&brand_new_leek).unwrap();
        drop(conn);
        assert!(brand_new_leek.is_file());
        assert!(!brand_new_leek.is_dir());

        // 6. restore_copy rejects an existing <dest>.leek target immediately before extraction.
        let mut bad_zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        bad_zip.start_file("dummy.txt", zip::write::SimpleFileOptions::default()).unwrap();
        bad_zip.write_all(b"hi").unwrap();
        let data = bad_zip.finish().unwrap();
        let collide = w.dir.join("brand-new");
        assert_eq!(
            archive::restore_copy(data, &collide).unwrap_err(),
            "PORTABLE_RESTORE_TARGET_EXISTS"
        );
        assert!(root.is_file());
    }
}

#[test]
fn manuscript_import_preserves_intro_and_source_numbers_atomically() {
    let w = Workspace::new();
    let s = w.create();
    let import = |n: i64| {
        db_core::handle(
            &w.state,
            "db:manual-chapters-create",
            &[
                json!({"initialImport":true,"introduction":"书名\n\n简介","chapters":[
                    {"chapterNumber":3,"title":"起航","content":""},
                    {"chapterNumber":n,"title":"归来","content":"风停"}
                ]}),
                s.clone(),
            ],
        )
    };
    assert!(import(3).is_err());
    assert_eq!(
        db_core::handle(&w.state, "db:can-import-text", &[s.clone()]).unwrap(),
        true
    );
    assert_eq!(import(7).unwrap()["firstChapter"], 3);
    assert_eq!(import(7).unwrap()["error"], "BOOK_ALREADY_STARTED");
    let path = &s["projectPath"];
    let reopened = w.call("project:open", &[path.clone(), json!("reopen")]);
    assert_eq!(
        reopened["project"]["bookExtras"]["introduction"]["content"],
        "书名\n\n简介"
    );
    let db = open_existing_project_db(std::path::Path::new(path.as_str().unwrap())).unwrap();
    let rows = db_core::build_export_snapshot(&db, Some("txt")).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["chapterNumber"], 3);
    assert_eq!(rows[0]["content"], "");
    assert_eq!(rows[1]["chapterNumber"], 7);
    assert_eq!(rows[1]["title"], "归来");
    let read = |name: &str, args: Value| crate::mcp::execute_mcp_tool_sync(&w.state,"reader",name,&args).unwrap().0.unwrap().0;
    let progress=read("leekwriter_read_project",json!({}));
    assert_eq!(progress["chapterCount"],2);
    assert_eq!(progress["nextChapterNumber"],8);
    assert_eq!(progress["hasIntroduction"],true);
    assert!(progress.get("introduction").is_none());
    assert_eq!(read("leekwriter_read_project",json!({"includeIntroduction":true}))["introduction"],"书名\n\n简介");
    let ctx=read("leekwriter_read_writing_context",json!({}));
    assert_eq!(ctx["chapterNumber"],8);
    assert_eq!(ctx["workingHistory"][0]["ending"],"风停");
    assert_eq!(ctx["finalizedHistory"],json!([]));
}

#[test]
fn v192_audit_fixes_work() {
    let w = Workspace::new();
    let s = w.create();
    let root = PathBuf::from(s["projectPath"].as_str().unwrap());
    let db = open_existing_project_db(&root).unwrap();
    w.state.inner.lock().unwrap().writing_locks.push(crate::state::WritingLockState {
                metadata_revision: 0,
                session_key: "test-key".into(), idle_minutes: 10,
        id: "lock".into(),
        writer: "writer".into(),
        project_id: s["projectId"].as_str().unwrap().into(),
        lease_id: s["leaseId"].as_str().unwrap().into(),
        root_path: root.clone(),
        path: root.to_string_lossy().to_string(),
        book: "灯塔".into(),
        started_at: crate::state::now_iso(),
        last_activity_at: crate::state::now_iso(),
        finalization_access: Default::default(),
        acknowledged: true,
        ack_tx: None,
        db,
    });
    let exec = |agent: &str, name: &str, args: Value| {
        let args = if agent == "writer" { with_test_session(&w, args) } else { args };
        crate::mcp::execute_mcp_tool_sync(&w.state, agent, name, &args).and_then(|(r, _)| r)
    };

    // 1. Verify creative variant refresh resource matches kind.
    let (_, ev_outline) = exec(
        "writer",
        "leekwriter_save_creative_variant",
        json!({ "kind": "outline", "scopeKey": "book", "slot": 1, "content": "主线大纲方案一" }),
    )
    .unwrap();
    assert_eq!(ev_outline.unwrap()["resource"], "outline");

    let (_, ev_bp) = exec(
        "writer",
        "leekwriter_save_creative_variant",
        json!({ "kind": "blueprint", "scopeKey": "chapter:1", "slot": 1, "content": "第一章细纲方案一" }),
    )
    .unwrap();
    assert_eq!(ev_bp.unwrap()["resource"], "blueprints");

    let (_, ev_draft) = exec(
        "writer",
        "leekwriter_save_creative_variant",
        json!({ "kind": "draft", "scopeKey": "chapter:1", "slot": 1, "content": "第一章草稿方案一" }),
    )
    .unwrap();
    assert_eq!(ev_draft.unwrap()["resource"], "drafts");

    // 2. Thread validation: rejects bad ranges/types cleanly, allows free-form valid types.
    assert_eq!(
        exec("writer", "leekwriter_save_thread", json!({ "title": "玉佩", "targetStartChapter": 0 })).unwrap_err(),
        "INVALID_CHAPTER_RANGE"
    );
    assert_eq!(
        exec("writer", "leekwriter_save_thread", json!({ "title": "玉佩", "targetStartChapter": 10, "targetEndChapter": 5 })).unwrap_err(),
        "INVALID_CHAPTER_RANGE"
    );
    assert_eq!(
        exec("writer", "leekwriter_save_thread", json!({ "title": "玉佩", "type": 123 })).unwrap_err(),
        "INVALID_THREAD_TYPE"
    );
    let (created, _) = exec(
        "writer",
        "leekwriter_save_thread",
        json!({ "title": "玉佩", "type": "主线", "targetStartChapter": 2, "targetEndChapter": 8 }),
    )
    .unwrap();
    let plan_id = created["threads"][0]["id"].as_i64().unwrap();
    assert_eq!(created["threads"][0]["type"], "主线");
    assert_eq!(
        exec("writer", "leekwriter_save_thread", json!({ "id": plan_id, "title": "玉佩", "targetStartChapter": 9 })).unwrap_err(),
        "INVALID_CHAPTER_RANGE"
    );

    // 3. Open view validation.
    assert_eq!(
        exec("writer", "leekwriter_open_view", json!({ "view": "unknown-page" })).unwrap_err(),
        "INVALID_VIEW"
    );
    assert_eq!(
        exec("writer", "leekwriter_open_view", json!({ "view": "chapter" })).unwrap_err(),
        "INVALID_CHAPTER_NUMBER"
    );
    let (opened, ev_view) = exec("writer", "leekwriter_open_view", json!({ "view": "nutstore" }))
        .unwrap();
    assert_eq!(opened["view"], "nutstore");
    assert_eq!(ev_view.unwrap()["view"], "nutstore");

    // 4. Book extra size limit & blank introduction handling.
    let huge = "x".repeat(1024 * 1024 + 16);
    assert_eq!(
        db_core::handle(&w.state, "db:book-extra-save", &[json!("introduction"), json!({ "content": huge }), s.clone()]).unwrap_err(),
        "BOOK_EXTRA_TOO_LARGE"
    );
    db_core::handle(&w.state, "db:book-extra-save", &[json!("introduction"), json!({ "content": "   \n\t  " }), s.clone()]).unwrap();
    let (proj, _) = exec("reader", "leekwriter_read_project", json!({ "editor":true, "includeIntroduction": true }))
        .unwrap();
    assert_eq!(proj["hasIntroduction"], false);
    assert!(proj["introduction"].is_null());
}

#[test]
fn v1123_review_fixes_work() {
    let w = Workspace::new();
    let s = w.create();
    let root = PathBuf::from(s["projectPath"].as_str().unwrap());
    let project_id = s["projectId"].as_str().unwrap().to_string();

    // 1. Acquire a wish-mode writing lock and close the editor book (simulating handoff).
    let db = open_existing_project_db(&root).unwrap();
    let session_key = "sk-v1123-test".to_string();
    let lock_id = "lock-v1123-test".to_string();
    {
        let mut inner = w.state.inner.lock().unwrap();
        inner.open_project = None;
        inner.writing_locks.push(crate::state::WritingLockState {
            session_key: session_key.clone(),
            metadata_revision: 0,
            idle_minutes: 60,
            id: lock_id.clone(),
            writer: "writer".into(),
            project_id: project_id.clone(),
            lease_id: s["leaseId"].as_str().unwrap().into(),
            root_path: root.clone(),
            path: root.to_string_lossy().to_string(),
            book: "灯塔".into(),
            started_at: crate::state::now_iso(),
            last_activity_at: crate::state::now_iso(),
            finalization_access: crate::state::FinalizationAccess::New,
            acknowledged: true,
            ack_tx: None,
            db,
        });
    }
    let exec = |agent: &str, name: &str, mut args: Value| {
        if let Some(m) = args.as_object_mut() {
            m.entry("projectId").or_insert(json!(project_id));
            m.entry("sessionKey").or_insert(json!(session_key));
        }
        crate::mcp::execute_mcp_tool_sync(&w.state, agent, name, &args).and_then(|(r, _)| r)
    };

    // 2. leekwriter_open_view: library views work with open_project == None & omit projectSession,
    // while book views fail explicitly with BOOK_NOT_OPEN_IN_EDITOR instead of silently returning ok.
    let (lib_view, lib_evt) = crate::mcp::execute_mcp_tool_sync(
        &w.state,
        "reader",
        "leekwriter_open_view",
        &json!({ "view": "library" }),
    )
    .and_then(|(r, _)| r)
    .unwrap();
    assert_eq!(lib_view["view"], "library");
    let lib_evt = lib_evt.unwrap();
    assert_eq!(lib_evt["view"], "library");
    assert!(lib_evt.get("projectSession").is_none());

    let book_view_err = exec(
        "writer",
        "leekwriter_open_view",
        json!({ "view": "chapter", "chapterNumber": 1 }),
    )
    .unwrap_err();
    assert!(book_view_err.contains("BOOK_NOT_OPEN_IN_EDITOR"));

    // 3. Wish-mode manuscript marker follows reopen_chapter and clears when finalizing from a candidate slot.
    let (saved, _) = exec(
        "writer",
        "leekwriter_save_draft",
        json!({ "chapterNumber": 1, "content": "第一章许愿正文。" }),
    )
    .unwrap();
    let draft_id = saved["draftId"].as_i64().unwrap();
    let draft_rev = saved["draftRevision"].as_str().unwrap().to_string();

    exec(
        "writer",
        "leekwriter_finalize",
        json!({
            "lockId": lock_id,
            "kind": "draft",
            "scopeKey": "chapter:1",
            "expectedRevision": draft_rev
        }),
    )
    .unwrap();

    // Release lock, reopen chapter via db_cast_plot::reopen_chapter, verify mainDraftId follows new_id.
    w.state.inner.lock().unwrap().writing_locks.clear();
    let reopened = {
        let conn = open_existing_project_db(&root).unwrap();
        let res = crate::handlers::db_cast_plot::reopen_chapter(&conn, &json!({ "chapterNumber": 1 })).unwrap();
        let new_id = res["draftId"].as_i64().unwrap();
        assert_ne!(new_id, draft_id);
        let group = db_core::get_creative_variant_group(&conn, "draft", "chapter:1");
        assert_eq!(group["mainDraftId"], new_id);
        new_id
    };
    assert!(reopened > 0);
}

#[test]
fn v1124_review_fixes_work() {
    let w = Workspace::new();
    let s = w.create();
    let root = PathBuf::from(s["projectPath"].as_str().unwrap());
    let conn = open_existing_project_db(&root).unwrap();

    // 1. Finalizing outline/book syncs project_core.synopsis and feeds overview + legacy fallback.
    db_core::finalize_variant(
        &conn,
        &json!({
            "kind": "outline",
            "scopeKey": "book",
            "sourceSlot": 1,
            "title": "大纲定稿",
            "content": "林尘在旧港灯塔醒来，卷入潮汐阴谋。"
        }),
    )
    .unwrap();
    let core = db_core::read_project_core_value(&conn).unwrap();
    assert_eq!(core["synopsis"], "林尘在旧港灯塔醒来，卷入潮汐阴谋。");

    // Legacy fallback when project_core.synopsis was empty prior to v1.12.4
    conn.execute("UPDATE project_core SET synopsis = '' WHERE id = 'main'", [])
        .unwrap();
    let fallback_core = db_core::read_project_core_value(&conn).unwrap();
    assert_eq!(fallback_core["synopsis"], "林尘在旧港灯塔醒来，卷入潮汐阴谋。");
    let overview = w.call("project:overview-current", &[s.clone()]);
    let arch_stage = overview["stages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|st| st["id"] == "architecture")
        .unwrap();
    assert_eq!(arch_stage["count"], 1);
    assert_eq!(arch_stage["status"], "in-progress");
    conn.execute(
        "UPDATE project_core SET synopsis = '林尘在旧港灯塔醒来，卷入潮汐阴谋。' WHERE id = 'main'",
        [],
    )
    .unwrap();

    // 2. Global search & replace covers creative_variant_finalizations, threads, aliases, relations,
    //    guards empty character name, and classifies blueprint variants properly.
    db_core::upsert_blueprint_one(
        &conn,
        &json!({ "chapterNumber": 1, "title": "林尘初入灯塔", "notes": "林尘推开铁门" }),
    )
    .unwrap();
    db_core::save_creative_variant_slot(&conn, "blueprint", "chapter:1", 1, "细纲1", "林尘发现暗格")
        .unwrap();
    db_core::finalize_variant(
        &conn,
        &json!({
            "kind": "blueprint",
            "scopeKey": "chapter:1",
            "sourceSlot": 1,
            "title": "细纲定稿",
            "content": "林尘发现暗格"
        }),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO narrative_thread_plans (title, type, target_start_chapter, target_end_chapter, author_intent)
         VALUES ('林尘身世', 'secret', 1, 10, '林尘并非凡人')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO characters (character_id, name, role, notes) VALUES ('c1', '林尘', 'protagonist', '主角林尘')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO characters (character_id, name, role, notes) VALUES ('c2', '周明', 'supporting', '同伴')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO character_aliases (character_id, name, source_key, valid_from) VALUES ('c1', '林尘小名', 'manual', 1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO character_relationships (relationship_id, source_character_id, target_character_id, relation, source_display_snapshot, target_display_snapshot)
         VALUES ('r1', 'c1', 'c2', '林尘的师弟', '林尘', '周明')",
        [],
    )
    .unwrap();
    let fin_draft_id = db_core::create_draft_record(&conn, 1, "write", "林尘站在甲板上。").unwrap();
    crate::handlers::db_cast_plot::commit_finalization_in_transaction(
        &conn,
        &json!({ "draftId": fin_draft_id }),
    )
    .unwrap();
    db_core::finalize_variant(
        &conn,
        &json!({
            "kind": "draft",
            "scopeKey": "chapter:1",
            "sourceSlot": 1,
            "title": "正文定稿",
            "content": "林尘站在甲板上。"
        }),
    )
    .unwrap();

    let all_scope = json!({
        "prose": true,
        "includeFinalized": true,
        "outlineAndBlueprints": true,
        "draftVariants": true,
        "characters": true
    });
    let search_res = crate::handlers::global_search::run_global_search(
        &conn,
        &json!({ "query": "林尘", "isRegex": false, "caseSensitive": false, "scope": all_scope }),
    )
    .unwrap();
    let items = search_res["results"].as_array().unwrap();
    assert!(items.iter().any(|r| r["id"] == "outline:synopsis"));
    assert!(items.iter().any(|r| r["id"] == "variant-final:blueprint:chapter:1" && r["kind"] == "blueprint" && r["chapterNumber"] == 1));
    assert!(items.iter().any(|r| r["id"] == "variant:blueprint:chapter:1:1" && r["kind"] == "blueprint" && r["chapterNumber"] == 1));
    assert!(items.iter().any(|r| r["id"].as_str().unwrap_or("").starts_with("thread:")));
    assert!(items.iter().any(|r| r["id"].as_str().unwrap_or("").starts_with("character-alias:c1:")));
    assert!(items.iter().any(|r| r["id"] == "character-rel:r1"));

    // Full-book rename updates all finalizations, threads, aliases, relations, and emits all touchedResources
    let replace_res = crate::handlers::global_search::run_global_replace(
        &conn,
        &json!({
            "query": "林尘",
            "replacement": "顾沉",
            "isRegex": false,
            "caseSensitive": false,
            "scope": all_scope
        }),
    )
    .unwrap();
    assert_eq!(replace_res["success"], true);
    let touched: Vec<&str> = replace_res["touchedResources"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    for expected in ["blueprints", "characterCards", "drafts", "plot", "setup"] {
        assert!(touched.contains(&expected), "missing touchedResource {expected} in {touched:?}");
    }
    let fin_outline: String = conn
        .query_row(
            "SELECT content FROM creative_variant_finalizations WHERE kind = 'outline' AND scope_key = 'book'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(fin_outline.contains("顾沉") && !fin_outline.contains("林尘"));
    let fin_bp: String = conn
        .query_row(
            "SELECT content FROM creative_variant_finalizations WHERE kind = 'blueprint' AND scope_key = 'chapter:1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(fin_bp, "顾沉发现暗格");
    let fin_draft_snap: String = conn
        .query_row(
            "SELECT content FROM creative_variant_finalizations WHERE kind = 'draft' AND scope_key = 'chapter:1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(fin_draft_snap, "顾沉站在甲板上。");
    let renamed_alias: String = conn
        .query_row("SELECT name FROM character_aliases WHERE character_id = 'c1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(renamed_alias, "顾沉小名");
    let renamed_rel: String = conn
        .query_row("SELECT relation FROM character_relationships WHERE relationship_id = 'r1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(renamed_rel, "顾沉的师弟");
    let renamed_thread: String = conn
        .query_row("SELECT title FROM narrative_thread_plans LIMIT 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(renamed_thread, "顾沉身世");

    // Guard against wiping character name to empty string
    crate::handlers::global_search::run_global_replace(
        &conn,
        &json!({
            "query": "顾沉",
            "replacement": "",
            "isRegex": false,
            "caseSensitive": false,
            "scope": { "prose": false, "includeFinalized": false, "outlineAndBlueprints": false, "draftVariants": false, "characters": true }
        }),
    )
    .unwrap();
    let guarded_name: String = conn
        .query_row("SELECT name FROM characters WHERE character_id = 'c1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(guarded_name, "顾沉");

    // 3. db:blueprint-delete & db:blueprint-clear-all clean blueprint creative_variants & finalizations,
    //    while preserving book outline finalization.
    db_core::save_creative_variant_slot(&conn, "blueprint", "chapter:2", 1, "细纲1", "第二章细纲")
        .unwrap();
    db_core::finalize_variant(
        &conn,
        &json!({ "kind": "blueprint", "scopeKey": "chapter:2", "sourceSlot": 1, "title": "定稿", "content": "第二章细纲" }),
    )
    .unwrap();
    drop(conn);

    db_core::handle(&w.state, "db:blueprint-delete", &[json!(1), s.clone()]).unwrap();
    {
        let c = open_existing_project_db(&root).unwrap();
        let ch1_vars: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM creative_variants WHERE kind = 'blueprint' AND scope_key = 'chapter:1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let ch1_fin: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM creative_variant_finalizations WHERE kind = 'blueprint' AND scope_key = 'chapter:1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ch1_vars, 0);
        assert_eq!(ch1_fin, 0);
    }

    db_core::handle(&w.state, "db:blueprint-clear-all", &[s.clone()]).unwrap();
    {
        let c = open_existing_project_db(&root).unwrap();
        let bp_vars: i64 = c
            .query_row("SELECT COUNT(*) FROM creative_variants WHERE kind = 'blueprint'", [], |r| r.get(0))
            .unwrap();
        let bp_fins: i64 = c
            .query_row("SELECT COUNT(*) FROM creative_variant_finalizations WHERE kind = 'blueprint'", [], |r| r.get(0))
            .unwrap();
        let outline_fins: i64 = c
            .query_row("SELECT COUNT(*) FROM creative_variant_finalizations WHERE kind = 'outline'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(bp_vars, 0);
        assert_eq!(bp_fins, 0);
        assert_eq!(outline_fins, 1);

        // 4. delete_finalized_chapter & db:draft-delete clean manuscript:chapter:{N} pointer in book_extras
        c.execute(
            "INSERT OR REPLACE INTO book_extras (key, data) VALUES ('manuscript:chapter:1', ?1)",
            [fin_draft_id.to_string()],
        )
        .unwrap();
        let del_fin = crate::handlers::db_cast_plot::delete_finalized_chapter(
            &c,
            &json!({ "draftId": fin_draft_id }),
        )
        .unwrap();
        assert_eq!(del_fin["success"], true);
        let ptr_after_fin_del: i64 = c
            .query_row("SELECT COUNT(*) FROM book_extras WHERE key = 'manuscript:chapter:1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ptr_after_fin_del, 0);

        let working_id = db_core::create_draft_record(&c, 2, "write", "第二章草稿").unwrap();
        c.execute(
            "INSERT OR REPLACE INTO book_extras (key, data) VALUES ('manuscript:chapter:2', ?1)",
            [working_id.to_string()],
        )
        .unwrap();
        drop(c);

        let del_draft = db_core::handle(&w.state, "db:draft-delete", &[json!(working_id), s.clone()]).unwrap();
        assert_eq!(del_draft["success"], true);
        let c2 = open_existing_project_db(&root).unwrap();
        let ptr_after_draft_del: i64 = c2
            .query_row("SELECT COUNT(*) FROM book_extras WHERE key = 'manuscript:chapter:2'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ptr_after_draft_del, 0);
    }
}
