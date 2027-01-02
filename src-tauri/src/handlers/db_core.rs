use std::collections::BTreeMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::state::{count_draft_units, now_iso, now_sqlite, sha256_hex, AppState};

pub fn read_project_core_value(conn: &Connection) -> Option<Value> {
    // Read-only shelf previews of older books have not run the additive migration yet.
    let length_preset = conn
        .query_row(
            "SELECT length_preset FROM project_core WHERE id = 'main'",
            [],
            |r| r.get::<_, String>(0),
        )
        .ok();
    let mut core = conn.query_row(
        "SELECT project_name, genre, sub_genre, target_audience, total_chapters, words_per_chapter,
                writing_language, creative_strategy, narrative_thread_dormant_threshold,
                plot_structure, narrative_pov, writing_style, reference_works, global_guidance,
                golden_finger, core_outline, world_setting, protagonist_profile,
                premise, worldbuilding, characters_arch, synopsis, character_states, ai_sources
         FROM project_core WHERE id = 'main'",
        [],
        |r| {
            Ok(json!({
                "lengthPreset": length_preset,
                "projectName": r.get::<_, String>(0).unwrap_or_default(),
                "genre": r.get::<_, String>(1).unwrap_or_default(),
                "subGenre": r.get::<_, String>(2).unwrap_or_default(),
                "targetAudience": r.get::<_, String>(3).unwrap_or_default(),
                "totalChapters": r.get::<_, i64>(4).unwrap_or(100),
                "wordsPerChapter": r.get::<_, i64>(5).unwrap_or(3000),
                "writingLanguage": r.get::<_, String>(6).unwrap_or_else(|_| "zh-CN".to_string()),
                "creativeStrategy": r.get::<_, String>(7).unwrap_or_else(|_| "auto".to_string()),
                "narrativeThreadDormantChapterThreshold": r.get::<_, i64>(8).unwrap_or(3),
                "plotStructure": r.get::<_, String>(9).unwrap_or_else(|_| "three_act".to_string()),
                "narrativePov": r.get::<_, String>(10).unwrap_or_else(|_| "third_limited".to_string()),
                "writingStyle": r.get::<_, String>(11).unwrap_or_default(),
                "referenceWorks": r.get::<_, String>(12).unwrap_or_default(),
                "globalGuidance": r.get::<_, String>(13).unwrap_or_default(),
                "goldenFinger": r.get::<_, String>(14).unwrap_or_default(),
                "coreOutline": r.get::<_, String>(15).unwrap_or_default(),
                "worldSetting": r.get::<_, String>(16).unwrap_or_default(),
                "protagonistProfile": r.get::<_, String>(17).unwrap_or_default(),
                "premise": r.get::<_, String>(18).unwrap_or_default(),
                "worldbuilding": r.get::<_, String>(19).unwrap_or_default(),
                "charactersArch": r.get::<_, String>(20).unwrap_or_default(),
                "synopsis": r.get::<_, String>(21).unwrap_or_default(),
                "characterStates": r.get::<_, String>(22).unwrap_or_default(),
                "aiSources": serde_json::from_str::<Value>(&r.get::<_, String>(23).unwrap_or_default())
                    .unwrap_or_else(|_| json!({})),
            }))
        },
    )
    .optional()
    .ok()
    .flatten()?;
    if core
        .get("synopsis")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .is_empty()
    {
        if let Ok(Some(fin_outline)) = conn
            .query_row(
                "SELECT content FROM creative_variant_finalizations WHERE kind = 'outline' AND scope_key = 'book'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
        {
            if !fin_outline.trim().is_empty() {
                core["synopsis"] = json!(fin_outline);
            }
        }
    }
    Some(core)
}

pub fn update_project_core_from_json(conn: &Connection, data: &Value) -> Result<(), String> {
    let Some(obj) = data.as_object() else {
        return Ok(());
    };
    let _ = conn.execute(
        "INSERT OR IGNORE INTO project_core (id) VALUES ('main')",
        [],
    );
    let mappings: &[(&str, &str)] = &[
        ("projectName", "project_name"),
        ("lengthPreset", "length_preset"),
        ("genre", "genre"),
        ("subGenre", "sub_genre"),
        ("targetAudience", "target_audience"),
        ("totalChapters", "total_chapters"),
        ("wordsPerChapter", "words_per_chapter"),
        ("writingLanguage", "writing_language"),
        ("creativeStrategy", "creative_strategy"),
        (
            "narrativeThreadDormantChapterThreshold",
            "narrative_thread_dormant_threshold",
        ),
        ("plotStructure", "plot_structure"),
        ("narrativePov", "narrative_pov"),
        ("narrativePOV", "narrative_pov"),
        ("writingStyle", "writing_style"),
        ("referenceWorks", "reference_works"),
        ("globalGuidance", "global_guidance"),
        ("goldenFinger", "golden_finger"),
        ("coreOutline", "core_outline"),
        ("worldSetting", "world_setting"),
        ("protagonistProfile", "protagonist_profile"),
        ("premise", "premise"),
        ("worldbuilding", "worldbuilding"),
        ("charactersArch", "characters_arch"),
        ("synopsis", "synopsis"),
        ("characterStates", "character_states"),
    ];
    for (js_key, col) in mappings {
        if let Some(val) = obj.get(*js_key) {
            let sql = format!("UPDATE project_core SET \"{col}\" = ?1, updated_at = datetime('now') WHERE id = 'main'");
            if let Some(s) = val.as_str() {
                conn.execute(&sql, [s]).map_err(|e| e.to_string())?;
            } else if let Some(n) = val.as_i64() {
                conn.execute(&sql, [n]).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

fn blueprint_row_to_json(r: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let chars_raw: String = r.get::<_, String>(5).unwrap_or_else(|_| "[]".into());
    let chars_val: Value = serde_json::from_str(&chars_raw).unwrap_or_else(|_| json!([]));
    Ok(json!({
        "chapterNumber": r.get::<_, i64>(0)?,
        "title": r.get::<_, String>(1).unwrap_or_default(),
        "role": r.get::<_, String>(2).unwrap_or_default(),
        "purpose": r.get::<_, String>(3).unwrap_or_default(),
        "keyEvents": r.get::<_, String>(4).unwrap_or_default(),
        "characters": chars_val,
        "suspenseHook": r.get::<_, String>(6).unwrap_or_default(),
        "userGuidance": r.get::<_, String>(7).unwrap_or_default(),
        "notes": r.get::<_, String>(8).unwrap_or_default(),
        "notesUpdatedAt": r.get::<_, String>(9).unwrap_or_default(),
    }))
}

fn draft_meta_row_to_json(r: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let deps_raw: String = r.get::<_, String>(6).unwrap_or_else(|_| "[]".into());
    let deps: Value = serde_json::from_str(&deps_raw).unwrap_or_else(|_| json!([]));
    Ok(json!({
        "id": r.get::<_, i64>(0)?,
        "chapterNumber": r.get::<_, i64>(1)?,
        "version": r.get::<_, i64>(2)?,
        "status": r.get::<_, String>(3).unwrap_or_else(|_| "draft".into()),
        "source": r.get::<_, String>(4).unwrap_or_else(|_| "write".into()),
        "contentId": r.get::<_, i64>(5)?,
        "wordCount": r.get::<_, i64>(7).unwrap_or(0),
        "sourceDependencies": deps,
        "dependenciesStale": false,
        "createdAt": r.get::<_, String>(8).unwrap_or_default(),
        "updatedAt": r.get::<_, String>(9).unwrap_or_default(),
        "chapterTitle": r.get::<_, Option<String>>(10).unwrap_or(None),
        "finalizationId": r.get::<_, Option<String>>(11).unwrap_or(None),
    }))
}

pub fn draft_table_name(conn: &Connection) -> &'static str {
    let has_all: bool = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='drafts_all'",
            [],
            |_| Ok(true),
        )
        .unwrap_or(false);
    if has_all {
        "drafts_all"
    } else {
        "drafts"
    }
}

pub fn next_draft_version(conn: &Connection, chapter_number: i64) -> i64 {
    let tbl = draft_table_name(conn);
    let sql = format!("SELECT COALESCE(MAX(version), 0) + 1 FROM {tbl} WHERE chapter_number = ?1");
    conn.query_row(&sql, [chapter_number], |r| r.get(0))
        .unwrap_or(1)
}

pub fn create_draft_record(
    conn: &Connection,
    chapter_number: i64,
    source: &str,
    content: &str,
) -> Result<i64, String> {
    let version = next_draft_version(conn, chapter_number);
    let word_count = count_draft_units(content);
    conn.execute("INSERT INTO contents (body) VALUES (?1)", [content])
        .map_err(|e| e.to_string())?;
    let content_id = conn.last_insert_rowid();
    let tbl = draft_table_name(conn);
    let sql = format!(
        "INSERT INTO {tbl} (chapter_number, version, status, source, content_id, word_count, source_dependencies)
         VALUES (?1, ?2, 'draft', ?3, ?4, ?5, '[]')"
    );
    conn.execute(
        &sql,
        params![chapter_number, version, source, content_id, word_count],
    )
    .map_err(|e| e.to_string())?;
    Ok(conn.last_insert_rowid())
}

pub fn get_creative_variant_group(conn: &Connection, kind: &str, scope_key: &str) -> Value {
    let mut slots_map = serde_json::Map::new();
    for slot in 1..=6i64 {
        let found: Option<(String, String, String)> = conn
            .query_row(
                "SELECT title, content, updated_at FROM creative_variants WHERE kind = ?1 AND scope_key = ?2 AND slot = ?3",
                params![kind, scope_key, slot],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .ok()
            .flatten();
        let (title, content, updated_at) = found.unwrap_or_default();
        slots_map.insert(
            slot.to_string(),
            json!({
                "kind": kind,
                "scopeKey": scope_key,
                "slot": slot,
                "title": title,
                "content": content,
                "updatedAt": updated_at
            }),
        );
    }

    let finalization: Option<Value> = conn
        .query_row(
            "SELECT source_slot, title, content, finalized_at FROM creative_variant_finalizations WHERE kind = ?1 AND scope_key = ?2",
            params![kind, scope_key],
            |r| {
                Ok(json!({
                    "kind": kind,
                    "scopeKey": scope_key,
                    "sourceSlot": r.get::<_, Option<i64>>(0)?,
                    "title": r.get::<_, String>(1)?,
                    "content": r.get::<_, String>(2)?,
                    "finalizedAt": r.get::<_, String>(3)?
                }))
            },
        )
        .optional()
        .ok()
        .flatten();

    let main_draft_id = if kind=="draft" {
        conn.query_row("SELECT CAST(data AS INTEGER) FROM book_extras WHERE key=?1",
            [format!("manuscript:{scope_key}")], |row| row.get::<_,i64>(0)).optional().ok().flatten()
    } else {None};
    json!({
        "kind": kind,
        "scopeKey": scope_key,
        "mainDraftId": main_draft_id,
        "slots": slots_map,
        "finalization": finalization
    })
}

pub fn save_creative_variant_slot(
    conn: &Connection,
    kind: &str,
    scope_key: &str,
    slot: i64,
    title: &str,
    content: &str,
) -> Result<Value, String> {
    let ts = now_sqlite();
    conn.execute(
        "INSERT INTO creative_variants (kind, scope_key, slot, title, content, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(kind, scope_key, slot) DO UPDATE SET title = excluded.title, content = excluded.content, updated_at = excluded.updated_at",
        params![kind, scope_key, slot, title, content, ts],
    )
    .map_err(|e| e.to_string())?;
    Ok(json!({
        "kind": kind,
        "scopeKey": scope_key,
        "slot": slot,
        "title": title,
        "content": content,
        "updatedAt": ts
    }))
}

pub(crate) fn finalize_variant(conn: &Connection, p: &Value) -> Result<Value, String> {
    let kind = p.get("kind").and_then(|v| v.as_str()).unwrap_or("outline");
    let scope_key = p.get("scopeKey").and_then(|v| v.as_str()).unwrap_or("book");
    let source_slot = p.get("sourceSlot").and_then(|v| v.as_i64());
    let title = p.get("title").and_then(|v| v.as_str()).unwrap_or("");
    let content = p.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let ts = now_sqlite();
    conn.execute(
        "INSERT INTO creative_variant_finalizations (kind, scope_key, source_slot, title, content, finalized_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(kind, scope_key) DO UPDATE SET source_slot = excluded.source_slot, title = excluded.title, content = excluded.content, finalized_at = excluded.finalized_at",
        params![kind, scope_key, source_slot, title, content, ts],
    )
    .map_err(|e| e.to_string())?;
    if kind == "outline" && scope_key == "book" {
        let _ = conn.execute("INSERT OR IGNORE INTO project_core (id) VALUES ('main')", []);
        conn.execute(
            "UPDATE project_core SET synopsis = ?1, updated_at = datetime('now') WHERE id = 'main'",
            [content],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(json!({
        "success": true,
        "finalization": {
            "kind": kind,
            "scopeKey": scope_key,
            "sourceSlot": source_slot,
            "title": title,
            "content": content,
            "finalizedAt": ts
        }
    }))
}

pub fn get_book_variant_word_stats(conn: &Connection) -> Value {
    let mut draft_slot_totals: BTreeMap<i64, i64> = (1..=6).map(|i| (i, 0)).collect();
    let mut draft_slot_chapters: BTreeMap<i64, i64> = (1..=6).map(|i| (i, 0)).collect();

    if let Ok(mut stmt) = conn.prepare(
        "SELECT slot, content FROM creative_variants WHERE kind = 'draft' AND content != ''",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        {
            for (slot, content) in rows.flatten() {
                let words = count_draft_units(&content);
                if words > 0 {
                    *draft_slot_totals.entry(slot).or_insert(0) += words;
                    *draft_slot_chapters.entry(slot).or_insert(0) += 1;
                }
            }
        }
    }

    let draft_all_slots_total: i64 = draft_slot_totals.values().sum();
    let mut draft_finalized_total = 0i64;
    if let Ok(mut stmt) = conn.prepare(
        "SELECT content FROM creative_variant_finalizations WHERE kind = 'draft' AND content != ''",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for content in rows.flatten() {
                draft_finalized_total += count_draft_units(&content);
            }
        }
    }

    let mut manuscript_total_words = 0i64;
    let mut manuscript_chapter_count = 0i64;
    let mut finalized_chapter_count = 0i64;
    let mut finalized_manuscript_words = 0i64;

    if let Ok(mut stmt) = conn.prepare(
        "SELECT d.chapter_number, d.status, d.version, d.word_count, c.body
         FROM drafts d
         JOIN contents c ON c.id = d.content_id
         WHERE d.status IN ('draft','reviewed','revised','finalized')
         ORDER BY d.chapter_number ASC, d.version DESC",
    ) {
        let mut by_ch: BTreeMap<i64, Vec<(String, i64, String)>> = BTreeMap::new();
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
            ))
        }) {
            for (ch, status, wc, body) in rows.flatten() {
                by_ch.entry(ch).or_default().push((status, wc, body));
            }
        }
        for (_ch, list) in by_ch {
            manuscript_chapter_count += 1;
            let fin = list.iter().find(|(s, _, _)| s == "finalized");
            let active = fin.or_else(|| list.first());
            if let Some((status, wc, body)) = active {
                let words = if *wc > 0 {
                    *wc
                } else {
                    count_draft_units(body)
                };
                manuscript_total_words += words;
                if status == "finalized" {
                    finalized_chapter_count += 1;
                    finalized_manuscript_words += words;
                }
            }
        }
    }

    json!({
        "manuscriptTotalWords": manuscript_total_words,
        "manuscriptChapterCount": manuscript_chapter_count,
        "finalizedChapterCount": finalized_chapter_count,
        "finalizedManuscriptWords": finalized_manuscript_words,
        "draftSlotTotals": draft_slot_totals,
        "draftSlotChapterCounts": draft_slot_chapters,
        "draftAllSlotsTotalWords": draft_all_slots_total,
        "draftFinalizedTotalWords": draft_finalized_total,
    })
}

pub fn handle(state: &AppState, channel: &str, args: &[Value]) -> Result<Value, String> {
    let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
    let (open, args) = inner.project_request(args)?;
    if channel == "db:close" {
        let path = args.first().and_then(Value::as_str).unwrap_or_default();
        if !crate::state::same_project_path(&open.root_path, path) {
            return Err("PROJECT_SESSION_DATABASE_MISMATCH".into());
        }
        inner.open_project = None;
        return Ok(json!({ "success": true }));
    }
    let conn = &open.db;

    match channel {
        "db:project-core-get" => Ok(read_project_core_value(conn).unwrap_or(Value::Null)),
        "db:project-core-update" => {
            let data = args.first().cloned().unwrap_or_else(|| json!({}));
            update_project_core_from_json(conn, &data)?;
            Ok(json!({ "success": true }))
        }
        "db:project-core-synopsis-commit" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let synopsis = req.get("synopsis").and_then(|v| v.as_str()).unwrap_or("");
            conn.execute(
                "UPDATE project_core SET synopsis = ?1, updated_at = datetime('now') WHERE id = 'main'",
                [synopsis],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({
                "success": true,
                "receipt": {
                    "commitId": Uuid::new_v4().to_string(),
                    "synopsisHash": sha256_hex(synopsis),
                    "committedAt": now_iso()
                }
            }))
        }
        "db:project-clear-generated-data" => {
            let opts = args.first().cloned().unwrap_or_else(|| json!({}));
            let mut cleared = Vec::new();
            if opts
                .get("creativeFields")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                let _ = conn.execute(
                    "UPDATE project_core SET premise='', worldbuilding='', characters_arch='', synopsis='', plot_tree_snapshot='', updated_at=datetime('now') WHERE id='main'",
                    [],
                );
                let _ = conn.execute("DELETE FROM creative_variants WHERE kind = 'outline'", []);
                let _ = conn.execute(
                    "DELETE FROM creative_variant_finalizations WHERE kind = 'outline'",
                    [],
                );
                cleared.push("creativeFields");
            }
            if opts
                .get("blueprints")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                let _ = conn.execute("DELETE FROM blueprints", []);
                let _ = conn.execute("DELETE FROM creative_variants WHERE kind = 'blueprint'", []);
                let _ = conn.execute(
                    "DELETE FROM creative_variant_finalizations WHERE kind = 'blueprint'",
                    [],
                );
                cleared.push("blueprints");
            }
            if opts
                .get("generatedText")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                let tbl = draft_table_name(conn);
                let _ = conn.execute(&format!("DELETE FROM {tbl}"), []);
                let _ = conn.execute("DELETE FROM creative_variants WHERE kind = 'draft'", []);
                let _ = conn.execute(
                    "DELETE FROM creative_variant_finalizations WHERE kind = 'draft'",
                    [],
                );
                cleared.push("generatedText");
            }
            Ok(json!({ "success": true, "cleared": cleared, "physicalFilesDeleted": 0 }))
        }
        "db:project-core-commit-generated" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            if let Some(patch) = req.get("patch").or_else(|| req.get("data")) {
                update_project_core_from_json(conn, patch)?;
            } else {
                update_project_core_from_json(conn, &req)?;
            }
            Ok(json!({ "success": true }))
        }
        "db:book-extra-save" => {
            let key = args
                .first()
                .and_then(Value::as_str)
                .ok_or("BOOK_EXTRA_INVALID")?;
            let data = args
                .get(1)
                .filter(|v| v.is_object())
                .ok_or("BOOK_EXTRA_INVALID")?;
            if !matches!(key, "volumeTitles" | "noteDraft")
                && !(key == "introduction" && data.get("content").is_some_and(Value::is_string))
            {
                return Err("BOOK_EXTRA_INVALID".into());
            }
            let serialized = data.to_string();
            if serialized.len() > 1024 * 1024 {
                return Err("BOOK_EXTRA_TOO_LARGE".into());
            }
            conn.execute("INSERT INTO book_extras (key,data) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET data=excluded.data",
                params![key, serialized]).map_err(|e|e.to_string())?;
            Ok(json!({"success":true}))
        }
        "db:notes-get" => {
            let notes: String = conn
                .query_row(
                    "SELECT COALESCE(writer_notes, '') FROM project_core WHERE id = 'main'",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or_default();
            Ok(json!(notes))
        }
        "db:notes-save" => {
            let before = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let after = args.get(1).and_then(|v| v.as_str()).unwrap_or("[]");
            let changed = conn
                .execute(
                    "UPDATE project_core SET writer_notes = ?1, updated_at = datetime('now') WHERE id = 'main' AND COALESCE(writer_notes, '') = ?2",
                    params![after, before],
                )
                .map_err(|e| e.to_string())?;
            if changed == 0 {
                return Ok(json!({
                    "success": false,
                    "errorCode": "NOTES_CONFLICT",
                    "error": "NOTES_CONFLICT"
                }));
            }
            Ok(json!({ "success": true }))
        }
        "db:blueprint-get-all" => {
            let mut stmt = conn
                .prepare(
                    "SELECT chapter_number, title, role, purpose, key_events, characters, suspense_hook, user_guidance, notes, notes_updated_at
                     FROM blueprints ORDER BY chapter_number ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], blueprint_row_to_json)
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .collect::<Vec<_>>();
            Ok(json!(rows))
        }
        "db:blueprint-get" => {
            let ch = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let row = conn
                .query_row(
                    "SELECT chapter_number, title, role, purpose, key_events, characters, suspense_hook, user_guidance, notes, notes_updated_at
                     FROM blueprints WHERE chapter_number = ?1",
                    [ch],
                    blueprint_row_to_json,
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(row.unwrap_or(Value::Null))
        }
        "db:blueprint-upsert" => {
            let data = args.first().cloned().unwrap_or_else(|| json!({}));
            upsert_blueprint_one(conn, &data)?;
            Ok(json!({ "success": true }))
        }
        "db:blueprint-upsert-many" => {
            let items = args
                .first()
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            for item in &items {
                upsert_blueprint_one(conn, item)?;
            }
            Ok(json!({ "success": true }))
        }
        "db:blueprint-commit-range" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            if let Some(items) = req.get("items").and_then(|v| v.as_array()) {
                for item in items {
                    upsert_blueprint_one(conn, item)?;
                }
            }
            Ok(json!({ "success": true }))
        }
        "db:blueprint-delete" => {
            let ch = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let scope_key = format!("chapter:{ch}");
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM blueprints WHERE chapter_number = ?1", [ch])
                .map_err(|e| e.to_string())?;
            tx.execute(
                "DELETE FROM creative_variants WHERE kind = 'blueprint' AND scope_key = ?1",
                [&scope_key],
            )
            .map_err(|e| e.to_string())?;
            tx.execute(
                "DELETE FROM creative_variant_finalizations WHERE kind = 'blueprint' AND scope_key = ?1",
                [&scope_key],
            )
            .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }
        "db:blueprint-clear-all" => {
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM blueprints", [])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM creative_variants WHERE kind = 'blueprint'", [])
                .map_err(|e| e.to_string())?;
            tx.execute(
                "DELETE FROM creative_variant_finalizations WHERE kind = 'blueprint'",
                [],
            )
            .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }
        "db:blueprint-update-notes" => {
            let ch = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let notes = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            conn.execute(
                "UPDATE blueprints SET notes = ?1, notes_updated_at = datetime('now'), updated_at = datetime('now') WHERE chapter_number = ?2",
                params![notes, ch],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }
        "db:blueprint-relationship-hints" => Ok(json!({})),
        "db:blueprint-character-sync-list-pending" => {
            let mut stmt = conn
                .prepare(
                    "SELECT operation_id, blueprint_commit_operation_id, status, start_chapter, end_chapter, payload_json, completion_receipt_json, created_at, updated_at, completed_at
                     FROM blueprint_character_sync_operations WHERE status = 'pending' ORDER BY created_at ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows: Vec<Value> = stmt
                .query_map([], |r| {
                    let payload: Value = serde_json::from_str(&r.get::<_, String>(5).unwrap_or_else(|_| "{}".into()))
                        .unwrap_or_else(|_| json!({}));
                    let receipt: Option<Value> = r
                        .get::<_, Option<String>>(6)
                        .ok()
                        .flatten()
                        .and_then(|s| serde_json::from_str(&s).ok());
                    Ok(json!({
                        "operationId": r.get::<_, String>(0)?,
                        "blueprintCommitOperationId": r.get::<_, String>(1).unwrap_or_default(),
                        "status": r.get::<_, String>(2).unwrap_or_else(|_| "pending".into()),
                        "startChapter": r.get::<_, i64>(3).unwrap_or(1),
                        "endChapter": r.get::<_, i64>(4).unwrap_or(1),
                        "characterSyncInput": payload.get("characterSyncInput").cloned().unwrap_or_else(|| json!([])),
                        "completionReceipt": receipt,
                        "createdAt": r.get::<_, String>(7).unwrap_or_default(),
                        "updatedAt": r.get::<_, String>(8).unwrap_or_default(),
                        "completedAt": r.get::<_, Option<String>>(9).ok().flatten(),
                    }))
                })
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            Ok(Value::Array(rows))
        }
        "db:blueprint-character-sync-get" => {
            let op_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let row = conn
                .query_row(
                    "SELECT operation_id, blueprint_commit_operation_id, status, start_chapter, end_chapter, payload_json, completion_receipt_json, created_at, updated_at, completed_at
                     FROM blueprint_character_sync_operations WHERE operation_id = ?1",
                    [op_id],
                    |r| {
                        let payload: Value = serde_json::from_str(&r.get::<_, String>(5).unwrap_or_else(|_| "{}".into()))
                            .unwrap_or_else(|_| json!({}));
                        let receipt: Option<Value> = r
                            .get::<_, Option<String>>(6)
                            .ok()
                            .flatten()
                            .and_then(|s| serde_json::from_str(&s).ok());
                        Ok(json!({
                            "operationId": r.get::<_, String>(0)?,
                            "blueprintCommitOperationId": r.get::<_, String>(1).unwrap_or_default(),
                            "status": r.get::<_, String>(2).unwrap_or_else(|_| "pending".into()),
                            "startChapter": r.get::<_, i64>(3).unwrap_or(1),
                            "endChapter": r.get::<_, i64>(4).unwrap_or(1),
                            "characterSyncInput": payload.get("characterSyncInput").cloned().unwrap_or_else(|| json!([])),
                            "completionReceipt": receipt,
                            "createdAt": r.get::<_, String>(7).unwrap_or_default(),
                            "updatedAt": r.get::<_, String>(8).unwrap_or_default(),
                            "completedAt": r.get::<_, Option<String>>(9).ok().flatten(),
                        }))
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(row.unwrap_or(Value::Null))
        }
        "db:blueprint-character-sync-complete" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let op_id = req
                .get("operationId")
                .and_then(|v| v.as_str())
                .or_else(|| args.first().and_then(|v| v.as_str()))
                .unwrap_or("");
            let receipt_json = serde_json::to_string(&req).unwrap_or_else(|_| "{}".into());
            let now = now_sqlite();
            conn.execute(
                "UPDATE blueprint_character_sync_operations
                 SET status = 'completed', completion_receipt_json = ?1, completed_at = ?2, updated_at = ?2
                 WHERE operation_id = ?3",
                params![receipt_json, now, op_id],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "operationId": op_id, "status": "completed" }))
        }
        "db:can-import-text" => {
            let tbl = draft_table_name(conn);
            let cnt: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {tbl}"), [], |r| r.get(0))
                .unwrap_or(0);
            let has_intro: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM book_extras WHERE key='introduction')",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            Ok(json!(cnt == 0 && !has_intro))
        }
        "db:manual-chapters-create" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let chapters = req
                .get("chapters")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            if chapters.is_empty() {
                return Ok(json!({ "success": false, "error": "NO_CHAPTERS" }));
            }
            let initial = req
                .get("initialImport")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            let conn = &tx;
            if initial {
                let tbl = draft_table_name(conn);
                let started: bool = conn.query_row(
                    &format!("SELECT EXISTS(SELECT 1 FROM {tbl}) OR EXISTS(SELECT 1 FROM book_extras WHERE key='introduction')"),
                    [], |row| row.get(0),
                ).map_err(|e| e.to_string())?;
                if started {
                    return Ok(json!({ "success": false, "error": "BOOK_ALREADY_STARTED" }));
                }
                if let Some(intro) = req
                    .get("introduction")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    conn.execute(
                        "INSERT INTO book_extras(key,data) VALUES('introduction',?1)",
                        [json!({"content":intro}).to_string()],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
            let ensure_bp = req
                .get("ensureBlueprint")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let start_ch = req
                .get("chapterNumber")
                .and_then(|v| v.as_i64())
                .unwrap_or_else(|| {
                    let max_bp: i64 = conn
                        .query_row(
                            "SELECT COALESCE(MAX(chapter_number), 0) FROM blueprints",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    let max_dr: i64 = conn
                        .query_row(
                            "SELECT COALESCE(MAX(chapter_number), 0) FROM drafts",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    max_bp.max(max_dr) + 1
                });

            let mut first_chapter = start_ch;
            let mut previous = 0;
            let mut first_id = 0i64;
            let mut first_title = String::new();
            for (idx, item) in chapters.iter().enumerate() {
                let ch_num = if initial {
                    item.get("chapterNumber")
                        .and_then(Value::as_i64)
                        .unwrap_or(idx as i64 + 1)
                } else {
                    start_ch
                        .checked_add(idx as i64)
                        .ok_or("INVALID_CHAPTER_NUMBER")?
                };
                if ch_num <= previous {
                    return Err("INVALID_CHAPTER_NUMBER".into());
                }
                previous = ch_num;
                let title = item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("第{ch_num}章"));
                let content = item.get("content").and_then(|v| v.as_str()).unwrap_or("");
                if ensure_bp {
                    conn.execute(
                        "INSERT INTO blueprints (chapter_number, title) VALUES (?1, ?2)
                         ON CONFLICT(chapter_number) DO UPDATE SET title=excluded.title
                         WHERE ?3 AND trim(blueprints.title)=''",
                        params![ch_num, title, initial],
                    )
                    .map_err(|e| e.to_string())?;
                }
                let draft_id = create_draft_record(conn, ch_num, "write", content)?;
                if idx == 0 {
                    first_chapter = ch_num;
                    first_id = draft_id;
                    first_title = title;
                }
            }
            tx.commit().map_err(|e| e.to_string())?;
            Ok(json!({
                "success": true,
                "firstChapter": first_chapter,
                "firstId": first_id,
                "firstTitle": first_title
            }))
        }
        "db:draft-list-all" => {
            let mut stmt = conn
                .prepare(
                    "SELECT d.id, d.chapter_number, d.version, d.status, d.source, d.content_id,
                            d.source_dependencies, d.word_count, d.created_at, d.updated_at,
                            COALESCE(b.title, fo.chapter_title), fo.finalization_id
                     FROM drafts d
                     LEFT JOIN blueprints b ON b.chapter_number = d.chapter_number
                     LEFT JOIN finalization_outbox fo ON fo.draft_id = d.id
                     ORDER BY d.chapter_number ASC, d.version ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], draft_meta_row_to_json)
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .collect::<Vec<_>>();
            Ok(json!(rows))
        }
        "db:draft-list" => {
            let ch = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let mut stmt = conn
                .prepare(
                    "SELECT d.id, d.chapter_number, d.version, d.status, d.source, d.content_id,
                            d.source_dependencies, d.word_count, d.created_at, d.updated_at,
                            COALESCE(b.title, fo.chapter_title), fo.finalization_id
                     FROM drafts d
                     LEFT JOIN blueprints b ON b.chapter_number = d.chapter_number
                     LEFT JOIN finalization_outbox fo ON fo.draft_id = d.id
                     WHERE d.chapter_number = ?1
                     ORDER BY d.version ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([ch], draft_meta_row_to_json)
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .collect::<Vec<_>>();
            Ok(json!(rows))
        }
        "db:draft-get-meta" => {
            let id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let row = conn
                .query_row(
                    "SELECT d.id, d.chapter_number, d.version, d.status, d.source, d.content_id,
                            d.source_dependencies, d.word_count, d.created_at, d.updated_at,
                            COALESCE(b.title, fo.chapter_title), fo.finalization_id
                     FROM drafts d
                     LEFT JOIN blueprints b ON b.chapter_number = d.chapter_number
                     LEFT JOIN finalization_outbox fo ON fo.draft_id = d.id
                     WHERE d.id = ?1",
                    [id],
                    draft_meta_row_to_json,
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(row.unwrap_or(Value::Null))
        }
        "db:draft-get-full" => {
            let id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let row = conn
                .query_row(
                    "SELECT d.id, d.chapter_number, d.version, d.status, d.source, d.content_id,
                            d.source_dependencies, d.word_count, d.created_at, d.updated_at,
                            COALESCE(b.title, fo.chapter_title), fo.finalization_id, c.body
                     FROM drafts d
                     JOIN contents c ON c.id = d.content_id
                     LEFT JOIN blueprints b ON b.chapter_number = d.chapter_number
                     LEFT JOIN finalization_outbox fo ON fo.draft_id = d.id
                     WHERE d.id = ?1",
                    [id],
                    |r| {
                        let mut v = draft_meta_row_to_json(r)?;
                        v["content"] = json!(r.get::<_, String>(12).unwrap_or_default());
                        Ok(v)
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(row.unwrap_or(Value::Null))
        }
        "db:draft-get-latest" => {
            let ch = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let row = conn
                .query_row(
                    "SELECT d.id, d.chapter_number, d.version, d.status, d.source, d.content_id,
                            d.source_dependencies, d.word_count, d.created_at, d.updated_at,
                            COALESCE(b.title, fo.chapter_title), fo.finalization_id
                     FROM drafts d
                     LEFT JOIN blueprints b ON b.chapter_number = d.chapter_number
                     LEFT JOIN finalization_outbox fo ON fo.draft_id = d.id
                     WHERE d.chapter_number = ?1
                     ORDER BY d.version DESC LIMIT 1",
                    [ch],
                    draft_meta_row_to_json,
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(row.unwrap_or(Value::Null))
        }
        "db:draft-get-finalized" => {
            let ch = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let row = conn
                .query_row(
                    "SELECT d.id, d.chapter_number, d.version, d.status, d.source, d.content_id,
                            d.source_dependencies, d.word_count, d.created_at, d.updated_at,
                            COALESCE(b.title, fo.chapter_title), fo.finalization_id, c.body
                     FROM drafts d
                     JOIN contents c ON c.id = d.content_id
                     LEFT JOIN blueprints b ON b.chapter_number = d.chapter_number
                     LEFT JOIN finalization_outbox fo ON fo.draft_id = d.id
                     WHERE d.chapter_number = ?1 AND d.status = 'finalized'
                     ORDER BY d.version DESC LIMIT 1",
                    [ch],
                    |r| {
                        let mut v = draft_meta_row_to_json(r)?;
                        v["content"] = json!(r.get::<_, String>(12).unwrap_or_default());
                        Ok(v)
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(row.unwrap_or(Value::Null))
        }
        "db:draft-get-max-finalized-chapter" => {
            let max_ch: i64 = conn
                .query_row(
                    "SELECT COALESCE(MAX(chapter_number), 0) FROM drafts WHERE status = 'finalized'",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            Ok(json!(max_ch))
        }
        "db:draft-next-version" => {
            let ch = args.first().and_then(|v| v.as_i64()).unwrap_or(1);
            Ok(json!(next_draft_version(conn, ch)))
        }
        "db:draft-create" => {
            let p = args.first().cloned().unwrap_or_else(|| json!({}));
            let ch = p.get("chapterNumber").and_then(|v| v.as_i64()).unwrap_or(1);
            let source = p.get("source").and_then(|v| v.as_str()).unwrap_or("write");
            let content = p.get("content").and_then(|v| v.as_str()).unwrap_or("");
            let id = create_draft_record(conn, ch, source, content)?;
            Ok(json!({ "success": true, "id": id }))
        }
        "db:draft-update-content" => {
            let id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let content = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let wc = args
                .get(2)
                .and_then(|v| v.as_i64())
                .unwrap_or_else(|| count_draft_units(content));
            let expected_saved = args.get(4).and_then(|v| v.as_str());
            let row: Option<(i64, String, String)> = conn
                .query_row(
                    "SELECT d.content_id, d.status, c.body FROM drafts d JOIN contents c ON c.id = d.content_id WHERE d.id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if let Some((cid, status, current_body)) = row {
                if status == "finalized" {
                    return Ok(json!({ "success": false, "error": "FINALIZED_DRAFT_IMMUTABLE" }));
                }
                if let Some(expected) = expected_saved {
                    if current_body != expected {
                        return Ok(json!({ "success": false, "error": "DRAFT_CONTENT_CONFLICT" }));
                    }
                }
                conn.execute(
                    "UPDATE contents SET body = ?1 WHERE id = ?2",
                    params![content, cid],
                )
                .map_err(|e| e.to_string())?;
                let tbl = draft_table_name(conn);
                conn.execute(
                    &format!("UPDATE {tbl} SET word_count = ?1, updated_at = datetime('now') WHERE id = ?2"),
                    params![wc, id],
                )
                .map_err(|e| e.to_string())?;
                Ok(json!({ "success": true }))
            } else {
                Ok(json!({ "success": false, "error": "DRAFT_NOT_FOUND" }))
            }
        }
        "db:draft-update-status" => {
            let id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let status = args.get(1).and_then(|v| v.as_str()).unwrap_or("draft");
            if !matches!(
                status,
                "draft" | "reviewed" | "revised" | "finalized" | "archived" | "superseded"
            ) {
                return Ok(json!({ "success": false, "error": "INVALID_DRAFT_STATUS" }));
            }
            let tbl = draft_table_name(conn);
            let changed = conn
                .execute(
                    &format!(
                        "UPDATE {tbl} SET status = ?1, updated_at = datetime('now') WHERE id = ?2"
                    ),
                    params![status, id],
                )
                .map_err(|e| e.to_string())?;
            if changed == 0 {
                return Ok(json!({ "success": false, "error": "DRAFT_NOT_FOUND" }));
            }
            Ok(json!({ "success": true }))
        }
        "db:draft-delete" => {
            let id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let tbl = draft_table_name(conn);
            let row: Option<(String, i64)> = conn
                .query_row(
                    &format!("SELECT status, chapter_number FROM {tbl} WHERE id = ?1"),
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if row.as_ref().map(|(s, _)| s.as_str()) == Some("finalized") {
                return Ok(json!({
                    "success": false,
                    "errorCode": "FINALIZED_DRAFT_DELETE_REQUIRED",
                    "error": "FINALIZED_DRAFT_DELETE_REQUIRED"
                }));
            }
            conn.execute(&format!("DELETE FROM {tbl} WHERE id = ?1"), [id])
                .map_err(|e| e.to_string())?;
            if let Some((_, ch_num)) = row {
                let _ = conn.execute(
                    "DELETE FROM book_extras WHERE key = ?1 AND data = ?2",
                    params![format!("manuscript:chapter:{ch_num}"), id.to_string()],
                );
            }
            Ok(json!({ "success": true }))
        }
        "db:draft-authority-sequence" => chapter_sequence(conn).map_err(|e| e.to_string()),
        "db:draft-export-snapshot" => {
            let mode = args.get(1).and_then(|v| v.as_str());
            Ok(json!(build_export_snapshot(conn, mode)?))
        }
        "db:draft-export-authority-current" => {
            let receipt = args.first().cloned().unwrap_or(Value::Null);
            let mode = args.get(2).and_then(|v| v.as_str());
            Ok(json!(matches_export_receipt(conn, &receipt, mode)))
        }
        "db:creative-variants-get" => {
            let kind = args.first().and_then(|v| v.as_str()).unwrap_or("outline");
            let scope_key = args.get(1).and_then(|v| v.as_str()).unwrap_or("book");
            Ok(get_creative_variant_group(conn, kind, scope_key))
        }
        "db:creative-variant-save" => {
            let p = args.first().cloned().unwrap_or_else(|| json!({}));
            let kind = p.get("kind").and_then(|v| v.as_str()).unwrap_or("outline");
            let scope_key = p.get("scopeKey").and_then(|v| v.as_str()).unwrap_or("book");
            let slot = p["slot"].as_i64().filter(|s| (1..=6).contains(s)).ok_or("INVALID_SLOT")?;
            let title = p.get("title").and_then(|v| v.as_str()).unwrap_or("");
            let content = p.get("content").and_then(|v| v.as_str()).unwrap_or("");
            let entry = save_creative_variant_slot(conn, kind, scope_key, slot, title, content)?;
            Ok(json!({ "success": true, "entry": entry }))
        }
        "db:creative-variant-finalize" => {
            let p = args.first().cloned().unwrap_or_else(|| json!({}));
            finalize_variant(conn, &p)
        }
        "db:creative-variants-stats" => Ok(get_book_variant_word_stats(conn)),
        "db:annotation-history-list" => {
            let draft_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let mut stmt = conn
                .prepare("SELECT id, before_text, after_text, annotations_json, created_at FROM draft_annotations WHERE draft_id = ?1 ORDER BY id ASC")
                .map_err(|e| e.to_string())?;
            let rows: Vec<Value> = stmt
                .query_map([draft_id], |r| {
                    let ann: Value = serde_json::from_str(
                        &r.get::<_, String>(3).unwrap_or_else(|_| "[]".into()),
                    )
                    .unwrap_or_else(|_| json!([]));
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1).unwrap_or_default(),
                        r.get::<_, String>(2).unwrap_or_default(),
                        ann,
                        r.get::<_, String>(4).unwrap_or_default(),
                    ))
                })
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .enumerate()
                .map(|(idx, (id, before, after, ann, created_at))| {
                    json!({
                        "id": id,
                        "version": (idx as i64) + 1,
                        "before": before,
                        "after": after,
                        "annotations": ann,
                        "createdAt": created_at
                    })
                })
                .collect();
            let mut rev_rows = rows;
            rev_rows.reverse();
            Ok(json!(rev_rows))
        }
        "db:annotation-commit" => {
            let input = args.first().cloned().unwrap_or_else(|| json!({}));
            let draft_id = input.get("draftId").and_then(|v| v.as_i64()).unwrap_or(0);
            let expected_saved = input
                .get("expectedSaved")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let before = input.get("before").and_then(|v| v.as_str()).unwrap_or("");
            let after = input.get("after").and_then(|v| v.as_str()).unwrap_or("");
            let annotations_json = input
                .get("annotations")
                .map(|v| serde_json::to_string(v).unwrap_or_else(|_| "[]".into()))
                .unwrap_or_else(|| "[]".into());
            let row: Option<(i64, String, String)> = conn
                .query_row(
                    "SELECT d.content_id, d.status, c.body FROM drafts d JOIN contents c ON c.id = d.content_id WHERE d.id = ?1",
                    [draft_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let Some((cid, status, current_body)) = row else {
                return Ok(json!({ "success": false, "error": "DRAFT_NOT_FOUND" }));
            };
            if status == "finalized" {
                return Ok(json!({ "success": false, "error": "FINALIZED_DRAFT_IMMUTABLE" }));
            }
            if !expected_saved.is_empty() && current_body != expected_saved {
                return Ok(json!({ "success": false, "error": "DRAFT_CONTENT_CONFLICT" }));
            }
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO draft_annotations (draft_id, annotations_json, before_text, after_text, before_hash, after_hash, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, datetime('now'))",
                params![draft_id, annotations_json, before, after, sha256_hex(before), sha256_hex(after)],
            )
            .map_err(|e| e.to_string())?;
            let wc = count_draft_units(after);
            tx.execute(
                "UPDATE contents SET body = ?1 WHERE id = ?2",
                params![after, cid],
            )
            .map_err(|e| e.to_string())?;
            let tbl = draft_table_name(&tx);
            tx.execute(
                &format!(
                    "UPDATE {tbl} SET word_count = ?1, updated_at = datetime('now') WHERE id = ?2"
                ),
                params![wc, draft_id],
            )
            .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }
        c if c.starts_with("db:import-") || c == "db:draft-import-finalized-batch" => {
            crate::handlers::import_run::handle(conn, channel, args)
        }
        c if c.starts_with("db:review-")
            || c.starts_with("db:revision-")
            || c.starts_with("db:post-process-")
            || c.starts_with("db:recovery-candidate-")
            || c == "db:log-llm-call"
            || c == "db:get-llm-history"
            || c == "db:get-llm-stats"
            || c == "db:finalization-link-knowledge-document" =>
        {
            crate::handlers::review_workflow::handle(conn, channel, args)
        }
        _ => Err(format!("UNHANDLED_DB_CORE_CHANNEL:{channel}")),
    }
}

pub fn build_export_snapshot(conn: &Connection, mode: Option<&str>) -> Result<Vec<Value>, String> {
    let is_txt = mode == Some("txt");
    let sql = if is_txt {
        "SELECT d.id, d.chapter_number, d.version, d.status, c.body,
                COALESCE(NULLIF(trim(fo.chapter_title), ''), NULLIF(trim(b.title), ''), ''),
                fo.finalization_id
         FROM drafts d
         JOIN contents c ON c.id = d.content_id
         LEFT JOIN blueprints b ON b.chapter_number = d.chapter_number
         LEFT JOIN finalization_outbox fo ON fo.draft_id = d.id
         WHERE d.status IN ('draft','reviewed','revised','finalized')
         ORDER BY d.chapter_number ASC, CASE WHEN d.status = 'finalized' THEN 0 ELSE 1 END ASC, d.version DESC, d.id DESC"
    } else {
        "SELECT d.id, d.chapter_number, d.version, d.status, c.body,
                COALESCE(NULLIF(trim(fo.chapter_title), ''), NULLIF(trim(b.title), ''), ''),
                fo.finalization_id
         FROM drafts d
         JOIN contents c ON c.id = d.content_id
         LEFT JOIN blueprints b ON b.chapter_number = d.chapter_number
         LEFT JOIN finalization_outbox fo ON fo.draft_id = d.id
         WHERE d.status = 'finalized'
         ORDER BY d.chapter_number ASC, d.version DESC, d.id DESC"
    };

    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let mut seen_chapters = std::collections::HashSet::<i64>::new();
    let mut snapshots = Vec::new();
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(4).unwrap_or_default(),
                r.get::<_, String>(5).unwrap_or_default(),
                r.get::<_, Option<String>>(6).ok().flatten(),
            ))
        })
        .map_err(|e| e.to_string())?;

    for (draft_id, ch_num, version, body, title, fin_id) in rows.flatten() {
        if !seen_chapters.insert(ch_num) {
            continue;
        }
        // TXT 原稿里的空章也有章号和标题，导出时保留其位置。
        if !is_txt && body.trim().is_empty() {
            continue;
        }
        let content_hash = sha256_hex(&body);
        snapshots.push(json!({
            "draftId": draft_id,
            "chapterNumber": ch_num,
            "version": version,
            "title": title,
            "content": body,
            "finalizationId": fin_id,
            "contentHash": content_hash
        }));
    }
    Ok(snapshots)
}

pub fn matches_export_receipt(conn: &Connection, receipt: &Value, mode: Option<&str>) -> bool {
    let Some(items) = receipt.as_array() else {
        return false;
    };
    let Ok(live) = build_export_snapshot(conn, mode) else {
        return false;
    };
    if items.len() != live.len() {
        return false;
    }
    for (r, l) in items.iter().zip(live.iter()) {
        if r.get("draftId") != l.get("draftId")
            || r.get("chapterNumber") != l.get("chapterNumber")
            || r.get("version") != l.get("version")
            || r.get("finalizationId") != l.get("finalizationId")
            || r.get("contentHash") != l.get("contentHash")
        {
            return false;
        }
    }
    true
}

pub fn upsert_blueprint_one(conn: &Connection, data: &Value) -> Result<(), String> {
    let ch = data
        .get("chapterNumber")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| "CHAPTER_NUMBER_REQUIRED".to_string())?;
    let existing: Option<(String, String, String, String, String, String, String, String, String)> = conn
        .query_row(
            "SELECT title, role, purpose, key_events, characters, suspense_hook, user_guidance, notes, notes_updated_at
             FROM blueprints WHERE chapter_number = ?1",
            [ch],
            |r| {
                Ok((
                    r.get::<_, String>(0).unwrap_or_default(),
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                    r.get::<_, String>(4).unwrap_or_else(|_| "[]".into()),
                    r.get::<_, String>(5).unwrap_or_default(),
                    r.get::<_, String>(6).unwrap_or_default(),
                    r.get::<_, String>(7).unwrap_or_default(),
                    r.get::<_, String>(8).unwrap_or_default(),
                ))
            },
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let (
        old_title,
        old_role,
        old_purpose,
        old_events,
        old_chars,
        old_hook,
        old_guidance,
        old_notes,
        old_notes_at,
    ) = existing.unwrap_or_else(|| {
        (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            "[]".to_string(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        )
    });
    let title = data
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or(&old_title);
    let role = data
        .get("role")
        .and_then(|v| v.as_str())
        .unwrap_or(&old_role);
    let purpose = data
        .get("purpose")
        .and_then(|v| v.as_str())
        .unwrap_or(&old_purpose);
    let key_events = data
        .get("keyEvents")
        .and_then(|v| v.as_str())
        .unwrap_or(&old_events);
    let characters = data
        .get("characters")
        .map(|v| serde_json::to_string(v).unwrap_or_else(|_| "[]".into()))
        .unwrap_or(old_chars);
    let suspense_hook = data
        .get("suspenseHook")
        .and_then(|v| v.as_str())
        .unwrap_or(&old_hook);
    let user_guidance = data
        .get("userGuidance")
        .and_then(|v| v.as_str())
        .unwrap_or(&old_guidance);
    let notes = data
        .get("notes")
        .and_then(|v| v.as_str())
        .unwrap_or(&old_notes);
    let notes_updated_at = data
        .get("notesUpdatedAt")
        .and_then(|v| v.as_str())
        .unwrap_or(&old_notes_at);

    conn.execute(
        "INSERT INTO blueprints (chapter_number, title, role, purpose, key_events, characters, suspense_hook, user_guidance, notes, notes_updated_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, datetime('now'))
         ON CONFLICT(chapter_number) DO UPDATE SET
           title = excluded.title,
           role = excluded.role,
           purpose = excluded.purpose,
           key_events = excluded.key_events,
           characters = excluded.characters,
           suspense_hook = excluded.suspense_hook,
           user_guidance = excluded.user_guidance,
           notes = excluded.notes,
           notes_updated_at = excluded.notes_updated_at,
           updated_at = datetime('now')",
        params![
            ch,
            title,
            role,
            purpose,
            key_events,
            characters,
            suspense_hook,
            user_guidance,
            notes,
            notes_updated_at
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

// Only finalized rows determine the writing frontier. Planned chapters and
// working drafts can extend well beyond it. Walk ranges rather than all numbers.
fn chapter_sequence(conn: &Connection) -> rusqlite::Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT chapter_number,id,version,content_id FROM drafts
        WHERE status='finalized' ORDER BY chapter_number,id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok([r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?, r.get(3)?])
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut last = 0;
    let mut gaps = Vec::new();
    let mut duplicates = Vec::new();
    let mut invalid = false;
    for &[n, ..] in &rows {
        if !(1..9_007_199_254_740_991).contains(&n) {
            invalid = true;
            continue;
        }
        if n == last {
            if duplicates.last() != Some(&n) {
                duplicates.push(n);
            }
            continue;
        }
        if n > last + 1 {
            let deleted: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM chapter_deletion_operations
                WHERE chapter_number > ?1 AND chapter_number < ?2)",
                [last, n],
                |r| r.get(0),
            )?;
            gaps.push(json!({"from":last+1, "to":n-1, "cause":if deleted {"deleted"} else {"unexplained"}}));
        }
        last = n;
    }
    let status = if invalid || !duplicates.is_empty() {
        "invalid"
    } else if last == 0 {
        "empty"
    } else if gaps.is_empty() {
        "continuous"
    } else {
        "gapped"
    };
    let mut result = json!({"status":status, "lastChapterNumber":last, "gaps":gaps,
        "duplicateChapterNumbers":duplicates, "authorityFingerprint":sha256_hex(&json!(rows).to_string())});
    if status != "invalid" {
        result["nextChapterNumber"] = json!(last + 1);
    }
    Ok(result)
}
