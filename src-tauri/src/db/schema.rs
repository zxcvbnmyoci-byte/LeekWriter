use rusqlite::Connection;

pub const CURRENT_SCHEMA_VERSION: i64 = 15;

fn has_table_or_view(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE name = ?1 LIMIT 1",
        [name],
        |_| Ok(true),
    )
    .unwrap_or(false)
}

fn has_column(conn: &Connection, table: &str, col: &str) -> bool {
    let sql = format!("PRAGMA table_info(\"{table}\")");
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return false;
    };
    let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(1)) else {
        return false;
    };
    for r in rows.flatten() {
        if r == col {
            return true;
        }
    }
    false
}

/// 初始化作品库或从旧版升级，v15 支持六份独立创作草稿。
pub fn ensure_schema(conn: &Connection) -> Result<(), String> {
    let is_fresh = !has_table_or_view(conn, "project_core");
    if is_fresh {
        conn.execute_batch(FRESH_SCHEMA_V14_SQL)
            .map_err(|e| format!("SCHEMA_INIT_FAILED: {e}"))?;
        conn.execute_batch(ADDITIVE_TABLES_SQL)
            .map_err(|e| format!("SCHEMA_ADDITIVE_INIT_FAILED: {e}"))?;
        conn.execute_batch(VARIANT_TABLES)
            .map_err(|e| e.to_string())?;
        let _ = conn.execute(
            "INSERT OR IGNORE INTO project_core (id) VALUES ('main')",
            [],
        );
        conn.pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION)
            .map_err(|e| e.to_string())?;
        return Ok(());
    }

    // 兼容已有的旧版 Electron project.db：按需补齐表与列，不破坏已有数据。
    if !has_column(conn, "project_core", "length_preset") {
        conn.execute("ALTER TABLE project_core ADD COLUMN length_preset TEXT", [])
            .map_err(|e| e.to_string())?;
    }
    if !has_column(conn, "project_core", "writer_notes") {
        let _ = conn.execute(
            "ALTER TABLE project_core ADD COLUMN writer_notes TEXT NOT NULL DEFAULT ''",
            [],
        );
    }
    if !has_column(conn, "project_core", "ai_sources") {
        let _ = conn.execute(
            "ALTER TABLE project_core ADD COLUMN ai_sources TEXT NOT NULL DEFAULT '{}'",
            [],
        );
    }
    if !has_column(conn, "project_core", "plot_tree_snapshot") {
        let _ = conn.execute(
            "ALTER TABLE project_core ADD COLUMN plot_tree_snapshot TEXT NOT NULL DEFAULT ''",
            [],
        );
    }

    conn.execute_batch(ADDITIVE_TABLES_SQL)
        .map_err(|e| format!("SCHEMA_UPGRADE_FAILED: {e}"))?;
    upgrade_variant_tables(conn)?;
    if !has_column(conn, "draft_annotations", "before_text") {
        let _ = conn.execute(
            "ALTER TABLE draft_annotations ADD COLUMN before_text TEXT NOT NULL DEFAULT ''",
            [],
        );
    }
    if !has_column(conn, "draft_annotations", "after_text") {
        let _ = conn.execute(
            "ALTER TABLE draft_annotations ADD COLUMN after_text TEXT NOT NULL DEFAULT ''",
            [],
        );
    }
    if has_table_or_view(conn, "characters") {
        if !has_column(conn, "characters", "retired") {
            let _ = conn.execute(
                "ALTER TABLE characters ADD COLUMN retired INTEGER NOT NULL DEFAULT 0",
                [],
            );
        }
        if !has_column(conn, "characters", "avatar") {
            let _ = conn.execute(
                "ALTER TABLE characters ADD COLUMN avatar TEXT NOT NULL DEFAULT ''",
                [],
            );
        }
    }
    if has_table_or_view(conn, "blueprints") {
        if !has_column(conn, "blueprints", "notes") {
            let _ = conn.execute(
                "ALTER TABLE blueprints ADD COLUMN notes TEXT DEFAULT ''",
                [],
            );
        }
        if !has_column(conn, "blueprints", "notes_updated_at") {
            let _ = conn.execute(
                "ALTER TABLE blueprints ADD COLUMN notes_updated_at TEXT DEFAULT ''",
                [],
            );
        }
    }
    let _ = conn.execute(
        "INSERT OR IGNORE INTO project_core (id) VALUES ('main')",
        [],
    );

    // 仅在核心 v14 表与视图结构完整时才提升 user_version，
    // 防止尚未完成 Electron M00-M13 迁移的旧库被错误标为 v14 而跳过历史迁移。
    let has_full_v14_layout = [
        "project_core",
        "blueprints",
        "characters",
        "character_identity_meta",
        "character_aliases",
        "character_relationships",
        "contents",
        "drafts_all",
        "finalization_outbox_all",
        "summary_snapshots_all",
        "narrative_thread_plans",
        "narrative_thread_confirmations_all",
        "creative_variants",
        "creative_variant_finalizations",
        "knowledge_documents",
        "draft_annotations",
    ]
    .iter()
    .all(|name| has_table_or_view(conn, name));

    let current_ver: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap_or(0);
    if has_full_v14_layout && current_ver < CURRENT_SCHEMA_VERSION {
        conn.pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

const VARIANT_TABLES: &str = r#"
CREATE TABLE IF NOT EXISTS creative_variants (
  kind TEXT NOT NULL CHECK(kind IN ('outline', 'blueprint', 'draft')),
  scope_key TEXT NOT NULL,
  slot INTEGER NOT NULL CHECK(slot IN (1, 2, 3, 4, 5, 6)),
  title TEXT NOT NULL DEFAULT '',
  content TEXT NOT NULL DEFAULT '',
  updated_at TEXT NOT NULL DEFAULT (datetime('now')),
  PRIMARY KEY (kind, scope_key, slot)
);

CREATE TABLE IF NOT EXISTS creative_variant_finalizations (
  kind TEXT NOT NULL CHECK(kind IN ('outline', 'blueprint', 'draft')),
  scope_key TEXT NOT NULL,
  source_slot INTEGER CHECK(source_slot IS NULL OR source_slot IN (1, 2, 3, 4, 5, 6)),
  title TEXT NOT NULL DEFAULT '',
  content TEXT NOT NULL DEFAULT '',
  finalized_at TEXT NOT NULL DEFAULT (datetime('now')),
  PRIMARY KEY (kind, scope_key)
);
"#;

// SQLite cannot widen CHECK constraints in place. Keep both old tables until
// their contents, including each final's source slot, have been copied together.
fn upgrade_variant_tables(conn: &Connection) -> Result<(), String> {
    let migrate = || -> rusqlite::Result<()> {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(VARIANT_TABLES)?;
        let old: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table'
             AND name IN ('creative_variants','creative_variant_finalizations')
             AND replace(sql,' ','') NOT LIKE '%slotIN(1,2,3,4,5,6)%')",
            [],
            |r| r.get(0),
        )?;
        if old {
            tx.execute_batch(
                "ALTER TABLE creative_variants RENAME TO old_variants_v14;
                ALTER TABLE creative_variant_finalizations RENAME TO old_finals_v14;",
            )?;
            tx.execute_batch(VARIANT_TABLES)?;
            tx.execute_batch("INSERT INTO creative_variants SELECT kind,scope_key,slot,title,content,updated_at FROM old_variants_v14;
                INSERT INTO creative_variant_finalizations SELECT kind,scope_key,source_slot,title,content,finalized_at FROM old_finals_v14;
                DROP TABLE old_variants_v14;
                DROP TABLE old_finals_v14;")?;
        }
        tx.commit()
    };
    migrate().map_err(|e| format!("VARIANT_MIGRATION_FAILED: {e}"))
}

