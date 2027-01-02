use std::collections::HashSet;

use regex::{Regex, RegexBuilder};
use rusqlite::{params, Connection};
use serde_json::{json, Value};

use crate::handlers::db_core::draft_table_name;
use crate::state::{count_draft_units, sha256_hex, AppState};

struct SearchScope {
    prose: bool,
    include_finalized: bool,
    outline_and_blueprints: bool,
    draft_variants: bool,
    characters: bool,
}

fn parse_scope(val: Option<&Value>) -> SearchScope {
    let obj = val.and_then(|v| v.as_object());
    SearchScope {
        prose: obj.and_then(|m| m.get("prose")).and_then(|v| v.as_bool()).unwrap_or(true),
        include_finalized: obj
            .and_then(|m| m.get("includeFinalized"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        outline_and_blueprints: obj
            .and_then(|m| m.get("outlineAndBlueprints"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        draft_variants: obj
            .and_then(|m| m.get("draftVariants"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        characters: obj
            .and_then(|m| m.get("characters"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    }
}

fn compile_regex(query: &str, is_regex: bool, case_sensitive: bool) -> Result<Option<Regex>, String> {
    if query.is_empty() {
        return Ok(None);
    }
    let pattern = if is_regex {
        query.to_string()
    } else {
        regex::escape(query)
    };
    let re = RegexBuilder::new(&pattern)
        .case_insensitive(!case_sensitive)
        .build()
        .map_err(|e| e.to_string())?;
    if is_regex && re.is_match("") {
        return Err("REGEX_MATCHES_EMPTY".into());
    }
    Ok(Some(re))
}

fn slice_chars_before(s: &str, byte_end: usize, max_chars: usize) -> (String, bool) {
    let prefix = &s[..byte_end];
    let chars: Vec<char> = prefix.chars().collect();
    if chars.len() > max_chars {
        (chars[chars.len() - max_chars..].iter().collect(), true)
    } else {
        (prefix.to_string(), false)
    }
}

fn slice_chars_after(s: &str, byte_start: usize, max_chars: usize) -> (String, bool) {
    let suffix = &s[byte_start..];
    let chars: Vec<char> = suffix.chars().collect();
    if chars.len() > max_chars {
        (chars[..max_chars].iter().collect(), true)
    } else {
        (suffix.to_string(), false)
    }
}

fn extract_snippets(text: &str, re: &Regex, max_snippets: usize) -> (usize, Vec<Value>) {
    if text.is_empty() {
        return (0, Vec::new());
    }
    let mut match_count = 0usize;
    let mut snippets = Vec::new();
    let mut line = 1usize;
    let mut last_idx = 0usize;

    for m in re.find_iter(text) {
        if m.as_str().is_empty() {
            continue;
        }
        match_count += 1;
        if snippets.len() < max_snippets {
            for b in text[last_idx..m.start()].bytes() {
                if b == b'\n' {
                    line += 1;
                }
            }
            last_idx = m.start();
            let line_start = text[..m.start()].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let line_end = text[m.end()..]
                .find('\n')
                .map(|i| m.end() + i)
                .unwrap_or(text.len());
            let line_slice = &text[line_start..line_end];
            let rel_start = m.start() - line_start;
            let rel_end = m.end() - line_start;
            let (before_str, clipped_before) = slice_chars_before(line_slice, rel_start, 28);
            let (after_str, clipped_after) = slice_chars_after(line_slice, rel_end, 32);
            snippets.push(json!({
                "line": line,
                "before": if clipped_before { format!("…{before_str}") } else { before_str },
                "match": m.as_str(),
                "after": if clipped_after { format!("{after_str}…") } else { after_str },
            }));
        }
    }
    (match_count, snippets)
}

fn replace_with_regex(text: &str, re: &Regex, replacement: &str, is_regex: bool) -> (String, usize) {
    if text.is_empty() {
        return (String::new(), 0);
    }
    let count = re.find_iter(text).filter(|m| !m.as_str().is_empty()).count();
    if count == 0 {
        return (text.to_string(), 0);
    }
    let next = if is_regex {
        re.replace_all(text, replacement).into_owned()
    } else {
        re.replace_all(text, regex::NoExpand(replacement)).into_owned()
    };
    (next, count)
}

pub fn run_global_search(conn: &Connection, req: &Value) -> Result<Value, String> {
    let query = req.get("query").and_then(|v| v.as_str()).unwrap_or("");
    let is_regex = req.get("isRegex").and_then(|v| v.as_bool()).unwrap_or(false);
    let case_sensitive = req
        .get("caseSensitive")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let scope = parse_scope(req.get("scope"));

    let re = match compile_regex(query, is_regex, case_sensitive) {
        Ok(Some(r)) => r,
        Ok(None) => {
            return Ok(json!({
                "totalMatches": 0,
                "matchedTargets": 0,
                "finalizedMatchCount": 0,
                "results": []
            }))
        }
        Err(err) => {
            return Ok(json!({
                "totalMatches": 0,
                "matchedTargets": 0,
                "finalizedMatchCount": 0,
                "results": [],
                "error": err
            }))
        }
    };

    let mut results = Vec::new();
    let mut total_matches = 0usize;
    let mut finalized_match_count = 0usize;

    let mut bp_titles = std::collections::HashMap::<i64, String>::new();
    if let Ok(mut stmt) = conn.prepare("SELECT chapter_number, title FROM blueprints") {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1).unwrap_or_default()))
        }) {
            for (ch, title) in rows.flatten() {
                bp_titles.insert(ch, title);
            }
        }
    }

    if scope.prose {
        let tbl = draft_table_name(conn);
        let sql = format!(
            "SELECT d.id, d.chapter_number, d.version, d.status, c.body
             FROM {tbl} d
             JOIN contents c ON c.id = d.content_id
             WHERE d.status IS NOT 'deleted'
               AND d.id = (
                 SELECT d2.id FROM {tbl} d2
                 WHERE d2.chapter_number = d.chapter_number AND d2.status IS NOT 'deleted'
                 ORDER BY CASE WHEN d2.status = 'finalized' THEN 0 ELSE 1 END, d2.version DESC, d2.id DESC
                 LIMIT 1
               )
             ORDER BY d.chapter_number ASC"
        );
        if let Ok(mut stmt) = conn.prepare(&sql) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(3).unwrap_or_else(|_| "draft".into()),
                    r.get::<_, String>(4).unwrap_or_default(),
                ))
            }) {
                for (draft_id, ch_num, status, body) in rows.flatten() {
                    let is_fin = status == "finalized";
                    let (count, snippets) = extract_snippets(&body, &re, 4);
                    if count == 0 {
                        continue;
                    }
                    if is_fin {
                        finalized_match_count += count;
                    }
                    total_matches += count;
                    let title = bp_titles
                        .get(&ch_num)
                        .filter(|s| !s.trim().is_empty())
                        .cloned()
                        .unwrap_or_else(|| format!("第 {ch_num} 章"));
                    results.push(json!({
                        "kind": "prose",
                        "id": format!("prose:{draft_id}"),
                        "label": format!("第 {ch_num} 章 · {title}"),
                        "sublabel": if is_fin { "已定稿" } else { "草稿" },
                        "chapterNumber": ch_num,
                        "readonly": is_fin && !scope.include_finalized,
                        "matchCount": count,
                        "snippets": snippets,
                    }));
                }
            }
        }
    }

    if scope.outline_and_blueprints {
        let mut core_synopsis = String::new();
        let core_fields: &[(&str, &str)] = &[
            ("premise", "故事前提"),
            ("worldbuilding", "世界观设定"),
            ("synopsis", "故事大纲"),
            ("core_outline", "核心主线"),
            ("world_setting", "作品设定"),
            ("protagonist_profile", "主角档案"),
            ("golden_finger", "核心设定"),
            ("global_guidance", "创作指导"),
        ];
        for (col, label) in core_fields {
            let text: String = conn
                .query_row(
                    &format!("SELECT \"{col}\" FROM project_core WHERE id = 'main'"),
                    [],
                    |r| r.get(0),
                )
                .unwrap_or_default();
            if *col == "synopsis" {
                core_synopsis = text.clone();
            }
            let (count, snippets) = extract_snippets(&text, &re, 4);
            if count > 0 {
                total_matches += count;
                results.push(json!({
                    "kind": "outline",
                    "id": format!("outline:{col}"),
                    "label": label,
                    "sublabel": if *col == "synopsis" { "大纲构架" } else { "作品设定" },
                    "matchCount": count,
                    "snippets": snippets,
                }));
            }
        }

        if let Ok(mut stmt) = conn.prepare(
            "SELECT kind, scope_key, title, content
             FROM creative_variant_finalizations
             WHERE kind IN ('outline', 'blueprint')
             ORDER BY kind, scope_key",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                ))
            }) {
                for (kind, scope_key, title, content) in rows.flatten() {
                    if kind == "outline" && scope_key == "book" && !core_synopsis.trim().is_empty() && content.trim() == core_synopsis.trim() {
                        let (title_count, _) = extract_snippets(&title, &re, 1);
                        if title_count == 0 {
                            continue;
                        }
                    }
                    let combined = format!("{title}\n{content}");
                    let (count, snippets) = extract_snippets(&combined, &re, 4);
                    if count == 0 {
                        continue;
                    }
                    total_matches += count;
                    let ch_num = scope_key
                        .strip_prefix("chapter:")
                        .and_then(|s| s.parse::<i64>().ok());
                    let (target_kind, label, sublabel) = if kind == "outline" {
                        ("outline", "大纲定稿".to_string(), "大纲构架")
                    } else if let Some(c) = ch_num {
                        ("blueprint", format!("第 {c} 章细纲定稿"), "细纲定稿")
                    } else {
                        ("blueprint", "全书细纲定稿".to_string(), "细纲定稿")
                    };
                    let mut item = json!({
                        "kind": target_kind,
                        "id": format!("variant-final:{kind}:{scope_key}"),
                        "label": label,
                        "sublabel": sublabel,
                        "matchCount": count,
                        "snippets": snippets,
                    });
                    if let Some(c) = ch_num {
                        item["chapterNumber"] = json!(c);
                    }
                    results.push(item);
                }
            }
        }

        if let Ok(mut stmt) = conn.prepare(
            "SELECT chapter_number, title, purpose, key_events, suspense_hook, user_guidance, notes
             FROM blueprints ORDER BY chapter_number ASC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                let ch: i64 = r.get(0)?;
                let title: String = r.get::<_, String>(1).unwrap_or_default();
                let combined = [
                    title.clone(),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                    r.get::<_, String>(4).unwrap_or_default(),
                    r.get::<_, String>(5).unwrap_or_default(),
                    r.get::<_, String>(6).unwrap_or_default(),
                ]
                .join("\n");
                Ok((ch, title, combined))
            }) {
                for (ch, title, combined) in rows.flatten() {
                    let (count, snippets) = extract_snippets(&combined, &re, 4);
                    if count > 0 {
                        total_matches += count;
                        let display = if title.trim().is_empty() {
                            format!("第 {ch} 章细纲")
                        } else {
                            format!("第 {ch} 章细纲 · {title}")
                        };
                        results.push(json!({
                            "kind": "blueprint",
                            "id": format!("blueprint:{ch}"),
                            "label": display,
                            "sublabel": "章节细纲",
                            "chapterNumber": ch,
                            "matchCount": count,
                            "snippets": snippets,
                        }));
                    }
                }
            }
        }

        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, title, author_intent FROM narrative_thread_plans ORDER BY id ASC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                ))
            }) {
                for (id, title, intent) in rows.flatten() {
                    let combined = format!("{title}\n{intent}");
                    let (count, snippets) = extract_snippets(&combined, &re, 4);
                    if count > 0 {
                        total_matches += count;
                        results.push(json!({
                            "kind": "outline",
                            "id": format!("thread:{id}"),
                            "label": format!("伏笔 · {title}"),
                            "sublabel": "伏笔安排",
                            "matchCount": count,
                            "snippets": snippets,
                        }));
                    }
                }
            }
        }
    }

    if scope.draft_variants {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT kind, scope_key, slot, title, content FROM creative_variants ORDER BY kind, scope_key, slot",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3).unwrap_or_default(),
                    r.get::<_, String>(4).unwrap_or_default(),
                ))
            }) {
                for (kind, scope_key, slot, title, content) in rows.flatten() {
                    let combined = format!("{title}\n{content}");
                    let (count, snippets) = extract_snippets(&combined, &re, 4);
                    if count > 0 {
                        total_matches += count;
                        let ch_num = scope_key
                            .strip_prefix("chapter:")
                            .and_then(|s| s.parse::<i64>().ok());
                        let (target_kind, label, sublabel) = match kind.as_str() {
                            "draft" => (
                                "draft-variant",
                                format!("第 {} 章 · 草稿{slot}", ch_num.unwrap_or(0)),
                                "草稿候选",
                            ),
                            "blueprint" => (
                                "blueprint",
                                ch_num
                                    .map(|c| format!("第 {c} 章 · 细纲{slot}"))
                                    .unwrap_or_else(|| format!("全书细纲 · 候选{slot}")),
                                "细纲候选",
                            ),
                            _ => ("outline", format!("大纲候选 {slot}"), "大纲候选"),
                        };
                        let mut item = json!({
                            "kind": target_kind,
                            "id": format!("variant:{kind}:{scope_key}:{slot}"),
                            "label": label,
                            "sublabel": sublabel,
                            "matchCount": count,
                            "snippets": snippets,
                        });
                        if let Some(c) = ch_num {
                            item["chapterNumber"] = json!(c);
                        }
                        results.push(item);
                    }
                }
            }
        }
    }

    if scope.characters {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT character_id, name, appearance, personality, background, abilities, motivation, arc, notes,
                    cs_location, cs_power_level, cs_physical_state, cs_mental_state, cs_key_items, cs_recent_events
             FROM characters WHERE COALESCE(retired, 0) = 0 ORDER BY rowid ASC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                let cid: String = r.get::<_, String>(0).unwrap_or_default();
                let name: String = r.get::<_, String>(1).unwrap_or_default();
                let combined = [
                    name.clone(),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                    r.get::<_, String>(4).unwrap_or_default(),
                    r.get::<_, String>(5).unwrap_or_default(),
                    r.get::<_, String>(6).unwrap_or_default(),
                    r.get::<_, String>(7).unwrap_or_default(),
                    r.get::<_, String>(8).unwrap_or_default(),
                    r.get::<_, String>(9).unwrap_or_default(),
                    r.get::<_, String>(10).unwrap_or_default(),
                    r.get::<_, String>(11).unwrap_or_default(),
                    r.get::<_, String>(12).unwrap_or_default(),
                    r.get::<_, String>(13).unwrap_or_default(),
                    r.get::<_, String>(14).unwrap_or_default(),
                ]
                .join("\n");
                Ok((cid, name, combined))
            }) {
                for (cid, name, combined) in rows.flatten() {
                    let (count, snippets) = extract_snippets(&combined, &re, 4);
                    if count > 0 {
                        total_matches += count;
                        results.push(json!({
                            "kind": "character",
                            "id": format!("character:{cid}"),
                            "label": name,
                            "sublabel": "人物卡片",
                            "characterId": cid,
                            "matchCount": count,
                            "snippets": snippets,
                        }));
                    }
                }
            }
        }

        if let Ok(mut stmt) = conn.prepare(
            "SELECT a.rowid, a.character_id, c.name, a.name
             FROM character_aliases a
             JOIN characters c ON c.character_id = a.character_id
             WHERE COALESCE(c.retired, 0) = 0
             ORDER BY a.rowid ASC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                ))
            }) {
                for (rowid, cid, char_name, alias) in rows.flatten() {
                    let (count, snippets) = extract_snippets(&alias, &re, 4);
                    if count > 0 {
                        total_matches += count;
                        results.push(json!({
                            "kind": "character",
                            "id": format!("character-alias:{cid}:{rowid}"),
                            "label": format!("{char_name}（别名：{alias}）"),
                            "sublabel": "人物别名",
                            "characterId": cid,
                            "matchCount": count,
                            "snippets": snippets,
                        }));
                    }
                }
            }
        }

        if let Ok(mut stmt) = conn.prepare(
            "SELECT relationship_id, source_character_id, source_display_snapshot, target_display_snapshot, relation
             FROM character_relationships ORDER BY rowid ASC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0).unwrap_or_default(),
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                    r.get::<_, String>(4).unwrap_or_default(),
                ))
            }) {
                for (rel_id, src_id, src_name, dst_name, relation) in rows.flatten() {
                    let (count, snippets) = extract_snippets(&relation, &re, 4);
                    if count > 0 {
                        total_matches += count;
                        results.push(json!({
                            "kind": "character",
                            "id": format!("character-rel:{rel_id}"),
                            "label": format!("{src_name} ↔ {dst_name}"),
                            "sublabel": "人物关系",
                            "characterId": src_id,
                            "matchCount": count,
                            "snippets": snippets,
                        }));
                    }
                }
            }
        }
    }

    let matched_targets = results.len();
    Ok(json!({
        "totalMatches": total_matches,
        "matchedTargets": matched_targets,
        "finalizedMatchCount": finalized_match_count,
        "results": results,
    }))
}