const ADDITIVE_TABLES_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS book_identity (
  singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
  project_id TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS book_extras (
  key TEXT PRIMARY KEY,
  data TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS book_images (
  kind TEXT NOT NULL,
  owner_id TEXT NOT NULL,
  jpeg BLOB NOT NULL,
  revision INTEGER NOT NULL,
  PRIMARY KEY(kind, owner_id)
);
CREATE TABLE IF NOT EXISTS legacy_attachments (
  name TEXT PRIMARY KEY,
  data BLOB NOT NULL
);



CREATE TABLE IF NOT EXISTS knowledge_documents (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL DEFAULT '',
  source_name TEXT NOT NULL DEFAULT '',
  category TEXT NOT NULL DEFAULT 'reference',
  content TEXT NOT NULL DEFAULT '',
  char_count INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS draft_annotations (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  draft_id INTEGER NOT NULL,
  annotations_json TEXT NOT NULL DEFAULT '[]',
  before_text TEXT NOT NULL DEFAULT '',
  after_text TEXT NOT NULL DEFAULT '',
  before_hash TEXT NOT NULL DEFAULT '',
  after_hash TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS consistency_exemptions (
  exemption_id INTEGER PRIMARY KEY,
  stable_fact_key TEXT NOT NULL,
  chapter_number INTEGER CHECK(chapter_number IS NULL OR chapter_number > 0),
  reason TEXT NOT NULL,
  revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN (0, 1)),
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS narrative_thread_assignments (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  plan_id INTEGER NOT NULL,
  chapter_number INTEGER NOT NULL CHECK(chapter_number > 0),
  kind TEXT NOT NULL CHECK(kind IN ('advance','resolve')),
  note TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  UNIQUE(plan_id, chapter_number)
);

CREATE TABLE IF NOT EXISTS knowledge_chunks (
  id TEXT PRIMARY KEY,
  document_id TEXT NOT NULL REFERENCES knowledge_documents(id) ON DELETE CASCADE,
  chunk_index INTEGER NOT NULL,
  text TEXT NOT NULL DEFAULT '',
  embedding BLOB,
  embedding_dim INTEGER NOT NULL DEFAULT 0,
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_knowledge_chunks_doc ON knowledge_chunks(document_id);

CREATE TABLE IF NOT EXISTS import_runs (
  id TEXT PRIMARY KEY,
  project_path TEXT NOT NULL DEFAULT '',
  stage TEXT NOT NULL DEFAULT 'inspection',
  status TEXT NOT NULL DEFAULT 'running',
  lease_id TEXT NOT NULL DEFAULT '',
  lease_expires_at TEXT NOT NULL DEFAULT '',
  source_files_json TEXT NOT NULL DEFAULT '[]',
  total_chapters INTEGER NOT NULL DEFAULT 0,
  processed_chapters INTEGER NOT NULL DEFAULT 0,
  global_facts_json TEXT NOT NULL DEFAULT '{}',
  last_error TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS import_run_chapters (
  run_id TEXT NOT NULL REFERENCES import_runs(id) ON DELETE CASCADE,
  chapter_number INTEGER NOT NULL,
  title TEXT NOT NULL DEFAULT '',
  content TEXT NOT NULL DEFAULT '',
  word_count INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'pending',
  blueprint_json TEXT NOT NULL DEFAULT 'null',
  summary_text TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (run_id, chapter_number)
);

CREATE TABLE IF NOT EXISTS import_run_effect_receipts (
  receipt_id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL DEFAULT 'prepared',
  payload_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS recovery_candidates (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL DEFAULT 'draft',
  scope_key TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL DEFAULT 'pending',
  payload_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS character_proposals (
  proposal_id TEXT PRIMARY KEY,
  chapter_number INTEGER,
  status TEXT NOT NULL DEFAULT 'pending',
  payload_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS finalized_character_candidates (
  candidate_id TEXT PRIMARY KEY,
  kind TEXT NOT NULL CHECK(kind IN ('relation', 'state')),
  chapter_number INTEGER NOT NULL DEFAULT 0,
  draft_id INTEGER,
  status TEXT NOT NULL DEFAULT 'pending',
  payload_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS blueprint_character_sync_operations (
  operation_id TEXT PRIMARY KEY,
  blueprint_commit_operation_id TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL DEFAULT 'pending',
  start_chapter INTEGER NOT NULL DEFAULT 1,
  end_chapter INTEGER NOT NULL DEFAULT 1,
  payload_json TEXT NOT NULL DEFAULT '{}',
  completion_receipt_json TEXT,
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  updated_at TEXT NOT NULL DEFAULT (datetime('now')),
  completed_at TEXT
);

CREATE TABLE IF NOT EXISTS replaced_chapter_impacts (
  impact_id TEXT PRIMARY KEY,
  chapter_number INTEGER NOT NULL,
  old_finalization_id TEXT NOT NULL DEFAULT '',
  new_finalization_id TEXT NOT NULL DEFAULT '',
  manuscript_cleaned INTEGER NOT NULL DEFAULT 0,
  knowledge_cleaned INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);
"#;

const FRESH_SCHEMA_V14_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS project_core (
  length_preset TEXT,
  id TEXT PRIMARY KEY DEFAULT 'main',
  project_name TEXT NOT NULL DEFAULT '',
  genre TEXT DEFAULT '',
  sub_genre TEXT DEFAULT '',
  target_audience TEXT DEFAULT '',
  total_chapters INTEGER DEFAULT 100,
  words_per_chapter INTEGER DEFAULT 3000,
  writing_language TEXT NOT NULL DEFAULT 'zh-CN',
  creative_strategy TEXT NOT NULL DEFAULT 'auto',
  narrative_thread_dormant_threshold INTEGER NOT NULL DEFAULT 3,
  plot_structure TEXT DEFAULT 'three_act',
  narrative_pov TEXT DEFAULT 'third_limited',
  writing_style TEXT DEFAULT '',
  reference_works TEXT DEFAULT '',
  global_guidance TEXT DEFAULT '',
  golden_finger TEXT DEFAULT '',
  core_outline TEXT DEFAULT '',
  world_setting TEXT DEFAULT '',
  protagonist_profile TEXT DEFAULT '',
  premise TEXT DEFAULT '',
  worldbuilding TEXT DEFAULT '',
  characters_arch TEXT DEFAULT '',
  synopsis TEXT DEFAULT '',
  character_states TEXT DEFAULT '',
  plot_tree_snapshot TEXT NOT NULL DEFAULT '',
  ai_sources TEXT NOT NULL DEFAULT '{}',
  writer_notes TEXT NOT NULL DEFAULT '',
  created_at TEXT DEFAULT (datetime('now')),
  updated_at TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS blueprints (
  chapter_number INTEGER PRIMARY KEY,
  title TEXT NOT NULL DEFAULT '',
  role TEXT DEFAULT '',
  purpose TEXT DEFAULT '',
  key_events TEXT DEFAULT '',
  characters TEXT DEFAULT '[]',
  suspense_hook TEXT DEFAULT '',
  user_guidance TEXT DEFAULT '',
  notes TEXT DEFAULT '',
  notes_updated_at TEXT DEFAULT '',
  created_at TEXT DEFAULT (datetime('now')),
  updated_at TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS characters (
  character_id TEXT PRIMARY KEY,
  legacy_key TEXT,
  static_provenance TEXT NOT NULL DEFAULT '{}',
  identity_revision INTEGER NOT NULL DEFAULT 0,
  retired INTEGER NOT NULL DEFAULT 0 CHECK(retired IN (0, 1)),
  name TEXT NOT NULL,
  role TEXT DEFAULT 'supporting',
  gender TEXT DEFAULT '',
  age TEXT DEFAULT '',
  appearance TEXT DEFAULT '',
  personality TEXT DEFAULT '',
  background TEXT DEFAULT '',
  abilities TEXT DEFAULT '',
  motivation TEXT DEFAULT '',
  relationships TEXT DEFAULT '',
  arc TEXT DEFAULT '',
  notes TEXT DEFAULT '',
  avatar TEXT NOT NULL DEFAULT '',
  cs_location TEXT DEFAULT '',
  cs_power_level TEXT DEFAULT '',
  cs_physical_state TEXT DEFAULT '',
  cs_mental_state TEXT DEFAULT '',
  cs_key_items TEXT DEFAULT '',
  cs_recent_events TEXT DEFAULT '',
  cs_updated_at_chapter INTEGER DEFAULT NULL,
  cs_provenance TEXT NOT NULL DEFAULT '{}',
  created_at TEXT DEFAULT (datetime('now')),
  updated_at TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS character_identity_meta (
  id TEXT PRIMARY KEY CHECK(id='main'),
  revision INTEGER NOT NULL,
  legacy_count INTEGER NOT NULL
);
INSERT OR IGNORE INTO character_identity_meta VALUES('main', 0, 0);

CREATE TABLE IF NOT EXISTS character_aliases (
  character_id TEXT NOT NULL REFERENCES characters(character_id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  source_key TEXT NOT NULL,
  valid_from INTEGER NOT NULL,
  valid_through INTEGER,
  PRIMARY KEY(character_id, name, source_key, valid_from)
);

CREATE TABLE IF NOT EXISTS character_relationships (
  relationship_id TEXT PRIMARY KEY,
  source_character_id TEXT NOT NULL REFERENCES characters(character_id) ON DELETE CASCADE,
  target_character_id TEXT NOT NULL REFERENCES characters(character_id) ON DELETE CASCADE,
  relation TEXT NOT NULL,
  source_display_snapshot TEXT NOT NULL,
  target_display_snapshot TEXT NOT NULL,
  provenance_json TEXT NOT NULL DEFAULT '{}',
  approval_id TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS character_continuity_events (
  event_id TEXT PRIMARY KEY,
  subject_id TEXT NOT NULL,
  subject_name TEXT NOT NULL,
  target_id TEXT,
  target_name TEXT,
  aspect TEXT NOT NULL,
  value TEXT NOT NULL,
  effective_chapter INTEGER NOT NULL CHECK(effective_chapter >= 0),
  provenance_json TEXT NOT NULL DEFAULT '{"kind":"author"}',
  draft_id INTEGER,
  evidence_json TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE IF NOT EXISTS contents (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  body TEXT NOT NULL DEFAULT '',
  created_at TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS drafts_all (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  chapter_number INTEGER NOT NULL,
  version INTEGER NOT NULL,
  status TEXT DEFAULT 'draft',
  source TEXT DEFAULT 'write',
  content_id INTEGER NOT NULL REFERENCES contents(id) ON DELETE RESTRICT,
  word_count INTEGER DEFAULT 0,
  source_dependencies TEXT NOT NULL DEFAULT '[]',
  deletion_id TEXT NOT NULL DEFAULT '',
  deleted_from_status TEXT NOT NULL DEFAULT '',
  deleted_at TEXT NOT NULL DEFAULT '',
  created_at TEXT DEFAULT (datetime('now')),
  updated_at TEXT DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_drafts_chapter ON drafts_all(chapter_number);
CREATE UNIQUE INDEX IF NOT EXISTS idx_drafts_chapter_version ON drafts_all(chapter_number, version);
CREATE VIEW IF NOT EXISTS drafts AS SELECT * FROM drafts_all WHERE status IS NOT 'deleted';

CREATE TABLE IF NOT EXISTS finalization_outbox_all (
  finalization_id TEXT PRIMARY KEY,
  draft_id INTEGER NOT NULL UNIQUE REFERENCES drafts_all(id) ON DELETE CASCADE,
  chapter_number INTEGER NOT NULL,
  chapter_title TEXT NOT NULL DEFAULT '',
  content_hash TEXT NOT NULL,
  content_revision INTEGER NOT NULL DEFAULT 1,
  content_snapshot TEXT NOT NULL DEFAULT '',
  target_file_name TEXT NOT NULL DEFAULT '',
  knowledge_document_id TEXT NOT NULL DEFAULT '',
  publication_status TEXT NOT NULL DEFAULT 'published',
  last_error TEXT NOT NULL DEFAULT '',
  published_at TEXT DEFAULT NULL,
  created_at TEXT DEFAULT (datetime('now')),
  updated_at TEXT DEFAULT (datetime('now'))
);
CREATE VIEW IF NOT EXISTS finalization_outbox AS
  SELECT * FROM finalization_outbox_all o
  WHERE NOT EXISTS (SELECT 1 FROM drafts_all d WHERE d.id = o.draft_id AND d.status = 'deleted');

CREATE TABLE IF NOT EXISTS summary_snapshots_all (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  draft_id INTEGER DEFAULT NULL REFERENCES drafts_all(id) ON DELETE CASCADE,
  chapter_number INTEGER NOT NULL,
  character_states TEXT DEFAULT '',
  chapter_notes TEXT NOT NULL DEFAULT '',
  continuity_facts TEXT NOT NULL DEFAULT '[]',
  character_state_candidates TEXT NOT NULL DEFAULT '[]',
  source_finalization_id TEXT NOT NULL DEFAULT '',
  source_content_hash TEXT NOT NULL DEFAULT '',
  projection_generation INTEGER NOT NULL DEFAULT 0,
  created_at TEXT DEFAULT (datetime('now'))
);
CREATE VIEW IF NOT EXISTS summary_snapshots AS
  SELECT * FROM summary_snapshots_all s
  WHERE NOT EXISTS (SELECT 1 FROM drafts_all d WHERE d.id = s.draft_id AND d.status = 'deleted');

CREATE TABLE IF NOT EXISTS narrative_thread_plans (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  title TEXT NOT NULL,
  type TEXT NOT NULL,
  target_start_chapter INTEGER NOT NULL CHECK(target_start_chapter > 0),
  target_end_chapter INTEGER NOT NULL CHECK(target_end_chapter >= target_start_chapter),
  author_intent TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS narrative_thread_confirmations_all (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  plan_id INTEGER NOT NULL REFERENCES narrative_thread_plans(id) ON DELETE CASCADE,
  draft_id INTEGER NOT NULL REFERENCES drafts_all(id) ON DELETE CASCADE,
  event_type TEXT NOT NULL CHECK(event_type IN ('planted', 'progressing', 'resolved', 'abandoned')),
  evidence TEXT NOT NULL,
  reason TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  UNIQUE(plan_id, draft_id, event_type, evidence)
);
CREATE VIEW IF NOT EXISTS narrative_thread_confirmations AS
  SELECT * FROM narrative_thread_confirmations_all c
  WHERE NOT EXISTS (SELECT 1 FROM drafts_all d WHERE d.id = c.draft_id AND d.status = 'deleted');

CREATE TABLE IF NOT EXISTS narrative_thread_assignments (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  plan_id INTEGER NOT NULL REFERENCES narrative_thread_plans(id) ON DELETE CASCADE,
  chapter_number INTEGER NOT NULL CHECK(chapter_number > 0),
  kind TEXT NOT NULL CHECK(kind IN ('advance','resolve')),
  note TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  UNIQUE(plan_id, chapter_number)
);

CREATE TABLE IF NOT EXISTS revisions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  base_draft_id INTEGER NOT NULL REFERENCES drafts_all(id) ON DELETE CASCADE,
  revision_index INTEGER NOT NULL,
  revision_type TEXT NOT NULL DEFAULT 'refine',
  status TEXT DEFAULT 'pending',
  merged_to_draft_id INTEGER,
  user_prompt TEXT DEFAULT '',
  review_source_id INTEGER,
  source_draft_chapter_number INTEGER,
  source_draft_version INTEGER,
  source_draft_status TEXT,
  source_content TEXT,
  content_id INTEGER NOT NULL REFERENCES contents(id) ON DELETE RESTRICT,
  word_count INTEGER DEFAULT 0,
  created_at TEXT DEFAULT (datetime('now')),
  updated_at TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS reviews (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  base_draft_id INTEGER NOT NULL REFERENCES drafts_all(id) ON DELETE CASCADE,
  review_index INTEGER NOT NULL,
  source_draft_chapter_number INTEGER,
  source_draft_version INTEGER,
  source_draft_status TEXT,
  source_content TEXT,
  content_id INTEGER NOT NULL REFERENCES contents(id) ON DELETE RESTRICT,
  created_at TEXT DEFAULT (datetime('now'))
);



CREATE TABLE IF NOT EXISTS consistency_exemptions (
  exemption_id INTEGER PRIMARY KEY,
  stable_fact_key TEXT NOT NULL,
  chapter_number INTEGER CHECK(chapter_number IS NULL OR chapter_number > 0),
  reason TEXT NOT NULL,
  revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN (0, 1)),
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS knowledge_documents (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL DEFAULT '',
  source_name TEXT NOT NULL DEFAULT '',
  category TEXT NOT NULL DEFAULT 'reference',
  content TEXT NOT NULL DEFAULT '',
  char_count INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS draft_annotations (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  draft_id INTEGER NOT NULL,
  annotations_json TEXT NOT NULL DEFAULT '[]',
  before_text TEXT NOT NULL DEFAULT '',
  after_text TEXT NOT NULL DEFAULT '',
  before_hash TEXT NOT NULL DEFAULT '',
  after_hash TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS chapter_deletion_operations (
  operation_id TEXT PRIMARY KEY,
  draft_id INTEGER NOT NULL UNIQUE,
  chapter_number INTEGER NOT NULL,
  chapter_title TEXT NOT NULL DEFAULT '',
  finalization_id TEXT NOT NULL,
  target_file_name TEXT NOT NULL DEFAULT '',
  knowledge_document_id TEXT NOT NULL DEFAULT '',
  post_process_run_ids TEXT NOT NULL DEFAULT '[]',
  manuscript_status TEXT NOT NULL DEFAULT 'done',
  manuscript_error TEXT NOT NULL DEFAULT '',
  knowledge_status TEXT NOT NULL DEFAULT 'done',
  knowledge_error TEXT NOT NULL DEFAULT '',
  legacy_knowledge_authorization TEXT NOT NULL DEFAULT 'not_required',
  legacy_knowledge_authorized_at TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL DEFAULT 'completed',
  attempt_count INTEGER NOT NULL DEFAULT 1,
  created_at TEXT DEFAULT (datetime('now')),
  updated_at TEXT DEFAULT (datetime('now')),
  completed_at TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS post_process_runs (
  id TEXT PRIMARY KEY,
  trigger_source_type TEXT NOT NULL,
  trigger_source_id TEXT NOT NULL,
  source_label TEXT DEFAULT '',
  all_critical_passed INTEGER DEFAULT 0,
  created_at TEXT DEFAULT (datetime('now')),
  updated_at TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS post_process_steps (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id TEXT NOT NULL REFERENCES post_process_runs(id) ON DELETE CASCADE,
  step_key TEXT NOT NULL,
  label TEXT DEFAULT '',
  critical INTEGER DEFAULT 0,
  ok INTEGER DEFAULT 0,
  error_msg TEXT DEFAULT '',
  attempt_count INTEGER DEFAULT 0,
  completed_at TEXT DEFAULT '',
  last_attempt_at TEXT DEFAULT ''
);

CREATE TABLE IF NOT EXISTS llm_calls (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  model_id TEXT NOT NULL,
  model_name TEXT DEFAULT '',
  purpose TEXT DEFAULT '',
  prompt_tokens INTEGER DEFAULT 0,
  completion_tokens INTEGER DEFAULT 0,
  total_tokens INTEGER DEFAULT 0,
  duration_ms INTEGER DEFAULT 0,
  success INTEGER DEFAULT 1,
  error_message TEXT DEFAULT '',
  created_at TEXT DEFAULT (datetime('now'))
);
"#;

#[test]
fn four_slot_book_preserves_candidates_and_final_when_upgraded() {
    let db = Connection::open_in_memory().unwrap();
    ensure_schema(&db).unwrap();
    db.execute_batch("DROP TABLE creative_variants; DROP TABLE creative_variant_finalizations; PRAGMA user_version=14;").unwrap();
    db.execute_batch(&VARIANT_TABLES.replace("1, 2, 3, 4, 5, 6", "1, 2, 3, 4"))
        .unwrap();
    for slot in 1..=4 {
        db.execute("INSERT INTO creative_variants(kind,scope_key,slot,content) VALUES('outline','book',?1,?2)",rusqlite::params![slot,format!("草稿{slot}")]).unwrap();
    }
    db.execute_batch("INSERT INTO creative_variant_finalizations(kind,scope_key,source_slot,content) VALUES('outline','book',4,'原定稿');").unwrap();
    assert!(db
        .execute_batch(
            "INSERT INTO creative_variants(kind,scope_key,slot) VALUES('outline','book',5);"
        )
        .is_err());
    ensure_schema(&db).unwrap();
    for slot in 5..=6 {
        crate::handlers::db_core::save_creative_variant_slot(
            &db,
            "outline",
            "book",
            slot,
            "",
            &format!("草稿{slot}"),
        )
        .unwrap();
    }
    ensure_schema(&db).unwrap();
    let group = crate::handlers::db_core::get_creative_variant_group(&db, "outline", "book");
    for slot in 1..=6 {
        assert_eq!(
            group["slots"][slot.to_string()]["content"],
            format!("草稿{slot}")
        );
    }
    assert_eq!(group["finalization"]["sourceSlot"], 4);
    assert_eq!(group["finalization"]["content"], "原定稿");
    db.execute_batch("UPDATE creative_variant_finalizations SET source_slot=6")
        .unwrap();
    assert!(db
        .execute_batch("UPDATE creative_variant_finalizations SET source_slot=7")
        .is_err());
}