pub fn run_global_replace(conn: &Connection, req: &Value) -> Result<Value, String> {
    let query = req.get("query").and_then(|v| v.as_str()).unwrap_or("");
    let replacement = req.get("replacement").and_then(|v| v.as_str()).unwrap_or("");
    let is_regex = req.get("isRegex").and_then(|v| v.as_bool()).unwrap_or(false);
    let case_sensitive = req
        .get("caseSensitive")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let scope = parse_scope(req.get("scope"));

    let re = match compile_regex(query, is_regex, case_sensitive) {
        Ok(Some(r)) => r,
        Ok(None) => {
            return Ok(json!({
                "success": true,
                "replacedOccurrences": 0,
                "updatedTargets": 0,
                "skippedFinalizedCount": 0,
                "touchedResources": []
            }))
        }
        Err(err) => {
            return Ok(json!({
                "success": false,
                "replacedOccurrences": 0,
                "updatedTargets": 0,
                "skippedFinalizedCount": 0,
                "touchedResources": [],
                "error": err
            }))
        }
    };

    let mut replaced_occurrences = 0usize;
    let mut updated_targets = 0usize;
    let mut skipped_finalized_count = 0usize;
    let mut touched = HashSet::<&'static str>::new();

    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;

    if scope.prose {
        let tbl = draft_table_name(&tx);
        let mut drafts = Vec::new();
        let sql = format!(
            "SELECT d.id, d.content_id, d.chapter_number, d.status, c.body
             FROM {tbl} d
             JOIN contents c ON c.id = d.content_id
             WHERE d.status IS NOT 'deleted'
               AND d.id = (
                 SELECT d2.id FROM {tbl} d2
                 WHERE d2.chapter_number = d.chapter_number AND d2.status IS NOT 'deleted'
                 ORDER BY CASE WHEN d2.status = 'finalized' THEN 0 ELSE 1 END, d2.version DESC, d2.id DESC
                 LIMIT 1
               )"
        );
        if let Ok(mut stmt) = tx.prepare(&sql) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3).unwrap_or_else(|_| "draft".into()),
                    r.get::<_, String>(4).unwrap_or_default(),
                ))
            }) {
                drafts.extend(rows.flatten());
            }
        }
        for (draft_id, content_id, ch_num, status, body) in drafts {
            let is_fin = status == "finalized";
            let (next, count) = replace_with_regex(&body, &re, replacement, is_regex);
            if count == 0 {
                continue;
            }
            if is_fin && !scope.include_finalized {
                skipped_finalized_count += count;
                continue;
            }
            let wc = count_draft_units(&next);
            tx.execute("UPDATE contents SET body = ?1 WHERE id = ?2", params![next, content_id])
                .map_err(|e| e.to_string())?;
            tx.execute(
                &format!("UPDATE {tbl} SET word_count = ?1, updated_at = datetime('now') WHERE id = ?2"),
                params![wc, draft_id],
            )
            .map_err(|e| e.to_string())?;
            if is_fin {
                let hash = sha256_hex(&next);
                let _ = tx.execute(
                    "UPDATE finalization_outbox_all SET content_snapshot = ?1, content_hash = ?2, content_revision = content_revision + 1, updated_at = datetime('now') WHERE draft_id = ?3",
                    params![next, hash, draft_id],
                );
                let _ = tx.execute(
                    "UPDATE creative_variant_finalizations SET content = ?1 WHERE kind = 'draft' AND scope_key = ?2",
                    params![next, format!("chapter:{ch_num}")],
                );
            }
            replaced_occurrences += count;
            updated_targets += 1;
            touched.insert("drafts");
        }
    }

    if scope.outline_and_blueprints {
        let cols = [
            "premise",
            "worldbuilding",
            "synopsis",
            "core_outline",
            "world_setting",
            "protagonist_profile",
            "golden_finger",
            "global_guidance",
        ];
        for col in cols {
            let text: String = tx
                .query_row(
                    &format!("SELECT \"{col}\" FROM project_core WHERE id = 'main'"),
                    [],
                    |r| r.get(0),
                )
                .unwrap_or_default();
            let (next, count) = replace_with_regex(&text, &re, replacement, is_regex);
            if count > 0 {
                tx.execute(
                    &format!("UPDATE project_core SET \"{col}\" = ?1, updated_at = datetime('now') WHERE id = 'main'"),
                    [&next],
                )
                .map_err(|e| e.to_string())?;
                replaced_occurrences += count;
                updated_targets += 1;
                touched.insert("setup");
            }
        }

        let mut fin_variants = Vec::new();
        if let Ok(mut stmt) = tx.prepare(
            "SELECT kind, scope_key, title, content FROM creative_variant_finalizations WHERE kind IN ('outline', 'blueprint')",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                ))
            }) {
                fin_variants.extend(rows.flatten());
            }
        }
        for (kind, scope_key, title, content) in fin_variants {
            let (t2, c1) = replace_with_regex(&title, &re, replacement, is_regex);
            let (b2, c2) = replace_with_regex(&content, &re, replacement, is_regex);
            if c1 + c2 > 0 {
                tx.execute(
                    "UPDATE creative_variant_finalizations SET title = ?1, content = ?2 WHERE kind = ?3 AND scope_key = ?4",
                    params![t2, b2, kind, scope_key],
                )
                .map_err(|e| e.to_string())?;
                if kind == "outline" && scope_key == "book" {
                    let _ = tx.execute(
                        "UPDATE project_core SET synopsis = ?1, updated_at = datetime('now') WHERE id = 'main'",
                        [&b2],
                    );
                    touched.insert("setup");
                } else {
                    touched.insert("blueprints");
                }
                replaced_occurrences += c1 + c2;
                updated_targets += 1;
            }
        }

        let mut bps = Vec::new();
        if let Ok(mut stmt) = tx.prepare(
            "SELECT chapter_number, title, purpose, key_events, suspense_hook, user_guidance, notes FROM blueprints",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                    r.get::<_, String>(4).unwrap_or_default(),
                    r.get::<_, String>(5).unwrap_or_default(),
                    r.get::<_, String>(6).unwrap_or_default(),
                ))
            }) {
                bps.extend(rows.flatten());
            }
        }
        for (ch, title, purpose, key_events, hook, guidance, notes) in bps {
            let (t2, c1) = replace_with_regex(&title, &re, replacement, is_regex);
            let (p2, c2) = replace_with_regex(&purpose, &re, replacement, is_regex);
            let (k2, c3) = replace_with_regex(&key_events, &re, replacement, is_regex);
            let (h2, c4) = replace_with_regex(&hook, &re, replacement, is_regex);
            let (g2, c5) = replace_with_regex(&guidance, &re, replacement, is_regex);
            let (n2, c6) = replace_with_regex(&notes, &re, replacement, is_regex);
            let sum = c1 + c2 + c3 + c4 + c5 + c6;
            if sum > 0 {
                tx.execute(
                    "UPDATE blueprints SET title = ?1, purpose = ?2, key_events = ?3, suspense_hook = ?4, user_guidance = ?5, notes = ?6, updated_at = datetime('now') WHERE chapter_number = ?7",
                    params![t2, p2, k2, h2, g2, n2, ch],
                )
                .map_err(|e| e.to_string())?;
                replaced_occurrences += sum;
                updated_targets += 1;
                touched.insert("blueprints");
            }
        }

        let mut threads = Vec::new();
        if let Ok(mut stmt) = tx.prepare("SELECT id, title, author_intent FROM narrative_thread_plans") {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                ))
            }) {
                threads.extend(rows.flatten());
            }
        }
        for (id, title, intent) in threads {
            let (mut t2, mut c1) = replace_with_regex(&title, &re, replacement, is_regex);
            if c1 > 0 && t2.trim().is_empty() {
                t2 = title;
                c1 = 0;
            }
            let (i2, c2) = replace_with_regex(&intent, &re, replacement, is_regex);
            if c1 + c2 > 0 {
                tx.execute(
                    "UPDATE narrative_thread_plans SET title = ?1, author_intent = ?2, updated_at = datetime('now') WHERE id = ?3",
                    params![t2, i2, id],
                )
                .map_err(|e| e.to_string())?;
                replaced_occurrences += c1 + c2;
                updated_targets += 1;
                touched.insert("plot");
            }
        }
    }

    if scope.draft_variants {
        let mut variants = Vec::new();
        if let Ok(mut stmt) = tx.prepare("SELECT kind, scope_key, slot, title, content FROM creative_variants") {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3).unwrap_or_default(),
                    r.get::<_, String>(4).unwrap_or_default(),
                ))
            }) {
                variants.extend(rows.flatten());
            }
        }
        for (kind, scope_key, slot, title, content) in variants {
            let (t2, c1) = replace_with_regex(&title, &re, replacement, is_regex);
            let (b2, c2) = replace_with_regex(&content, &re, replacement, is_regex);
            if c1 + c2 > 0 {
                tx.execute(
                    "UPDATE creative_variants SET title = ?1, content = ?2, updated_at = datetime('now') WHERE kind = ?3 AND scope_key = ?4 AND slot = ?5",
                    params![t2, b2, kind, scope_key, slot],
                )
                .map_err(|e| e.to_string())?;
                replaced_occurrences += c1 + c2;
                updated_targets += 1;
                match kind.as_str() {
                    "outline" => {
                        touched.insert("setup");
                    }
                    "blueprint" => {
                        touched.insert("blueprints");
                    }
                    _ => {
                        touched.insert("drafts");
                    }
                }
            }
        }
    }

    if scope.characters {
        let mut chars = Vec::new();
        if let Ok(mut stmt) = tx.prepare(
            "SELECT character_id, name, appearance, personality, background, abilities, motivation, arc, notes,
                    cs_location, cs_power_level, cs_physical_state, cs_mental_state, cs_key_items, cs_recent_events
             FROM characters WHERE COALESCE(retired, 0) = 0",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0).unwrap_or_default(),
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                    r.get::<_, String>(4).unwrap_or_default(),
                    r.get::<_, String>(5).unwrap_or_default(),
                    r.get::<_, String>(6).unwrap_or_default(),
                    r.get::<_, String>(7).unwrap_or_default(),
                    r.get::<_, String>(8).unwrap_or_default(),
                    r.get::<_, String>(9).unwrap_or_default(),
                    r.get::<_, String>(10).unwrap_or_default(),
                    r.get::<_, String>(11).unwrap_or_default(),
                    r.get::<_, String>(12).unwrap_or_default(),
                    r.get::<_, String>(13).unwrap_or_default(),
                    r.get::<_, String>(14).unwrap_or_default(),
                ))
            }) {
                chars.extend(rows.flatten());
            }
        }
        let mut char_changed = false;
        for (cid, name, app, pers, bg, ab, mot, arc, notes, loc, pow, phy, men, itm, evt) in chars {
            let (mut n2, mut c1) = replace_with_regex(&name, &re, replacement, is_regex);
            if c1 > 0 && n2.trim().is_empty() {
                n2 = name;
                c1 = 0;
            }
            let (a2, c2) = replace_with_regex(&app, &re, replacement, is_regex);
            let (p2, c3) = replace_with_regex(&pers, &re, replacement, is_regex);
            let (b2, c4) = replace_with_regex(&bg, &re, replacement, is_regex);
            let (ab2, c5) = replace_with_regex(&ab, &re, replacement, is_regex);
            let (m2, c6) = replace_with_regex(&mot, &re, replacement, is_regex);
            let (ar2, c7) = replace_with_regex(&arc, &re, replacement, is_regex);
            let (no2, c8) = replace_with_regex(&notes, &re, replacement, is_regex);
            let (l2, c9) = replace_with_regex(&loc, &re, replacement, is_regex);
            let (pw2, c10) = replace_with_regex(&pow, &re, replacement, is_regex);
            let (ph2, c11) = replace_with_regex(&phy, &re, replacement, is_regex);
            let (mn2, c12) = replace_with_regex(&men, &re, replacement, is_regex);
            let (it2, c13) = replace_with_regex(&itm, &re, replacement, is_regex);
            let (ev2, c14) = replace_with_regex(&evt, &re, replacement, is_regex);
            let sum = c1 + c2 + c3 + c4 + c5 + c6 + c7 + c8 + c9 + c10 + c11 + c12 + c13 + c14;
            if sum > 0 {
                tx.execute(
                    "UPDATE characters SET name=?1, appearance=?2, personality=?3, background=?4, abilities=?5, motivation=?6, arc=?7, notes=?8,
                                           cs_location=?9, cs_power_level=?10, cs_physical_state=?11, cs_mental_state=?12, cs_key_items=?13, cs_recent_events=?14,
                                           updated_at = datetime('now') WHERE character_id = ?15",
                    params![n2, a2, p2, b2, ab2, m2, ar2, no2, l2, pw2, ph2, mn2, it2, ev2, cid],
                )
                .map_err(|e| e.to_string())?;
                if c1 > 0 && !cid.is_empty() {
                    let _ = tx.execute(
                        "UPDATE character_relationships SET target_display_snapshot = ?1 WHERE target_character_id = ?2",
                        params![n2, cid],
                    );
                    let _ = tx.execute(
                        "UPDATE character_relationships SET source_display_snapshot = ?1 WHERE source_character_id = ?2",
                        params![n2, cid],
                    );
                }
                replaced_occurrences += sum;
                updated_targets += 1;
                char_changed = true;
            }
        }

        let mut aliases = Vec::new();
        if let Ok(mut stmt) = tx.prepare(
            "SELECT a.rowid, a.name FROM character_aliases a
             JOIN characters c ON c.character_id = a.character_id
             WHERE COALESCE(c.retired, 0) = 0",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1).unwrap_or_default()))) {
                aliases.extend(rows.flatten());
            }
        }
        for (rowid, alias) in aliases {
            let (next, count) = replace_with_regex(&alias, &re, replacement, is_regex);
            if count > 0 && !next.trim().is_empty() {
                if let Ok(changed) = tx.execute(
                    "UPDATE OR IGNORE character_aliases SET name = ?1 WHERE rowid = ?2",
                    params![next, rowid],
                ) {
                    if changed > 0 {
                        replaced_occurrences += count;
                        updated_targets += 1;
                        char_changed = true;
                    }
                }
            }
        }

        let mut rels = Vec::new();
        if let Ok(mut stmt) = tx.prepare("SELECT relationship_id, relation FROM character_relationships") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0).unwrap_or_default(), r.get::<_, String>(1).unwrap_or_default()))) {
                rels.extend(rows.flatten());
            }
        }
        for (rel_id, relation) in rels {
            let (next, count) = replace_with_regex(&relation, &re, replacement, is_regex);
            if count > 0 && !next.trim().is_empty() {
                tx.execute(
                    "UPDATE character_relationships SET relation = ?1 WHERE relationship_id = ?2",
                    params![next, rel_id],
                )
                .map_err(|e| e.to_string())?;
                replaced_occurrences += count;
                updated_targets += 1;
                char_changed = true;
            }
        }

        if char_changed {
            let _ = tx.execute(
                "UPDATE character_identity_meta SET revision = revision + 1 WHERE id = 'main'",
                [],
            );
            touched.insert("characterCards");
        }
    }

    tx.commit().map_err(|e| e.to_string())?;

    let mut touched_vec: Vec<&str> = touched.into_iter().collect();
    touched_vec.sort();

    Ok(json!({
        "success": true,
        "replacedOccurrences": replaced_occurrences,
        "updatedTargets": updated_targets,
        "skippedFinalizedCount": skipped_finalized_count,
        "touchedResources": touched_vec,
    }))
}

pub fn handle(state: &AppState, channel: &str, args: &[Value]) -> Result<Value, String> {
    let inner = state.inner.lock().map_err(|e| e.to_string())?;
    let (proj, args) = inner.project_request(args)?;
    let req = args.first().cloned().unwrap_or_else(|| json!({}));
    match channel {
        "db:global-search" => run_global_search(&proj.db, &req),
        "db:global-replace" => run_global_replace(&proj.db, &req),
        _ => Err(format!("UNHANDLED_GLOBAL_SEARCH_CHANNEL:{channel}")),
    }
}
