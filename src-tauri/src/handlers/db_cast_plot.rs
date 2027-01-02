use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use tauri::AppHandle;
use uuid::Uuid;

use crate::handlers::db_core::{create_draft_record, draft_table_name, next_draft_version};
use crate::state::{count_draft_units, now_iso, now_sqlite, sha256_hex, AppState};

const UNSPECIFIED_END_CHAPTER: i64 = 999_999;

pub fn read_character_roster_snapshot(conn: &Connection) -> Value {
    let mut entries = Vec::new();
    let mut alias_map: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare("SELECT character_id, name FROM character_aliases ORDER BY valid_from ASC") {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0).unwrap_or_default(),
                r.get::<_, String>(1).unwrap_or_default(),
            ))
        }) {
            for (cid, alias) in rows.flatten() {
                if !cid.is_empty() && !alias.trim().is_empty() {
                    alias_map.entry(cid).or_default().push(alias);
                }
            }
        }
    }

    let mut rel_map: HashMap<String, Vec<Value>> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT source_character_id, target_character_id, target_display_snapshot, relation
         FROM character_relationships ORDER BY rowid ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0).unwrap_or_default(),
                r.get::<_, String>(1).unwrap_or_default(),
                r.get::<_, String>(2).unwrap_or_default(),
                r.get::<_, String>(3).unwrap_or_default(),
            ))
        }) {
            for (src, target_id, target_name, relation) in rows.flatten() {
                let mut rel = json!({
                    "target": target_name,
                    "relation": relation,
                });
                if !target_id.is_empty() {
                    rel["targetCharacterId"] = json!(target_id);
                }
                rel_map.entry(src).or_default().push(rel);
            }
        }
    }

    if let Ok(mut stmt) = conn.prepare(
        "SELECT character_id, name, role, gender, age, appearance, personality, background,
                abilities, motivation, relationships, arc, notes,
                cs_location, cs_power_level, cs_physical_state, cs_mental_state,
                cs_key_items, cs_recent_events, cs_updated_at_chapter, cs_provenance
         FROM characters WHERE retired = 0 ORDER BY rowid ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            let char_id: String = r.get::<_, String>(0).unwrap_or_default();
            let name: String = r.get::<_, String>(1).unwrap_or_default();
            let role: String = r.get::<_, String>(2).unwrap_or_else(|_| "supporting".into());
            let gender: String = r.get::<_, String>(3).unwrap_or_default();
            let age: String = r.get::<_, String>(4).unwrap_or_default();
            let appearance: String = r.get::<_, String>(5).unwrap_or_default();
            let personality: String = r.get::<_, String>(6).unwrap_or_default();
            let background: String = r.get::<_, String>(7).unwrap_or_default();
            let abilities: String = r.get::<_, String>(8).unwrap_or_default();
            let motivation: String = r.get::<_, String>(9).unwrap_or_default();
            let legacy_rel: String = r.get::<_, String>(10).unwrap_or_default();
            let arc: String = r.get::<_, String>(11).unwrap_or_default();
            let notes: String = r.get::<_, String>(12).unwrap_or_default();

            let cs_loc: String = r.get::<_, String>(13).unwrap_or_default();
            let cs_pow: String = r.get::<_, String>(14).unwrap_or_default();
            let cs_phy: String = r.get::<_, String>(15).unwrap_or_default();
            let cs_men: String = r.get::<_, String>(16).unwrap_or_default();
            let cs_itm: String = r.get::<_, String>(17).unwrap_or_default();
            let cs_evt: String = r.get::<_, String>(18).unwrap_or_default();
            let cs_ch: Option<i64> = r.get::<_, Option<i64>>(19).ok().flatten();
            let cs_prov_raw: String = r.get::<_, String>(20).unwrap_or_else(|_| "{}".into());

            let has_state = cs_ch.is_some()
                || !cs_loc.is_empty()
                || !cs_pow.is_empty()
                || !cs_phy.is_empty()
                || !cs_men.is_empty()
                || !cs_itm.is_empty()
                || !cs_evt.is_empty();

            let parsed_state = if has_state {
                let prov = serde_json::from_str::<Value>(&cs_prov_raw).unwrap_or_else(|_| json!({}));
                let mut st = json!({
                    "location": cs_loc,
                    "powerLevel": cs_pow,
                    "physicalState": cs_phy,
                    "mentalState": cs_men,
                    "keyItems": cs_itm,
                    "recentEvents": cs_evt,
                    "updatedAtChapter": cs_ch.unwrap_or(0),
                });
                if prov.is_object() && prov.as_object().map(|m| !m.is_empty()).unwrap_or(false) {
                    st["provenance"] = prov;
                }
                Some(st)
            } else {
                None
            };

            Ok((
                char_id,
                name,
                role,
                gender,
                age,
                appearance,
                personality,
                background,
                abilities,
                motivation,
                legacy_rel,
                arc,
                notes,
                parsed_state,
            ))
        }) {
            for (
                char_id,
                name,
                role,
                gender,
                age,
                appearance,
                personality,
                background,
                abilities,
                motivation,
                legacy_rel,
                arc,
                notes,
                parsed_state,
            ) in rows.flatten()
            {
                let rels = rel_map.remove(&char_id).unwrap_or_default();
                let mut entry = json!({
                    "characterId": char_id,
                    "name": name,
                    "role": role,
                    "gender": gender,
                    "age": age,
                    "appearance": appearance,
                    "personality": personality,
                    "background": background,
                    "abilities": abilities,
                    "motivation": motivation,
                    "relationships": rels,
                    "arc": arc,
                    "notes": notes,
                });
                if let Some(st) = parsed_state {
                    entry["currentState"] = st;
                }
                if !legacy_rel.trim().is_empty() {
                    entry["legacyRelationshipNotes"] = json!(legacy_rel);
                }
                entries.push(entry);
            }
        }
    }

    let identity_revision: i64 = conn
        .query_row(
            "SELECT revision FROM character_identity_meta WHERE id = 'main'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let revision = identity_revision.max(1);

    let mut md_lines = Vec::new();
    for e in &entries {
        let name = e.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let role = e.get("role").and_then(|v| v.as_str()).unwrap_or("");
        let personality = e.get("personality").and_then(|v| v.as_str()).unwrap_or("");
        md_lines.push(format!("### {name} ({role})\n{personality}"));
    }
    let rendered_markdown = md_lines.join("\n\n");
    let fact_json = serde_json::to_string(&entries).unwrap_or_default();
    let fact_hash = sha256_hex(&fact_json);
    let projection_hash = sha256_hex(&rendered_markdown);
    let status = if entries.is_empty() { "empty" } else { "ready" };
    let migration_state = if entries.is_empty() { "empty" } else { "ready" };

    let mut aliases_list = Vec::new();
    for (cid, list) in alias_map {
        for a in list {
            aliases_list.push(json!({ "characterId": cid, "name": a }));
        }
    }

    json!({
        "schemaVersion": 1,
        "revision": revision,
        "identityRevision": identity_revision,
        "aliases": aliases_list,
        "migrationState": migration_state,
        "status": status,
        "entries": entries,
        "renderedMarkdown": rendered_markdown,
        "projectionHash": projection_hash,
        "factHash": fact_hash,
        "nameOnlyFactHash": fact_hash,
    })
}

fn extract_cs_fields(entry: &Value) -> (String, String, String, String, String, String, Option<i64>, String) {
    let cs = entry.get("currentState").and_then(|v| v.as_object());
    let s = |k: &str| {
        cs.and_then(|m| m.get(k))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let ch = cs.and_then(|m| m.get("updatedAtChapter")).and_then(|v| v.as_i64());
    let prov = cs
        .and_then(|m| m.get("provenance"))
        .map(|v| serde_json::to_string(v).unwrap_or_else(|_| "{}".into()))
        .unwrap_or_else(|| "{}".into());
    (
        s("location"),
        s("powerLevel"),
        s("physicalState"),
        s("mentalState"),
        s("keyItems"),
        s("recentEvents"),
        ch,
        prov,
    )
}

pub fn commit_character_roster(conn: &Connection, req: &Value) -> Result<Value, String> {
    let entries = req
        .get("entries")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let op_id = req
        .get("operationId")
        .and_then(|v| v.as_str())
        .map(String::from)
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM character_relationships", [])
        .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM characters", [])
        .map_err(|e| e.to_string())?;

    let mut created = Vec::new();
    let mut resolved_ids: Vec<(String, Value)> = Vec::new();
    let mut name_to_id: HashMap<String, String> = HashMap::new();

    for entry in &entries {
        let raw_id = entry
            .get("characterId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let char_id = if raw_id.is_empty() || raw_id.starts_with("draft:") {
            let new_id = Uuid::new_v4().to_string();
            if !raw_id.is_empty() {
                created.push(json!({ "selectionKey": raw_id, "characterId": new_id }));
            }
            new_id
        } else {
            raw_id
        };
        let name = entry
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if !name.is_empty() {
            name_to_id.insert(name.to_lowercase(), char_id.clone());
        }
        resolved_ids.push((char_id, entry.clone()));
    }

    // Pass 1: insert all characters so foreign keys on character_relationships succeed
    for (char_id, entry) in &resolved_ids {
        let name = entry.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let role = entry
            .get("role")
            .and_then(|v| v.as_str())
            .unwrap_or("supporting");
        let gender = entry.get("gender").and_then(|v| v.as_str()).unwrap_or("");
        let age = entry.get("age").and_then(|v| v.as_str()).unwrap_or("");
        let appearance = entry.get("appearance").and_then(|v| v.as_str()).unwrap_or("");
        let personality = entry
            .get("personality")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let background = entry.get("background").and_then(|v| v.as_str()).unwrap_or("");
        let abilities = entry.get("abilities").and_then(|v| v.as_str()).unwrap_or("");
        let motivation = entry.get("motivation").and_then(|v| v.as_str()).unwrap_or("");
        let legacy_rel = entry
            .get("legacyRelationshipNotes")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let arc = entry.get("arc").and_then(|v| v.as_str()).unwrap_or("");
        let notes = entry.get("notes").and_then(|v| v.as_str()).unwrap_or("");
        let (cs_loc, cs_pow, cs_phy, cs_men, cs_itm, cs_evt, cs_ch, cs_prov) =
            extract_cs_fields(entry);

        tx.execute(
            "INSERT INTO characters (character_id, name, role, gender, age, appearance, personality,
                                     background, abilities, motivation, relationships, arc, notes,
                                     cs_location, cs_power_level, cs_physical_state, cs_mental_state,
                                     cs_key_items, cs_recent_events, cs_updated_at_chapter, cs_provenance, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, datetime('now'))",
            params![
                char_id,
                name,
                role,
                gender,
                age,
                appearance,
                personality,
                background,
                abilities,
                motivation,
                legacy_rel,
                arc,
                notes,
                cs_loc,
                cs_pow,
                cs_phy,
                cs_men,
                cs_itm,
                cs_evt,
                cs_ch,
                cs_prov
            ],
        )
        .map_err(|e| e.to_string())?;
    }

    // Pass 2: insert relationships referencing inserted character_ids
    let valid_ids: std::collections::HashSet<&str> =
        resolved_ids.iter().map(|(id, _)| id.as_str()).collect();
    for (char_id, entry) in &resolved_ids {
        let src_name = entry.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if let Some(rels) = entry.get("relationships").and_then(|v| v.as_array()) {
            for rel in rels {
                let target = rel.get("target").and_then(|v| v.as_str()).unwrap_or("").trim();
                let relation = rel.get("relation").and_then(|v| v.as_str()).unwrap_or("").trim();
                if target.is_empty() && relation.is_empty() {
                    continue;
                }
                let target_id = rel
                    .get("targetCharacterId")
                    .and_then(|v| v.as_str())
                    .filter(|s| valid_ids.contains(*s))
                    .map(String::from)
                    .or_else(|| name_to_id.get(&target.to_lowercase()).cloned());
                if let Some(tid) = target_id {
                    let rel_id = Uuid::new_v4().to_string();
                    tx.execute(
                        "INSERT INTO character_relationships (relationship_id, source_character_id, target_character_id, relation, source_display_snapshot, target_display_snapshot)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![rel_id, char_id, tid, relation, src_name, target],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }
    }

    let next_rev: i64 = tx
        .query_row(
            "SELECT revision FROM character_identity_meta WHERE id = 'main'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        + 1;
    let payload_hash = sha256_hex(&serde_json::to_string(&entries).unwrap_or_default());

    tx.execute(
        "INSERT INTO character_identity_meta (id, revision, legacy_count)
         VALUES ('main', ?1, 0)
         ON CONFLICT(id) DO UPDATE SET revision = excluded.revision",
        params![next_rev],
    )
    .map_err(|e| e.to_string())?;

    tx.commit().map_err(|e| e.to_string())?;

    let snapshot = read_character_roster_snapshot(conn);
    Ok(json!({
        "success": true,
        "receipt": {
            "created": created,
            "operationId": op_id,
            "payloadHash": payload_hash,
            "revision": next_rev,
            "idempotent": false,
            "snapshot": snapshot
        }
    }))
}

pub fn upsert_single_character_from_mcp(conn: &Connection, data: &Value) -> Result<Value, String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let res = upsert_single_character_in_tx(&tx, data)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(res)
}

fn upsert_single_character_in_tx(conn: &Connection, data: &Value) -> Result<Value, String> {
    let name = data
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if name.is_empty() {
        return Err("CHARACTER_NAME_REQUIRED".into());
    }
    let roster=read_character_roster_snapshot(conn);
    let existing=roster["entries"].as_array().and_then(|entries|entries.iter().find(|c|
        c["name"].as_str().is_some_and(|n|n.trim().eq_ignore_ascii_case(&name))));
    let char_id=existing.and_then(|c|c["characterId"].as_str()).map(str::to_string).unwrap_or_else(||Uuid::new_v4().to_string());
    // Missing fields are unchanged. Only an explicit relationship list replaces edges.
    let mut merged=existing.cloned().unwrap_or_else(||json!({}));
    merged.as_object_mut().unwrap().remove("relationships");
    if !data["currentState"].is_object() {merged.as_object_mut().unwrap().remove("currentState");}
    for (k,v) in data.as_object().ok_or("INVALID_CHARACTER")? {
        if k=="currentState" && v.is_object() && merged[k].is_object(){
            merged[k].as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
        }else if !v.is_null(){merged[k]=v.clone();}
    }
    let data=&merged;
    let role = data
        .get("role")
        .and_then(|v| v.as_str())
        .unwrap_or("supporting");
    let gender = data.get("gender").and_then(|v| v.as_str()).unwrap_or("");
    let age = data.get("age").and_then(|v| v.as_str()).unwrap_or("");
    let appearance = data.get("appearance").and_then(|v| v.as_str()).unwrap_or("");
    let personality = data
        .get("personality")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let background = data.get("background").and_then(|v| v.as_str()).unwrap_or("");
    let abilities = data.get("abilities").and_then(|v| v.as_str()).unwrap_or("");
    let motivation = data.get("motivation").and_then(|v| v.as_str()).unwrap_or("");
    let arc = data.get("arc").and_then(|v| v.as_str()).unwrap_or("");
    let notes = data.get("notes").and_then(|v| v.as_str()).unwrap_or("");
    let has_cs = data.get("currentState").and_then(|v| v.as_object()).is_some();
    let (cs_loc, cs_pow, cs_phy, cs_men, cs_itm, cs_evt, cs_ch, cs_prov) = extract_cs_fields(data);

    let updated = if has_cs {
        conn.execute(
            "UPDATE characters
             SET name = ?1, role = ?2, gender = ?3, age = ?4, appearance = ?5, personality = ?6,
                 background = ?7, abilities = ?8, motivation = ?9, arc = ?10, notes = ?11,
                 cs_location = ?12, cs_power_level = ?13, cs_physical_state = ?14, cs_mental_state = ?15,
                 cs_key_items = ?16, cs_recent_events = ?17, cs_updated_at_chapter = ?18, cs_provenance = ?19,
                 updated_at = datetime('now')
             WHERE character_id = ?20",
            params![
                name, role, gender, age, appearance, personality, background, abilities, motivation,
                arc, notes, cs_loc, cs_pow, cs_phy, cs_men, cs_itm, cs_evt, cs_ch, cs_prov, char_id
            ],
        )
        .map_err(|e| e.to_string())?
    } else {
        conn.execute(
            "UPDATE characters
             SET name = ?1, role = ?2, gender = ?3, age = ?4, appearance = ?5, personality = ?6,
                 background = ?7, abilities = ?8, motivation = ?9, arc = ?10, notes = ?11,
                 updated_at = datetime('now')
             WHERE character_id = ?12",
            params![
                name, role, gender, age, appearance, personality, background, abilities, motivation,
                arc, notes, char_id
            ],
        )
        .map_err(|e| e.to_string())?
    };

    if updated == 0 {
        conn.execute(
            "INSERT INTO characters (character_id, name, role, gender, age, appearance, personality,
                                     background, abilities, motivation, relationships, arc, notes,
                                     cs_location, cs_power_level, cs_physical_state, cs_mental_state,
                                     cs_key_items, cs_recent_events, cs_updated_at_chapter, cs_provenance, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, '', ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, datetime('now'))",
            params![
                char_id, name, role, gender, age, appearance, personality, background, abilities,
                motivation, arc, notes, cs_loc, cs_pow, cs_phy, cs_men, cs_itm, cs_evt, cs_ch, cs_prov
            ],
        )
        .map_err(|e| e.to_string())?;
    }

    if let Some(rels) = data.get("relationships").and_then(|v| v.as_array()) {
        conn.execute(
            "DELETE FROM character_relationships WHERE source_character_id = ?1",
            [&char_id],
        ).map_err(|e|e.to_string())?;
        for rel in rels {
            let target = rel.get("target").and_then(|v| v.as_str()).unwrap_or("").trim();
            let relation = rel.get("relation").and_then(|v| v.as_str()).unwrap_or("").trim();
            if target.is_empty() || relation.is_empty() {return Err("INVALID_RELATIONSHIP".into())}
            let target_id: Option<String> = conn
                .query_row(
                    "SELECT character_id FROM characters WHERE lower(trim(name)) = lower(trim(?1)) LIMIT 1",
                    [target],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten();
            if let Some(tid) = target_id {
                let rel_id = Uuid::new_v4().to_string();
                conn.execute(
                    "INSERT INTO character_relationships (relationship_id, source_character_id, target_character_id, relation, source_display_snapshot, target_display_snapshot)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![rel_id, char_id, tid, relation, name, target],
                ).map_err(|e|e.to_string())?;
            } else { return Err("RELATIONSHIP_TARGET_NOT_FOUND".into()); }
        }
    }

    conn.execute(
        "UPDATE character_identity_meta SET revision = revision + 1 WHERE id = 'main'",
        [],
    )
    .map_err(|e| e.to_string())?;

    Ok(json!({ "success": true, "characterId": char_id, "name": name }))
}

/// UI and MCP use the same evidence check. Retried confirmations return the original row.
pub(crate) fn confirm_thread_event(conn: &Connection, input: &Value) -> Result<Value, String> {
    let plan = input["planId"].as_i64().ok_or("INVALID_PLAN_ID")?;
    let draft = input["draftId"].as_i64().ok_or("INVALID_DRAFT_ID")?;
    let kind = match input["type"].as_str() {
        Some(t @ ("planted" | "progressing" | "resolved" | "abandoned")) => t,
        _ => return Err("INVALID_THREAD_EVENT_TYPE".into()),
    };
    let evidence = input["evidence"].as_str().unwrap_or_default().trim();
    let reason = input["reason"].as_str().unwrap_or_default();
    let tx = conn.unchecked_transaction().map_err(|e|e.to_string())?;
    let (chapter, title, body): (i64, String, String) = tx.query_row(
        "SELECT d.chapter_number,coalesce(b.title,''),c.body FROM drafts d
         JOIN contents c ON c.id=d.content_id LEFT JOIN blueprints b ON b.chapter_number=d.chapter_number
         WHERE d.id=?1 AND d.status='finalized' AND EXISTS(SELECT 1 FROM narrative_thread_plans WHERE id=?2)",
        params![draft,plan], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))
    ).optional().map_err(|e|e.to_string())?.ok_or("NARRATIVE_THREAD_EVIDENCE_NOT_IN_SOURCE")?;
    let compact = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    if evidence.is_empty() || evidence.chars().count() > 240 || !compact(&body).contains(&compact(evidence)) {
        return Err("NARRATIVE_THREAD_EVIDENCE_NOT_IN_SOURCE".into());
    }
    tx.execute(
        "INSERT INTO narrative_thread_confirmations_all (plan_id,draft_id,event_type,evidence,reason)
         VALUES (?1,?2,?3,?4,?5) ON CONFLICT(plan_id,draft_id,event_type,evidence) DO NOTHING",
        params![plan,draft,kind,evidence,reason]
    ).map_err(|e|e.to_string())?;
    let result = tx.query_row(
        "SELECT id,reason,created_at FROM narrative_thread_confirmations_all
         WHERE plan_id=?1 AND draft_id=?2 AND event_type=?3 AND evidence=?4",
        params![plan,draft,kind,evidence], |r| Ok(json!({
            "id":r.get::<_,i64>(0)?,"planId":plan,"draftId":draft,"type":kind,"evidence":evidence,
            "reason":r.get::<_,String>(1)?,"chapterNumber":chapter,"chapterTitle":title,"createdAt":r.get::<_,String>(2)?
        }))
    ).map_err(|e|e.to_string())?;
    tx.commit().map_err(|e|e.to_string())?;
    Ok(result)
}

pub fn list_narrative_threads(conn: &Connection) -> Vec<Value> {
    let tbl = draft_table_name(conn);
    let max_finalized: i64 = conn
        .query_row(
            &format!("SELECT COALESCE(MAX(chapter_number), 0) FROM {tbl} WHERE status = 'finalized'"),
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let mut events_by_plan: HashMap<i64, Vec<Value>> = HashMap::new();
    let ev_sql = format!(
        "SELECT c.id, c.plan_id, c.draft_id, c.event_type, c.evidence, c.reason, c.created_at,
                d.chapter_number, COALESCE(b.title, '')
         FROM narrative_thread_confirmations_all c
         JOIN {tbl} d ON d.id = c.draft_id AND d.status = 'finalized'
         LEFT JOIN blueprints b ON b.chapter_number = d.chapter_number
         ORDER BY d.chapter_number ASC, c.id ASC"
    );
    if let Ok(mut stmt) = conn.prepare(&ev_sql) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(1)?,
                json!({
                    "id": r.get::<_, i64>(0)?,
                    "planId": r.get::<_, i64>(1)?,
                    "draftId": r.get::<_, i64>(2)?,
                    "type": r.get::<_, String>(3).unwrap_or_else(|_| "planted".into()),
                    "evidence": r.get::<_, String>(4).unwrap_or_default(),
                    "reason": r.get::<_, String>(5).unwrap_or_default(),
                    "createdAt": r.get::<_, String>(6).unwrap_or_default(),
                    "chapterNumber": r.get::<_, i64>(7).unwrap_or(0),
                    "chapterTitle": r.get::<_, String>(8).unwrap_or_default(),
                }),
            ))
        }) {
            for (pid, ev) in rows.flatten() {
                events_by_plan.entry(pid).or_default().push(ev);
            }
        }
    }

    let mut assigns_by_plan: HashMap<i64, Vec<Value>> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT plan_id, chapter_number, kind, note FROM narrative_thread_assignments ORDER BY chapter_number ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                json!({
                    "chapterNumber": r.get::<_, i64>(1)?,
                    "kind": r.get::<_, String>(2).unwrap_or_else(|_| "advance".into()),
                    "note": r.get::<_, String>(3).unwrap_or_default(),
                }),
            ))
        }) {
            for (pid, item) in rows.flatten() {
                assigns_by_plan.entry(pid).or_default().push(item);
            }
        }
    }

    let mut threads = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id, title, type, target_start_chapter, target_end_chapter, author_intent, created_at, updated_at
         FROM narrative_thread_plans ORDER BY target_start_chapter ASC, id ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1).unwrap_or_default(),
                r.get::<_, String>(2).unwrap_or_else(|_| "foreshadowing".into()),
                r.get::<_, i64>(3).unwrap_or(1),
                r.get::<_, i64>(4).unwrap_or(UNSPECIFIED_END_CHAPTER),
                r.get::<_, String>(5).unwrap_or_default(),
                r.get::<_, String>(6).unwrap_or_default(),
                r.get::<_, String>(7).unwrap_or_default(),
            ))
        }) {
            for (id, title, kind, start_ch, end_ch, intent, created_at, updated_at) in rows.flatten() {
                let events = events_by_plan.remove(&id).unwrap_or_default();
                let assignments = assigns_by_plan.remove(&id).unwrap_or_default();
                let status = events
                    .last()
                    .and_then(|e| e.get("type").and_then(|v| v.as_str()))
                    .unwrap_or("planned")
                    .to_string();
                let last_ch = events
                    .last()
                    .and_then(|e| e.get("chapterNumber").and_then(|v| v.as_i64()))
                    .unwrap_or(start_ch);
                let terminal = status == "resolved" || status == "abandoned";
                let dormant_chapters = if terminal || max_finalized <= last_ch {
                    0
                } else {
                    max_finalized - last_ch
                };
                let overdue = !terminal && end_ch < UNSPECIFIED_END_CHAPTER && max_finalized > end_ch;

                threads.push(json!({
                    "id": id,
                    "title": title,
                    "type": kind,
                    "targetStartChapter": start_ch,
                    "targetEndChapter": end_ch,
                    "authorIntent": intent,
                    "status": status,
                    "dormantChapters": dormant_chapters,
                    "overdue": overdue,
                    "events": events,
                    "assignments": assignments,
                    "createdAt": created_at,
                    "updatedAt": updated_at,
                }));
            }
        }
    }
    threads
}

/// Accept compact Agent tracks as well as full snapshots. Old books are normalized in
/// memory only. Reject malformed nested values before they reach the timeline renderer.
pub(crate) fn normalize_plot(mut snapshot: Value) -> Result<Value, &'static str> {
    const BAD: &str = "INVALID_PLOT_SNAPSHOT";
    let positive = |v: &Value| v.as_u64().is_some_and(|n| n>0 && n<=9_007_199_254_740_991);
    let tracks = snapshot["tracks"].as_array_mut().filter(|a| !a.is_empty()).ok_or(BAD)?;
    let mut ids = std::collections::HashSet::new();
    for (idx,track) in tracks.iter_mut().enumerate() {
        let start = track["startChapter"].as_u64().filter(|n| *n>0).ok_or(BAD)?;
        let end = track["endChapter"].as_u64().filter(|n| *n>=start && *n<=9_007_199_254_740_991).ok_or(BAD)?;
        if !track["title"].as_str().is_some_and(|s| !s.trim().is_empty()) {return Err(BAD)}
        let obj = track.as_object_mut().ok_or(BAD)?;
        let id = obj.entry("id").or_insert_with(|| json!(format!("track-{}",idx+1)));
        if !ids.insert(id.as_str().filter(|s| !s.is_empty()).ok_or(BAD)?.to_owned()) {return Err(BAD)}
        obj.entry("role").or_insert_with(|| if idx==0 {json!("main")} else {json!("subplot")});
        obj.entry("summary").or_insert(json!(""));
        let events = obj.entry("events").or_insert_with(|| json!([])).as_array_mut().ok_or(BAD)?;
        for event in events {
            if !event["chapterNumber"].as_u64().is_some_and(|n| (start..=end).contains(&n)) ||
                !event["summary"].as_str().is_some_and(|s| !s.trim().is_empty()) {return Err(BAD)}
            let ev=event.as_object_mut().ok_or(BAD)?;
            if !matches!(ev.entry("status").or_insert(json!("planned")).as_str(),Some("planned"|"occurred")) {return Err(BAD)}
            let sources=ev.entry("sources").or_insert_with(|| json!([])).as_array().ok_or(BAD)?;
            for source in sources {
                let valid = match source["type"].as_str() {
                    Some("blueprint") => positive(&source["chapterNumber"]),
                    Some("finalized-chapter") => positive(&source["chapterNumber"]) && positive(&source["draftId"]),
                    Some("narrative-thread") => positive(&source["planId"]),
                    _ => false,
                };
                if !valid {return Err(BAD)}
            }
        }
    }
    Ok(snapshot)
}

pub fn read_plot_tree_bundle(conn: &Connection) -> Value {
    let (writing_language, synopsis, snapshot_raw): (String, String, String) = conn
        .query_row(
            "SELECT writing_language, synopsis, plot_tree_snapshot FROM project_core WHERE id = 'main'",
            [],
            |r| {
                Ok((
                    r.get::<_, String>(0).unwrap_or_else(|_| "zh-CN".into()),
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                ))
            },
        )
        .unwrap_or_else(|_| ("zh-CN".into(), String::new(), String::new()));

    let mut blueprints = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT chapter_number, title, purpose, key_events FROM blueprints ORDER BY chapter_number ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok(json!({
                "chapterNumber": r.get::<_, i64>(0)?,
                "title": r.get::<_, String>(1).unwrap_or_default(),
                "purpose": r.get::<_, String>(2).unwrap_or_default(),
                "keyEvents": r.get::<_, String>(3).unwrap_or_default(),
            }))
        }) {
            blueprints.extend(rows.flatten());
        }
    }

    let tbl = draft_table_name(conn);
    let mut finalized_chapters = Vec::new();
    let fin_sql = format!(
        "SELECT d.id, d.chapter_number, COALESCE(b.title, ''), COALESCE(s.chapter_notes, '')
         FROM {tbl} d
         LEFT JOIN blueprints b ON b.chapter_number = d.chapter_number
         LEFT JOIN summary_snapshots_all s ON s.draft_id = d.id
         WHERE d.status = 'finalized'
         ORDER BY d.chapter_number ASC"
    );
    if let Ok(mut stmt) = conn.prepare(&fin_sql) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok(json!({
                "draftId": r.get::<_, i64>(0)?,
                "chapterNumber": r.get::<_, i64>(1)?,
                "title": r.get::<_, String>(2).unwrap_or_default(),
                "summary": r.get::<_, String>(3).unwrap_or_default(),
            }))
        }) {
            finalized_chapters.extend(rows.flatten());
        }
    }

    let narrative_threads = list_narrative_threads(conn);
    let revision_basis = json!({
        "synopsis": synopsis,
        "blueprints": blueprints,
        "finalizedChapters": finalized_chapters,
        "narrativeThreads": narrative_threads,
    });
    let source_revision = sha256_hex(&serde_json::to_string(&revision_basis).unwrap_or_default());

    let (snapshot, invalid) = if snapshot_raw.trim().is_empty() {
        (Value::Null, false)
    } else {
        match serde_json::from_str::<Value>(&snapshot_raw).ok().and_then(|v| normalize_plot(v).ok()) {
            Some(v) => (v, false),
            _ => (Value::Null, true),
        }
    };

    let mut out = json!({
        "writingLanguage": writing_language,
        "synopsis": { "content": synopsis },
        "blueprints": blueprints,
        "finalizedChapters": finalized_chapters,
        "narrativeThreads": narrative_threads,
        "sourceRevision": source_revision,
        "snapshot": snapshot,
    });
    if invalid {
        out["storedSnapshotInvalid"] = json!(true);
    }
    out
}

fn avatar_dir(root: &Path) -> PathBuf {
    root.join(".ai-novel").join("avatars")
}

pub fn read_character_identity_snapshot(conn: &Connection) -> Value {
    let revision: i64 = conn
        .query_row(
            "SELECT revision FROM character_identity_meta WHERE id = 'main'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let mut characters = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT character_id, name, role, gender, age, appearance, personality, background,
                abilities, motivation, arc, notes, retired, identity_revision, static_provenance
         FROM characters ORDER BY rowid ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            let prov_raw: String = r.get::<_, String>(14).unwrap_or_else(|_| "{}".into());
            let prov: Value = serde_json::from_str(&prov_raw).unwrap_or_else(|_| json!({}));
            Ok(json!({
                "characterId": r.get::<_, String>(0).unwrap_or_default(),
                "fields": {
                    "name": r.get::<_, String>(1).unwrap_or_default(),
                    "role": r.get::<_, String>(2).unwrap_or_else(|_| "supporting".into()),
                    "gender": r.get::<_, String>(3).unwrap_or_default(),
                    "age": r.get::<_, String>(4).unwrap_or_default(),
                    "appearance": r.get::<_, String>(5).unwrap_or_default(),
                    "personality": r.get::<_, String>(6).unwrap_or_default(),
                    "background": r.get::<_, String>(7).unwrap_or_default(),
                    "abilities": r.get::<_, String>(8).unwrap_or_default(),
                    "motivation": r.get::<_, String>(9).unwrap_or_default(),
                    "arc": r.get::<_, String>(10).unwrap_or_default(),
                    "notes": r.get::<_, String>(11).unwrap_or_default(),
                },
                "retired": r.get::<_, i64>(12).unwrap_or(0) != 0,
                "revision": r.get::<_, i64>(13).unwrap_or(0),
                "provenance": prov,
            }))
        }) {
            characters.extend(rows.flatten());
        }
    }

    let mut aliases = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT character_id, name, source_key, valid_from, valid_through FROM character_aliases ORDER BY valid_from ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok(json!({
                "characterId": r.get::<_, String>(0).unwrap_or_default(),
                "name": r.get::<_, String>(1).unwrap_or_default(),
                "sourceKey": r.get::<_, String>(2).unwrap_or_default(),
                "validFrom": r.get::<_, i64>(3).unwrap_or(0),
                "validThrough": r.get::<_, Option<i64>>(4).ok().flatten(),
            }))
        }) {
            aliases.extend(rows.flatten());
        }
    }

    let mut relationships = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT relationship_id, source_character_id, target_character_id, relation FROM character_relationships ORDER BY rowid ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok(json!({
                "relationshipId": r.get::<_, String>(0).unwrap_or_default(),
                "sourceCharacterId": r.get::<_, String>(1).unwrap_or_default(),
                "targetCharacterId": r.get::<_, String>(2).unwrap_or_default(),
                "relation": r.get::<_, String>(3).unwrap_or_default(),
            }))
        }) {
            relationships.extend(rows.flatten());
        }
    }

    json!({
        "revision": revision,
        "characters": characters,
        "aliases": aliases,
        "relationships": relationships,
    })
}

fn detect_image_mime(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.len() >= 8 && bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(("image/png", "png"));
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some(("image/jpeg", "jpg"));
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(("image/webp", "webp"));
    }
    None
}

fn sanitize_avatar_id(id: &str) -> Option<String> {
    let clean: String = id
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

fn compute_restore_mode(conn: &Connection, chapter_number: i64, draft_id: i64) -> &'static str {
    let tbl = draft_table_name(conn);
    let has_active_final: bool = conn
        .query_row(
            &format!(
                "SELECT 1 FROM {tbl} WHERE chapter_number = ?1 AND status = 'finalized' LIMIT 1"
            ),
            [chapter_number],
            |_| Ok(true),
        )
        .unwrap_or(false);
    if has_active_final {
        return "as-history";
    }
    let has_outbox: bool = conn
        .query_row(
            "SELECT 1 FROM finalization_outbox_all WHERE draft_id = ?1 LIMIT 1",
            [draft_id],
            |_| Ok(true),
        )
        .unwrap_or(false);
    if has_outbox {
        "into-gap"
    } else {
        "reopen-as-draft"
    }
}

pub fn commit_finalization(conn: &Connection, req: &Value) -> Result<Value, String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let result = commit_finalization_in_transaction(&tx, req)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(result)
}

pub(crate) fn commit_finalization_in_transaction(conn: &Connection, req: &Value) -> Result<Value, String> {
    let draft_id = req.get("draftId").and_then(|v| v.as_i64()).unwrap_or(0);
    let tbl = draft_table_name(conn);
    let info: Option<(i64, i64, String)> = conn
        .query_row(
            &format!(
                "SELECT d.chapter_number, d.content_id, c.body
                 FROM {tbl} d JOIN contents c ON c.id = d.content_id WHERE d.id = ?1 AND d.status IS NOT 'deleted'"
            ),
            [draft_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((ch_num, content_id, existing_body)) = info else {
        return Ok(json!({ "success": false, "committed": false, "error": "DRAFT_NOT_FOUND" }));
    };

    let body = req
        .get("content")
        .and_then(|v| v.as_str())
        .map(String::from)
        .unwrap_or(existing_body);
    let content_revision = req
        .get("contentRevision")
        .and_then(|v| v.as_i64())
        .unwrap_or(1)
        .max(1);
    let wc = count_draft_units(&body);
    let ch_title: String = req
        .get("chapterTitle")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            conn.query_row(
                "SELECT title FROM blueprints WHERE chapter_number = ?1",
                [ch_num],
                |r| r.get::<_, String>(0),
            )
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("第{ch_num}章"))
        });

    let fin_id = Uuid::new_v4().to_string();
    let content_hash = sha256_hex(&body);
    let target_file = format!("Chapter_{ch_num}.md");
    let now = now_sqlite();

    let tx = conn;
    tx.execute("UPDATE contents SET body = ?1 WHERE id = ?2", params![body, content_id])
        .map_err(|e| e.to_string())?;
    tx.execute(
        &format!(
            "UPDATE {tbl} SET status = 'superseded', updated_at = datetime('now')
             WHERE chapter_number = ?1 AND status = 'finalized' AND id != ?2"
        ),
        params![ch_num, draft_id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        &format!(
            "UPDATE {tbl} SET status = 'finalized', word_count = ?1, updated_at = datetime('now') WHERE id = ?2"
        ),
        params![wc, draft_id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO finalization_outbox_all (finalization_id, draft_id, chapter_number, chapter_title, content_hash, content_revision, content_snapshot, target_file_name, publication_status, published_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'published', ?9, ?9, ?9)
         ON CONFLICT(draft_id) DO UPDATE SET
           chapter_title = excluded.chapter_title,
           content_hash = excluded.content_hash,
           content_revision = excluded.content_revision,
           content_snapshot = excluded.content_snapshot,
           publication_status = 'published',
           published_at = excluded.published_at,
           updated_at = excluded.updated_at",
        params![fin_id, draft_id, ch_num, ch_title, content_hash, content_revision, body, target_file, now],
    )
    .map_err(|e| e.to_string())?;

    let scope = format!("chapter:{ch_num}");
    let slot: Option<i64> = tx.query_row(
        "SELECT slot FROM creative_variants WHERE kind='draft' AND scope_key=?1 AND content=?2 ORDER BY slot LIMIT 1",
        params![scope,body], |r|r.get(0)).optional().map_err(|e|e.to_string())?;
    super::db_core::finalize_variant(tx, &json!({"kind":"draft","scopeKey":scope,
        "sourceSlot":slot,"title":ch_title,"content":body}))?;

    let stored_fin_id: String = tx
        .query_row(
            "SELECT finalization_id FROM finalization_outbox_all WHERE draft_id = ?1",
            [draft_id],
            |r| r.get(0),
        )
        .unwrap_or(fin_id);


    Ok(json!({
        "success": true,
        "committed": true,
        "finalizationId": stored_fin_id,
        "draftId": draft_id,
        "chapterNumber": ch_num,
        "contentHash": content_hash,
        "contentRevision": content_revision,
        "publicationStatus": "published",
    }))
}

pub fn retry_finalization(conn: &Connection, arg: Option<&Value>) -> Result<Value, String> {
    let fin_id = arg
        .and_then(|v| v.as_str().or_else(|| v.get("finalizationId").and_then(|s| s.as_str())))
        .unwrap_or("")
        .trim();
    if fin_id.is_empty() {
        return Ok(json!({ "success": false, "committed": false, "error": "FINALIZATION_ID_REQUIRED" }));
    }
    let row: Option<(i64, i64, String, i64)> = conn
        .query_row(
            "SELECT draft_id, chapter_number, content_hash, content_revision FROM finalization_outbox_all WHERE finalization_id = ?1",
            [fin_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((draft_id, ch_num, content_hash, content_revision)) = row else {
        return Ok(json!({ "success": false, "committed": false, "error": "FINALIZATION_NOT_FOUND" }));
    };
    let now = now_sqlite();
    conn.execute(
        "UPDATE finalization_outbox_all SET publication_status = 'published', last_error = '', published_at = ?1, updated_at = ?1 WHERE finalization_id = ?2",
        params![now, fin_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(json!({
        "success": true,
        "committed": true,
        "finalizationId": fin_id,
        "draftId": draft_id,
        "chapterNumber": ch_num,
        "contentHash": content_hash,
        "contentRevision": content_revision,
        "publicationStatus": "published",
    }))
}

pub fn reopen_chapter(conn: &Connection, req: &Value) -> Result<Value, String> {
    let tbl = draft_table_name(conn);
    let ch_opt = req.get("chapterNumber").and_then(|v| v.as_i64());
    let draft_opt = req
        .get("initialDraftId")
        .or_else(|| req.get("draftId"))
        .and_then(|v| v.as_i64());

    let source_row: Option<(i64, i64, String, Option<String>)> = if let Some(ch_num) = ch_opt {
        conn.query_row(
            &format!(
                "SELECT d.id, d.chapter_number, c.body, fo.finalization_id
                 FROM {tbl} d
                 JOIN contents c ON c.id = d.content_id
                 LEFT JOIN finalization_outbox_all fo ON fo.draft_id = d.id
                 WHERE d.chapter_number = ?1 AND d.status = 'finalized'
                 ORDER BY d.version DESC, d.id DESC LIMIT 1"
            ),
            [ch_num],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
    } else if let Some(did) = draft_opt {
        conn.query_row(
            &format!(
                "SELECT d.id, d.chapter_number, c.body, fo.finalization_id
                 FROM {tbl} d
                 JOIN contents c ON c.id = d.content_id
                 LEFT JOIN finalization_outbox_all fo ON fo.draft_id = d.id
                 WHERE d.id = ?1 AND d.status IS NOT 'deleted'"
            ),
            [did],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
    } else {
        None
    };

    let Some((fin_draft_id, ch_num, body, fin_id)) = source_row else {
        return Ok(json!({ "success": false, "error": "FINALIZED_DRAFT_NOT_FOUND" }));
    };

    // Reuse an already-open working reopen draft for this chapter if one exists.
    let existing_open: Option<(i64, i64)> = conn
        .query_row(
            &format!(
                "SELECT id, version FROM {tbl}
                 WHERE chapter_number = ?1 AND status IN ('draft','reviewed','revised') AND source = 'rewrite'
                 ORDER BY version DESC, id DESC LIMIT 1"
            ),
            [ch_num],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some((existing_id, existing_ver)) = existing_open {
        return Ok(json!({
            "success": true,
            "created": false,
            "draftId": existing_id,
            "version": existing_ver,
        }));
    }

    let ver = next_draft_version(conn, ch_num);
    let new_id = create_draft_record(conn, ch_num, "rewrite", &body)?;
    let dep = json!([{
        "chapterNumber": ch_num,
        "draftId": fin_draft_id,
        "finalizationId": fin_id,
        "contentHash": sha256_hex(&body),
    }]);
    let _ = conn.execute(
        &format!("UPDATE {tbl} SET source_dependencies = ?1 WHERE id = ?2"),
        params![dep.to_string(), new_id],
    );
    let _ = conn.execute(
        "UPDATE book_extras SET data = ?1 WHERE key = ?2 AND data = ?3",
        params![new_id.to_string(), format!("manuscript:chapter:{ch_num}"), fin_draft_id.to_string()],
    );

    Ok(json!({
        "success": true,
        "created": true,
        "draftId": new_id,
        "version": ver,
    }))
}

pub fn delete_finalized_chapter(conn: &Connection, req: &Value) -> Result<Value, String> {
    let draft_id = req.get("draftId").and_then(|v| v.as_i64()).unwrap_or(0);
    let tbl = draft_table_name(conn);
    let row: Option<(i64, String, String, String, String)> = conn
        .query_row(
            &format!(
                "SELECT d.chapter_number,
                        COALESCE(NULLIF(trim(fo.chapter_title), ''), NULLIF(trim(b.title), ''), ''),
                        COALESCE(fo.finalization_id, ''),
                        COALESCE(fo.target_file_name, ''),
                        COALESCE(fo.knowledge_document_id, '')
                 FROM {tbl} d
                 LEFT JOIN finalization_outbox_all fo ON fo.draft_id = d.id
                 LEFT JOIN blueprints b ON b.chapter_number = d.chapter_number
                 WHERE d.id = ?1 AND d.status IS NOT 'deleted'"
            ),
            [draft_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((ch_num, ch_title, fin_id, target_file, kb_doc_id)) = row else {
        return Ok(json!({ "success": false, "committed": false, "error": "DRAFT_NOT_FOUND" }));
    };

    let op_id = Uuid::new_v4().to_string();
    let now = now_iso();
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute(
        &format!(
            "UPDATE {tbl} SET status = 'deleted', deletion_id = ?1, deleted_from_status = 'finalized', deleted_at = ?2, updated_at = datetime('now') WHERE id = ?3"
        ),
        params![op_id, now, draft_id],
    )
    .map_err(|e| e.to_string())?;
    let _ = tx.execute(
        "DELETE FROM book_extras WHERE key = ?1 AND data = ?2",
        params![format!("manuscript:chapter:{ch_num}"), draft_id.to_string()],
    );
    let _ = tx.execute(
        "INSERT OR REPLACE INTO chapter_deletion_operations
         (operation_id, draft_id, chapter_number, chapter_title, finalization_id, target_file_name, knowledge_document_id,
          post_process_run_ids, manuscript_status, manuscript_error, knowledge_status, knowledge_error,
          legacy_knowledge_authorization, legacy_knowledge_authorized_at, status, attempt_count, created_at, updated_at, completed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '[]', 'completed', '', 'completed', '', 'not_required', '', 'completed', 1, ?8, ?8, ?8)",
        params![op_id, draft_id, ch_num, ch_title, fin_id, target_file, kb_doc_id, now],
    );
    tx.commit().map_err(|e| e.to_string())?;

    Ok(json!({
        "success": true,
        "committed": true,
        "operation": {
            "operationId": op_id,
            "draftId": draft_id,
            "chapterNumber": ch_num,
            "chapterTitle": ch_title,
            "finalizationId": fin_id,
            "targetFileName": target_file,
            "knowledgeDocumentId": kb_doc_id,
            "postProcessRunIds": [],
            "manuscriptStatus": "completed",
            "manuscriptError": "",
            "knowledgeStatus": "completed",
            "knowledgeError": "",
            "legacyKnowledgeAuthorization": "not_required",
            "legacyKnowledgeAuthorizedAt": "",
            "status": "completed",
            "attemptCount": 1,
            "createdAt": now,
            "updatedAt": now,
            "completedAt": now,
        }
    }))
}

pub fn list_trashed_chapters(conn: &Connection) -> Result<Value, String> {
    let tbl = draft_table_name(conn);
    let sql = format!(
        "SELECT d.id, d.chapter_number, d.word_count, d.deletion_id, d.deleted_at,
                COALESCE(NULLIF(trim(fo.chapter_title), ''), NULLIF(trim(b.title), ''), '')
         FROM {tbl} d
         LEFT JOIN finalization_outbox_all fo ON fo.draft_id = d.id
         LEFT JOIN blueprints b ON b.chapter_number = d.chapter_number
         WHERE d.status = 'deleted'
         ORDER BY d.deleted_at DESC, d.id DESC"
    );
    let mut grouped: Vec<(String, i64, i64, String, String, i64, i64)> = Vec::new();
    let mut index_by_del: HashMap<String, usize> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(&sql) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2).unwrap_or(0),
                r.get::<_, String>(3).unwrap_or_default(),
                r.get::<_, String>(4).unwrap_or_default(),
                r.get::<_, String>(5).unwrap_or_default(),
            ))
        }) {
            for (draft_id, ch_num, wc, raw_del_id, deleted_at, title) in rows.flatten() {
                let del_id = if raw_del_id.is_empty() {
                    format!("del-{draft_id}")
                } else {
                    raw_del_id
                };
                if let Some(&idx) = index_by_del.get(&del_id) {
                    grouped[idx].6 += 1;
                } else {
                    index_by_del.insert(del_id.clone(), grouped.len());
                    grouped.push((del_id, draft_id, ch_num, title, deleted_at, wc, 1));
                }
            }
        }
    }

    let entries: Vec<Value> = grouped
        .into_iter()
        .map(|(del_id, draft_id, ch_num, title, deleted_at, wc, version_count)| {
            let mode = compute_restore_mode(conn, ch_num, draft_id);
            json!({
                "deletionId": del_id,
                "draftId": draft_id,
                "chapterNumber": ch_num,
                "chapterTitle": title,
                "deletedAt": deleted_at,
                "wordCount": wc,
                "versionCount": version_count,
                "cleanup": "completed",
                "restoreMode": mode,
            })
        })
        .collect();
    Ok(json!({ "success": true, "entries": entries, "damaged": [] }))
}

pub fn restore_trashed_chapter(conn: &Connection, req: &Value) -> Result<Value, String> {
    let draft_id = req.get("draftId").and_then(|v| v.as_i64()).unwrap_or(0);
    let deletion_id = req.get("deletionId").and_then(|v| v.as_str()).unwrap_or("");
    let expected_mode = req.get("expectedMode").and_then(|v| v.as_str());
    let tbl = draft_table_name(conn);

    let row: Option<(i64, i64, String)> = if draft_id > 0 {
        conn.query_row(
            &format!("SELECT id, chapter_number, status FROM {tbl} WHERE id = ?1"),
            [draft_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
    } else {
        conn.query_row(
            &format!("SELECT id, chapter_number, status FROM {tbl} WHERE deletion_id = ?1 LIMIT 1"),
            [deletion_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
    };

    let Some((did, ch_num, status)) = row else {
        return Ok(json!({ "success": false, "error": "TRASH_ENTRY_NOT_FOUND" }));
    };
    if status != "deleted" {
        return Ok(json!({
            "success": true,
            "outcome": "already-restored",
            "chapterNumber": ch_num,
            "draftId": did,
        }));
    }

    let live_mode = compute_restore_mode(conn, ch_num, did);
    if let Some(exp) = expected_mode {
        if !exp.is_empty() && exp != live_mode {
            return Ok(json!({ "success": false, "error": "CHAPTER_RESTORE_MODE_CHANGED" }));
        }
    }

    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let target_status = if live_mode == "into-gap" { "finalized" } else { "draft" };
    tx.execute(
        &format!(
            "UPDATE {tbl} SET status = ?1, deletion_id = '', deleted_from_status = '', deleted_at = '', updated_at = datetime('now') WHERE id = ?2"
        ),
        params![target_status, did],
    )
    .map_err(|e| e.to_string())?;
    if !deletion_id.is_empty() {
        let _ = tx.execute(
            "DELETE FROM chapter_deletion_operations WHERE operation_id = ?1",
            [deletion_id],
        );
    }
    let fin_id: String = tx
        .query_row(
            "SELECT finalization_id FROM finalization_outbox_all WHERE draft_id = ?1",
            [did],
            |r| r.get(0),
        )
        .unwrap_or_default();
    tx.commit().map_err(|e| e.to_string())?;

    match live_mode {
        "into-gap" => Ok(json!({
            "success": true,
            "outcome": "restored",
            "chapterNumber": ch_num,
            "draftId": did,
            "finalizationId": fin_id,
            "publicationStatus": "published",
        })),
        "as-history" => Ok(json!({
            "success": true,
            "outcome": "restored-as-history",
            "chapterNumber": ch_num,
            "draftId": did,
        })),
        _ => Ok(json!({
            "success": true,
            "outcome": "reopened-as-draft",
            "chapterNumber": ch_num,
            "draftId": did,
            "created": false,
        })),
    }
}

pub fn purge_trash(conn: &Connection, req: &Value) -> Result<Value, String> {
    let tbl = draft_table_name(conn);
    let mut purged = Vec::new();
    let mut already_gone = Vec::new();

    if req.get("all").and_then(|v| v.as_bool()).unwrap_or(false)
        || req.get("purgeAll").and_then(|v| v.as_bool()).unwrap_or(false)
    {
        if let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT DISTINCT COALESCE(NULLIF(deletion_id, ''), 'del-' || id) FROM {tbl} WHERE status = 'deleted'"
        )) {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                purged.extend(rows.flatten());
            }
        }
        conn.execute(&format!("DELETE FROM {tbl} WHERE status = 'deleted'"), [])
            .map_err(|e| e.to_string())?;
        let _ = conn.execute("DELETE FROM chapter_deletion_operations", []);
        return Ok(json!({
            "success": true,
            "purged": purged,
            "alreadyGone": already_gone,
        }));
    }

    if let Some(ids) = req.get("deletionIds").and_then(|v| v.as_array()) {
        for v in ids {
            let Some(del_id) = v.as_str() else { continue };
            let n = if let Some(raw_id) = del_id.strip_prefix("del-").and_then(|s| s.parse::<i64>().ok()) {
                conn.execute(
                    &format!("DELETE FROM {tbl} WHERE id = ?1 AND status = 'deleted'"),
                    [raw_id],
                )
                .map_err(|e| e.to_string())?
            } else {
                conn.execute(
                    &format!("DELETE FROM {tbl} WHERE deletion_id = ?1 AND status = 'deleted'"),
                    [del_id],
                )
                .map_err(|e| e.to_string())?
            };
            let _ = conn.execute(
                "DELETE FROM chapter_deletion_operations WHERE operation_id = ?1",
                [del_id],
            );
            if n > 0 {
                purged.push(del_id.to_string());
            } else {
                already_gone.push(del_id.to_string());
            }
        }
        return Ok(json!({
            "success": true,
            "purged": purged,
            "alreadyGone": already_gone,
        }));
    }

    if let Some(draft_id) = req.get("draftId").and_then(|v| v.as_i64()) {
        let n = conn
            .execute(
                &format!("DELETE FROM {tbl} WHERE id = ?1 AND status = 'deleted'"),
                [draft_id],
            )
            .map_err(|e| e.to_string())?;
        if n > 0 {
            purged.push(format!("del-{draft_id}"));
        } else {
            already_gone.push(format!("del-{draft_id}"));
        }
    } else if let Some(del_id) = req.get("deletionId").and_then(|v| v.as_str()) {
        let n = conn
            .execute(
                &format!("DELETE FROM {tbl} WHERE deletion_id = ?1 AND status = 'deleted'"),
                [del_id],
            )
            .map_err(|e| e.to_string())?;
        if n > 0 {
            purged.push(del_id.to_string());
        } else {
            already_gone.push(del_id.to_string());
        }
    }

    Ok(json!({
        "success": true,
        "purged": purged,
        "alreadyGone": already_gone,
    }))
}

pub async fn handle(
    _app: &AppHandle,
    state: &AppState,
    channel: &str,
    args: &[Value],
) -> Result<Value, String> {
    let inner = state.inner.lock().map_err(|e| e.to_string())?;
    let (proj, args) = inner.project_request(args)?;
    handle_db(&proj.db, &proj.root_path, channel, args)
}

pub(crate) fn handle_db(
    conn: &Connection,
    root_path: &Path,
    channel: &str,
    args: &[Value],
) -> Result<Value, String> {
    match channel {
        "character-identity:read" => Ok(read_character_identity_snapshot(conn)),
        "character-proposal:stage" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let proposal_id = req
                .get("proposalId")
                .or_else(|| req.get("id"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(String::from)
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            let ch = req.get("chapterNumber").and_then(|v| v.as_i64());
            let payload_json = serde_json::to_string(&req).unwrap_or_else(|_| "{}".into());
            let now = now_sqlite();
            conn.execute(
                "INSERT INTO character_proposals (proposal_id, chapter_number, status, payload_json, created_at, updated_at)
                 VALUES (?1, ?2, 'pending', ?3, ?4, ?4)
                 ON CONFLICT(proposal_id) DO UPDATE SET payload_json = excluded.payload_json, status = 'pending', updated_at = excluded.updated_at",
                params![proposal_id, ch, payload_json, now],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "proposalId": proposal_id, "status": "pending" }))
        }
        "character-proposal:list-pending-finalized" => {
            let mut stmt = conn
                .prepare(
                    "SELECT proposal_id, chapter_number, status, payload_json, created_at, updated_at
                     FROM character_proposals WHERE status = 'pending' ORDER BY created_at DESC",
                )
                .map_err(|e| e.to_string())?;
            let rows: Vec<Value> = stmt
                .query_map([], |r| {
                    let payload: Value = serde_json::from_str(&r.get::<_, String>(3).unwrap_or_else(|_| "{}".into()))
                        .unwrap_or_else(|_| json!({}));
                    Ok(json!({
                        "proposalId": r.get::<_, String>(0)?,
                        "chapterNumber": r.get::<_, Option<i64>>(1).ok().flatten(),
                        "status": r.get::<_, String>(2).unwrap_or_else(|_| "pending".into()),
                        "payload": payload,
                        "createdAt": r.get::<_, String>(4).unwrap_or_default(),
                        "updatedAt": r.get::<_, String>(5).unwrap_or_default(),
                    }))
                })
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            Ok(Value::Array(rows))
        }
        "character-proposal:read" | "character-proposal:read-pending-finalized" => {
            let proposal_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let row = conn
                .query_row(
                    "SELECT proposal_id, chapter_number, status, payload_json, created_at, updated_at
                     FROM character_proposals WHERE proposal_id = ?1",
                    [proposal_id],
                    |r| {
                        let payload: Value = serde_json::from_str(&r.get::<_, String>(3).unwrap_or_else(|_| "{}".into()))
                            .unwrap_or_else(|_| json!({}));
                        Ok(json!({
                            "proposalId": r.get::<_, String>(0)?,
                            "chapterNumber": r.get::<_, Option<i64>>(1).ok().flatten(),
                            "status": r.get::<_, String>(2).unwrap_or_else(|_| "pending".into()),
                            "payload": payload,
                            "createdAt": r.get::<_, String>(4).unwrap_or_default(),
                            "updatedAt": r.get::<_, String>(5).unwrap_or_default(),
                        }))
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(row.unwrap_or(Value::Null))
        }
        "character-proposal:approve" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let proposal_id = req
                .get("proposalId")
                .and_then(|v| v.as_str())
                .or_else(|| args.first().and_then(|v| v.as_str()))
                .unwrap_or("")
                .trim();
            if proposal_id.is_empty() {
                return Ok(json!({ "success": false, "error": "PROPOSAL_ID_REQUIRED" }));
            }
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            if let Some(entries) = req.get("entries").and_then(|v| v.as_array()) {
                for entry in entries {
                    upsert_single_character_in_tx(&tx, entry)?;
                }
            }
            let changed = tx
                .execute(
                    "UPDATE character_proposals SET status = 'approved', updated_at = datetime('now') WHERE proposal_id = ?1",
                    [proposal_id],
                )
                .map_err(|e| e.to_string())?;
            if changed == 0 {
                return Ok(json!({ "success": false, "error": "PROPOSAL_NOT_FOUND" }));
            }
            tx.commit().map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "proposalId": proposal_id, "status": "approved" }))
        }
        "character-proposal:cancel" => {
            let proposal_id = args
                .first()
                .and_then(|v| v.as_str().or_else(|| v.get("proposalId").and_then(|s| s.as_str())))
                .unwrap_or("")
                .trim();
            if proposal_id.is_empty() {
                return Ok(json!({ "success": false, "error": "PROPOSAL_ID_REQUIRED" }));
            }
            let changed = conn
                .execute(
                    "UPDATE character_proposals SET status = 'cancelled', updated_at = datetime('now') WHERE proposal_id = ?1",
                    [proposal_id],
                )
                .map_err(|e| e.to_string())?;
            if changed == 0 {
                return Ok(json!({ "success": false, "error": "PROPOSAL_NOT_FOUND" }));
            }
            Ok(json!({ "success": true, "proposalId": proposal_id, "status": "cancelled" }))
        }
        "finalized-character:read-context" => {
            let ch = args.first().and_then(|v| v.as_i64()).unwrap_or(1);
            let roster = read_character_roster_snapshot(conn);
            let mut stmt = conn
                .prepare(
                    "SELECT event_id, subject_id, subject_name, target_id, target_name, aspect, value, effective_chapter
                     FROM character_continuity_events WHERE effective_chapter <= ?1 ORDER BY effective_chapter ASC",
                )
                .map_err(|e| e.to_string())?;
            let events: Vec<Value> = stmt
                .query_map([ch], |r| {
                    Ok(json!({
                        "eventId": r.get::<_, String>(0)?,
                        "subjectId": r.get::<_, String>(1).unwrap_or_default(),
                        "subjectName": r.get::<_, String>(2).unwrap_or_default(),
                        "targetId": r.get::<_, Option<String>>(3).ok().flatten(),
                        "targetName": r.get::<_, Option<String>>(4).ok().flatten(),
                        "aspect": r.get::<_, String>(5).unwrap_or_default(),
                        "value": r.get::<_, String>(6).unwrap_or_default(),
                        "effectiveChapter": r.get::<_, i64>(7).unwrap_or(0),
                    }))
                })
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            Ok(json!({ "chapterNumber": ch, "roster": roster, "events": events }))
        }
        "finalized-character:list-relation-candidates" | "finalized-character:list-state-candidates" => {
            let kind = if channel.contains("relation") { "relation" } else { "state" };
            let mut stmt = conn
                .prepare(
                    "SELECT candidate_id, chapter_number, draft_id, status, payload_json, created_at, updated_at
                     FROM finalized_character_candidates WHERE kind = ?1 AND status = 'pending' ORDER BY chapter_number ASC, created_at ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows: Vec<Value> = stmt
                .query_map([kind], |r| {
                    let payload: Value = serde_json::from_str(&r.get::<_, String>(4).unwrap_or_else(|_| "{}".into()))
                        .unwrap_or_else(|_| json!({}));
                    Ok(json!({
                        "candidateId": r.get::<_, String>(0)?,
                        "kind": kind,
                        "chapterNumber": r.get::<_, i64>(1).unwrap_or(0),
                        "draftId": r.get::<_, Option<i64>>(2).ok().flatten(),
                        "status": r.get::<_, String>(3).unwrap_or_else(|_| "pending".into()),
                        "payload": payload,
                        "createdAt": r.get::<_, String>(5).unwrap_or_default(),
                        "updatedAt": r.get::<_, String>(6).unwrap_or_default(),
                    }))
                })
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            Ok(Value::Array(rows))
        }
        "finalized-character:read-state-candidate" => {
            let cid = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let row = conn
                .query_row(
                    "SELECT candidate_id, chapter_number, draft_id, status, payload_json, created_at, updated_at
                     FROM finalized_character_candidates WHERE candidate_id = ?1 AND kind = 'state'",
                    [cid],
                    |r| {
                        let payload: Value = serde_json::from_str(&r.get::<_, String>(4).unwrap_or_else(|_| "{}".into()))
                            .unwrap_or_else(|_| json!({}));
                        Ok(json!({
                            "candidateId": r.get::<_, String>(0)?,
                            "kind": "state",
                            "chapterNumber": r.get::<_, i64>(1).unwrap_or(0),
                            "draftId": r.get::<_, Option<i64>>(2).ok().flatten(),
                            "status": r.get::<_, String>(3).unwrap_or_else(|_| "pending".into()),
                            "payload": payload,
                            "createdAt": r.get::<_, String>(5).unwrap_or_default(),
                            "updatedAt": r.get::<_, String>(6).unwrap_or_default(),
                        }))
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(row.unwrap_or(Value::Null))
        }
        "finalized-character:decide-relation-candidate" | "finalized-character:decide-state-candidate" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let candidate_id = req
                .get("candidateId")
                .and_then(|v| v.as_str())
                .or_else(|| args.first().and_then(|v| v.as_str()))
                .unwrap_or("")
                .trim();
            if candidate_id.is_empty() {
                return Ok(json!({ "success": false, "error": "CANDIDATE_ID_REQUIRED" }));
            }
            let decision = req
                .get("decision")
                .and_then(|v| v.as_str())
                .or_else(|| args.get(1).and_then(|v| v.as_str()))
                .unwrap_or("approved");
            let status = if decision == "reject" || decision == "rejected" || decision == "dismiss" {
                "rejected"
            } else {
                "approved"
            };
            let changed = conn
                .execute(
                    "UPDATE finalized_character_candidates SET status = ?1, updated_at = datetime('now') WHERE candidate_id = ?2",
                    params![status, candidate_id],
                )
                .map_err(|e| e.to_string())?;
            if changed == 0 {
                return Ok(json!({ "success": false, "error": "CANDIDATE_NOT_FOUND" }));
            }
            Ok(json!({ "success": true, "candidateId": candidate_id, "status": status }))
        }
        "db:character-get-all" => {
            let snap = read_character_roster_snapshot(conn);
            Ok(snap.get("entries").cloned().unwrap_or_else(|| json!([])))
        }
        "db:character-roster-read" => Ok(read_character_roster_snapshot(conn)),
        "db:character-roster-commit" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            commit_character_roster(conn, &req)
        }
        "db:character-continuity-nodes" | "db:character-continuity-preflight-nodes" => {
            let max_ch = args.first().and_then(|v| v.as_i64()).unwrap_or(i64::MAX);
            let mut stmt = conn
                .prepare(
                    "SELECT event_id, subject_id, subject_name, target_id, target_name, aspect, value, effective_chapter, draft_id
                     FROM character_continuity_events
                     WHERE effective_chapter <= ?1
                     ORDER BY effective_chapter ASC, rowid ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows: Vec<Value> = stmt
                .query_map([max_ch], |r| {
                    Ok(json!({
                        "eventId": r.get::<_, String>(0)?,
                        "subjectId": r.get::<_, String>(1).unwrap_or_default(),
                        "subjectName": r.get::<_, String>(2).unwrap_or_default(),
                        "targetId": r.get::<_, Option<String>>(3).ok().flatten(),
                        "targetName": r.get::<_, Option<String>>(4).ok().flatten(),
                        "aspect": r.get::<_, String>(5).unwrap_or_default(),
                        "value": r.get::<_, String>(6).unwrap_or_default(),
                        "effectiveChapter": r.get::<_, i64>(7).unwrap_or(0),
                        "draftId": r.get::<_, Option<i64>>(8).ok().flatten(),
                    }))
                })
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            Ok(Value::Array(rows))
        }
        "db:character-continuity-timeline" => {
            let cid = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let mut stmt = conn
                .prepare(
                    "SELECT event_id, subject_id, subject_name, target_id, target_name, aspect, value, effective_chapter, draft_id
                     FROM character_continuity_events
                     WHERE subject_id = ?1 OR target_id = ?1
                     ORDER BY effective_chapter ASC, rowid ASC",
                )
                .map_err(|e| e.to_string())?;
            let entries: Vec<Value> = stmt
                .query_map([cid], |r| {
                    Ok(json!({
                        "eventId": r.get::<_, String>(0)?,
                        "subjectId": r.get::<_, String>(1).unwrap_or_default(),
                        "subjectName": r.get::<_, String>(2).unwrap_or_default(),
                        "targetId": r.get::<_, Option<String>>(3).ok().flatten(),
                        "targetName": r.get::<_, Option<String>>(4).ok().flatten(),
                        "aspect": r.get::<_, String>(5).unwrap_or_default(),
                        "value": r.get::<_, String>(6).unwrap_or_default(),
                        "effectiveChapter": r.get::<_, i64>(7).unwrap_or(0),
                        "draftId": r.get::<_, Option<i64>>(8).ok().flatten(),
                    }))
                })
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            Ok(json!({ "characterId": cid, "entries": entries }))
        }
        "db:blueprint-relationship-hints" => {
            let mut hints = serde_json::Map::new();
            let mut rels = Vec::new();
            if let Ok(mut stmt) = conn.prepare(
                "SELECT source_display_snapshot, target_display_snapshot, relation FROM character_relationships",
            ) {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0).unwrap_or_default(),
                        r.get::<_, String>(1).unwrap_or_default(),
                        r.get::<_, String>(2).unwrap_or_default(),
                    ))
                }) {
                    rels.extend(rows.flatten());
                }
            }
            if let Ok(mut stmt) = conn.prepare("SELECT chapter_number, characters FROM blueprints ORDER BY chapter_number ASC") {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1).unwrap_or_else(|_| "[]".into())))
                }) {
                    for (ch, chars_json) in rows.flatten() {
                        let names: Vec<String> = serde_json::from_str(&chars_json).unwrap_or_default();
                        let mut ch_rels = Vec::new();
                        for (src, dst, rel) in &rels {
                            if names.iter().any(|n| n == src) && names.iter().any(|n| n == dst) {
                                ch_rels.push(json!({ "source": src, "target": dst, "relation": rel }));
                            }
                        }
                        if !ch_rels.is_empty() {
                            hints.insert(ch.to_string(), Value::Array(ch_rels));
                        }
                    }
                }
            }
            Ok(Value::Object(hints))
        }

        "character-avatar:choose" | "character-avatar:commit" | "character-avatar:remove" =>
            Err("IMAGE_AGENT_ONLY".into()),
        "character-avatar:read-batch" => {
            let ids = args
                .first()
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let dir = avatar_dir(root_path);
            let mut avatars = Vec::new();
            for v in ids {
                let Some(cid) = v.as_str() else { continue };
                if let Ok((bytes, rev)) = conn.query_row(
                    "SELECT jpeg, revision FROM book_images WHERE kind='avatar' AND owner_id=?1 AND length(jpeg)<=1048576",
                    [cid], |r| Ok((r.get::<_, Vec<u8>>(0)?,r.get::<_,i64>(1)?))) {
                    avatars.push(json!({"characterId":cid,"assetRevision":rev,"mime":"image/jpeg",
                        "base64":base64::engine::general_purpose::STANDARD.encode(bytes)}));
                    continue;
                }
                let Some(safe_id) = sanitize_avatar_id(cid) else {
                    continue;
                };
                for ext in ["png", "jpg", "webp"] {
                    let path = dir.join(format!("{safe_id}.{ext}"));
                    let imported = conn.query_row("SELECT data FROM legacy_attachments WHERE name=?1 AND length(data)<=4194304",
                        [format!(".ai-novel/avatars/{safe_id}.{ext}")], |r|r.get::<_,Vec<u8>>(0)).ok();
                    if let Some(bytes) = imported.or_else(||fs::read(&path).ok()) {
                        let Some((actual_mime, _)) = detect_image_mime(&bytes) else { continue };
                        let rev = fs::metadata(&path)
                            .and_then(|m| m.modified())
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_millis() as i64)
                            .unwrap_or(1);
                        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                        avatars.push(json!({
                            "characterId": cid,
                            "assetRevision": rev,
                            "mime": actual_mime,
                            "base64": b64
                        }));
                        break;
                    }
                }
            }
            Ok(json!({ "success": true, "avatars": avatars }))
        }
        // ===== Narrative threads & plot tree =====
        "db:narrative-thread-list" | "db:narrative-thread-list-relevant" => {
            Ok(Value::Array(list_narrative_threads(conn)))
        }
        "db:narrative-thread-review-candidates" => {
            let ch = args.first().and_then(|v| v.as_i64()).unwrap_or(1);
            let all = list_narrative_threads(conn);
            let candidates: Vec<Value> = all
                .into_iter()
                .filter(|t| {
                    let status = t.get("status").and_then(|v| v.as_str()).unwrap_or("planned");
                    let start = t.get("targetStartChapter").and_then(|v| v.as_i64()).unwrap_or(1);
                    status != "resolved" && status != "abandoned" && start <= ch
                })
                .collect();
            Ok(Value::Array(candidates))
        }
        "db:narrative-thread-plan-create" => {
            let input = args.first().cloned().unwrap_or_else(|| json!({}));
            let title = input.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
            if title.is_empty() {
                return Ok(json!({ "success": false, "error": "THREAD_TITLE_REQUIRED" }));
            }
            let kind = input
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("foreshadowing");
            let start_ch = input
                .get("targetStartChapter")
                .and_then(|v| v.as_i64())
                .unwrap_or(1)
                .max(1);
            let end_ch = input
                .get("targetEndChapter")
                .and_then(|v| v.as_i64())
                .unwrap_or(UNSPECIFIED_END_CHAPTER)
                .max(start_ch);
            let intent = input
                .get("authorIntent")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let now = now_sqlite();
            conn.execute(
                "INSERT INTO narrative_thread_plans (title, type, target_start_chapter, target_end_chapter, author_intent, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![title, kind, start_ch, end_ch, intent, now],
            )
            .map_err(|e| e.to_string())?;
            let id = conn.last_insert_rowid();
            Ok(json!({
                "success": true,
                "plan": {
                    "id": id,
                    "title": title,
                    "type": kind,
                    "targetStartChapter": start_ch,
                    "targetEndChapter": end_ch,
                    "authorIntent": intent,
                    "createdAt": now,
                    "updatedAt": now,
                }
            }))
        }
        "db:narrative-thread-plan-update" => {
            let id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let input = args.get(1).cloned().unwrap_or_else(|| json!({}));
            let title = input.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
            let kind = input
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("foreshadowing");
            let start_ch = input
                .get("targetStartChapter")
                .and_then(|v| v.as_i64())
                .unwrap_or(1)
                .max(1);
            let end_ch = input
                .get("targetEndChapter")
                .and_then(|v| v.as_i64())
                .unwrap_or(UNSPECIFIED_END_CHAPTER)
                .max(start_ch);
            let intent = input
                .get("authorIntent")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let now = now_sqlite();
            conn.execute(
                "UPDATE narrative_thread_plans
                 SET title = ?1, type = ?2, target_start_chapter = ?3, target_end_chapter = ?4, author_intent = ?5, updated_at = ?6
                 WHERE id = ?7",
                params![title, kind, start_ch, end_ch, intent, now, id],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({
                "success": true,
                "plan": {
                    "id": id,
                    "title": title,
                    "type": kind,
                    "targetStartChapter": start_ch,
                    "targetEndChapter": end_ch,
                    "authorIntent": intent,
                    "createdAt": now,
                    "updatedAt": now,
                }
            }))
        }
        "db:narrative-thread-plan-delete" => {
            let id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            conn.execute("DELETE FROM narrative_thread_plans WHERE id = ?1", [id])
                .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }
        "db:narrative-thread-event-confirm" => {
            let event = confirm_thread_event(conn, args.first().ok_or("EVENT_REQUIRED")?)?;
            Ok(json!({"success":true, "event":event}))
        }
        "db:narrative-thread-assignment-set" => {
            let input = args.first().cloned().unwrap_or_else(|| json!({}));
            let plan_id = input.get("planId").and_then(|v| v.as_i64()).unwrap_or(0);
            let ch_num = input
                .get("chapterNumber")
                .and_then(|v| v.as_i64())
                .unwrap_or(1)
                .max(1);
            let kind = input
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("advance");
            let note = input.get("note").and_then(|v| v.as_str()).unwrap_or("");
            conn.execute(
                "INSERT INTO narrative_thread_assignments (plan_id, chapter_number, kind, note, created_at)
                 VALUES (?1, ?2, ?3, ?4, datetime('now'))
                 ON CONFLICT(plan_id, chapter_number) DO UPDATE SET kind = excluded.kind, note = excluded.note",
                params![plan_id, ch_num, kind, note],
            )
            .map_err(|e| e.to_string())?;
            if kind == "resolve" {
                let _ = conn.execute(
                    "UPDATE narrative_thread_plans SET target_end_chapter = MAX(target_start_chapter, ?1), updated_at = datetime('now') WHERE id = ?2",
                    params![ch_num, plan_id],
                );
            }
            Ok(json!({ "success": true, "threads": list_narrative_threads(conn) }))
        }
        "db:narrative-thread-assignment-remove" => {
            let plan_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let ch_num = args.get(1).and_then(|v| v.as_i64()).unwrap_or(0);
            let restore_end = args.get(2).and_then(|v| v.as_i64());
            conn.execute(
                "DELETE FROM narrative_thread_assignments WHERE plan_id = ?1 AND chapter_number = ?2",
                params![plan_id, ch_num],
            )
            .map_err(|e| e.to_string())?;
            if let Some(end_ch) = restore_end {
                let _ = conn.execute(
                    "UPDATE narrative_thread_plans SET target_end_chapter = MAX(target_start_chapter, ?1), updated_at = datetime('now') WHERE id = ?2",
                    params![end_ch, plan_id],
                );
            }
            Ok(json!({ "success": true, "threads": list_narrative_threads(conn) }))
        }
        "db:plot-tree-read" => Ok(read_plot_tree_bundle(conn)),
        "db:plot-tree-clear" => {
            conn.execute(
                "UPDATE project_core SET plot_tree_snapshot = '', updated_at = datetime('now') WHERE id = 'main'",
                [],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }

        // ===== Consistency exemptions & continuity =====
        "db:consistency-exemption-list" => {
            let mut stmt = conn
                .prepare(
                    "SELECT exemption_id, stable_fact_key, chapter_number, reason, revoked, created_at
                     FROM consistency_exemptions WHERE revoked = 0 ORDER BY exemption_id DESC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(json!({
                        "exemptionId": r.get::<_, i64>(0)?,
                        "stableFactKey": r.get::<_, String>(1).unwrap_or_default(),
                        "chapterNumber": r.get::<_, Option<i64>>(2).ok().flatten(),
                        "reason": r.get::<_, String>(3).unwrap_or_default(),
                        "revoked": r.get::<_, i64>(4).unwrap_or(0) != 0,
                        "createdAt": r.get::<_, String>(5).unwrap_or_default(),
                    }))
                })
                .map_err(|e| e.to_string())?;
            Ok(Value::Array(rows.flatten().collect()))
        }
        "db:consistency-exemption-save" => {
            let key = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let reason = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let ch = args.get(2).and_then(|v| v.as_i64());
            conn.execute(
                "INSERT INTO consistency_exemptions (stable_fact_key, chapter_number, reason, revoked, created_at)
                 VALUES (?1, ?2, ?3, 0, datetime('now'))",
                params![key, ch, reason],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }
        "db:consistency-exemption-revoke" => {
            let key = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let ch = args.get(1).and_then(|v| v.as_i64());
            if let Some(c) = ch {
                conn.execute(
                    "UPDATE consistency_exemptions SET revoked = 1 WHERE stable_fact_key = ?1 AND chapter_number = ?2",
                    params![key, c],
                )
                .map_err(|e| e.to_string())?;
            } else {
                conn.execute(
                    "UPDATE consistency_exemptions SET revoked = 1 WHERE stable_fact_key = ?1 AND chapter_number IS NULL",
                    [key],
                )
                .map_err(|e| e.to_string())?;
            }
            Ok(json!({ "success": true }))
        }
        "db:continuity-list-before" => {
            let before_ch = args.first().and_then(|v| v.as_i64()).unwrap_or(1);
            let mut stmt = conn
                .prepare(
                    "SELECT chapter_number, character_states, chapter_notes, continuity_facts, draft_id, source_finalization_id, source_content_hash
                     FROM summary_snapshots_all
                     WHERE chapter_number < ?1
                     ORDER BY chapter_number ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([before_ch], |r| {
                    let facts_raw: String = r.get::<_, String>(3).unwrap_or_else(|_| "[]".into());
                    let facts: Value = serde_json::from_str(&facts_raw).unwrap_or_else(|_| json!([]));
                    Ok(json!({
                        "chapterNumber": r.get::<_, i64>(0)?,
                        "characterStates": r.get::<_, String>(1).unwrap_or_default(),
                        "chapterNotes": r.get::<_, String>(2).unwrap_or_default(),
                        "continuityFacts": facts,
                        "draftId": r.get::<_, Option<i64>>(4).ok().flatten(),
                        "sourceFinalizationId": r.get::<_, String>(5).unwrap_or_default(),
                        "sourceContentHash": r.get::<_, String>(6).unwrap_or_default(),
                    }))
                })
                .map_err(|e| e.to_string())?;
            Ok(Value::Array(rows.flatten().collect()))
        }
        "db:continuity-read-source" => {
            let draft_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let tbl = draft_table_name(conn);
            let row = conn
                .query_row(
                    &format!(
                        "SELECT d.id, d.chapter_number, c.body, COALESCE(o.finalization_id, ''), COALESCE(o.content_hash, '')
                         FROM {tbl} d
                         JOIN contents c ON c.id = d.content_id
                         LEFT JOIN finalization_outbox_all o ON o.draft_id = d.id
                         WHERE d.id = ?1"
                    ),
                    [draft_id],
                    |r| {
                        let body: String = r.get(2)?;
                        let fin_id: String = r.get(3)?;
                        let hash: String = r.get(4)?;
                        let effective_hash = if hash.is_empty() { sha256_hex(&body) } else { hash };
                        Ok(json!({
                            "status": "ready",
                            "source": {
                                "draftId": r.get::<_, i64>(0)?,
                                "chapterNumber": r.get::<_, i64>(1)?,
                                "finalizationId": fin_id,
                                "contentHash": effective_hash,
                            },
                            "content": body,
                        }))
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(row.unwrap_or_else(|| json!({ "status": "not_found" })))
        }
        "db:continuity-save-finalized" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let ch = req.get("chapterNumber").and_then(|v| v.as_i64()).unwrap_or(0);
            let draft_id = req.get("draftId").and_then(|v| v.as_i64());
            let char_states = req.get("characterStates").and_then(|v| v.as_str()).unwrap_or("");
            let chapter_notes = req.get("chapterNotes").and_then(|v| v.as_str()).unwrap_or("");
            let facts_json = req
                .get("continuityFacts")
                .map(|v| serde_json::to_string(v).unwrap_or_else(|_| "[]".into()))
                .unwrap_or_else(|| "[]".into());
            let fin_id = req.get("sourceFinalizationId").and_then(|v| v.as_str()).unwrap_or("");
            let content_hash = req.get("sourceContentHash").and_then(|v| v.as_str()).unwrap_or("");
            conn.execute(
                "INSERT INTO summary_snapshots_all (draft_id, chapter_number, character_states, chapter_notes, continuity_facts, source_finalization_id, source_content_hash, projection_generation, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, datetime('now'))",
                params![draft_id, ch, char_states, chapter_notes, facts_json, fin_id, content_hash],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "id": conn.last_insert_rowid() }))
        }
        "db:continuity-save-character-state-candidates" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let ch = req.get("chapterNumber").and_then(|v| v.as_i64()).unwrap_or(0);
            let draft_id = req.get("draftId").and_then(|v| v.as_i64());
            let candidates = req
                .get("candidates")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let now = now_sqlite();
            for item in &candidates {
                let cid = item
                    .get("candidateId")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .unwrap_or_else(|| Uuid::new_v4().to_string());
                let payload = serde_json::to_string(item).unwrap_or_else(|_| "{}".into());
                conn.execute(
                    "INSERT INTO finalized_character_candidates (candidate_id, kind, chapter_number, draft_id, status, payload_json, created_at, updated_at)
                     VALUES (?1, 'state', ?2, ?3, 'pending', ?4, ?5, ?5)
                     ON CONFLICT(candidate_id) DO UPDATE SET payload_json = excluded.payload_json, updated_at = excluded.updated_at",
                    params![cid, ch, draft_id, payload, now],
                )
                .map_err(|e| e.to_string())?;
            }
            Ok(json!({ "success": true, "savedCount": candidates.len() }))
        }

        // ===== Finalization & Chapter Lifecycle =====
        "finalization:commit" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            commit_finalization(conn, &req)
        }
        "finalization:retry" => retry_finalization(conn, args.first()),

        "chapter:reopen" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            reopen_chapter(conn, &req)
        }

        "chapter:delete-finalized" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            delete_finalized_chapter(conn, &req)
        }

        "chapter:trash-list" => list_trashed_chapters(conn),

        "chapter:trash-restore" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            restore_trashed_chapter(conn, &req)
        }

        "chapter:trash-purge" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            purge_trash(conn, &req)
        }

        "chapter:list-incomplete-deletions" => {
            let mut stmt = conn
                .prepare(
                    "SELECT operation_id, draft_id, chapter_number, chapter_title, finalization_id,
                            manuscript_status, knowledge_status, status, attempt_count, created_at
                     FROM chapter_deletion_operations
                     WHERE status != 'completed'
                     ORDER BY created_at DESC",
                )
                .map_err(|e| e.to_string())?;
            let ops: Vec<Value> = stmt
                .query_map([], |r| {
                    Ok(json!({
                        "operationId": r.get::<_, String>(0)?,
                        "draftId": r.get::<_, i64>(1)?,
                        "chapterNumber": r.get::<_, i64>(2)?,
                        "chapterTitle": r.get::<_, String>(3).unwrap_or_default(),
                        "finalizationId": r.get::<_, String>(4).unwrap_or_default(),
                        "manuscriptStatus": r.get::<_, String>(5).unwrap_or_default(),
                        "knowledgeStatus": r.get::<_, String>(6).unwrap_or_default(),
                        "status": r.get::<_, String>(7).unwrap_or_default(),
                        "attemptCount": r.get::<_, i64>(8).unwrap_or(1),
                        "createdAt": r.get::<_, String>(9).unwrap_or_default(),
                    }))
                })
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            Ok(json!({ "success": true, "operations": ops }))
        }
        "chapter:replacement-impacts" => {
            let mut stmt = conn
                .prepare(
                    "SELECT impact_id, chapter_number, old_finalization_id, new_finalization_id, manuscript_cleaned, knowledge_cleaned, created_at
                     FROM replaced_chapter_impacts
                     WHERE manuscript_cleaned = 0 OR knowledge_cleaned = 0
                     ORDER BY chapter_number ASC",
                )
                .map_err(|e| e.to_string())?;
            let impacts: Vec<Value> = stmt
                .query_map([], |r| {
                    Ok(json!({
                        "impactId": r.get::<_, String>(0)?,
                        "chapterNumber": r.get::<_, i64>(1)?,
                        "oldFinalizationId": r.get::<_, String>(2).unwrap_or_default(),
                        "newFinalizationId": r.get::<_, String>(3).unwrap_or_default(),
                        "manuscriptCleaned": r.get::<_, i64>(4).unwrap_or(0) != 0,
                        "knowledgeCleaned": r.get::<_, i64>(5).unwrap_or(0) != 0,
                        "createdAt": r.get::<_, String>(6).unwrap_or_default(),
                    }))
                })
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            Ok(json!({ "success": true, "impacts": impacts }))
        }
        "chapter:replacement-impact-preview" => {
            let tbl = draft_table_name(conn);
            let ch = match args.first().and_then(|v| v.as_i64()) {
                Some(draft_id) => conn
                    .query_row(
                        &format!("SELECT chapter_number FROM {tbl} WHERE id = ?1"),
                        [draft_id],
                        |r| r.get::<_, i64>(0),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?
                    .unwrap_or(draft_id),
                None => 0,
            };
            let row = conn
                .query_row(
                    "SELECT impact_id, chapter_number, old_finalization_id, new_finalization_id, manuscript_cleaned, knowledge_cleaned, created_at
                     FROM replaced_chapter_impacts WHERE chapter_number = ?1 ORDER BY created_at DESC LIMIT 1",
                    [ch],
                    |r| {
                        Ok(json!({
                            "impactId": r.get::<_, String>(0)?,
                            "chapterNumber": r.get::<_, i64>(1)?,
                            "oldFinalizationId": r.get::<_, String>(2).unwrap_or_default(),
                            "newFinalizationId": r.get::<_, String>(3).unwrap_or_default(),
                            "manuscriptCleaned": r.get::<_, i64>(4).unwrap_or(0) != 0,
                            "knowledgeCleaned": r.get::<_, i64>(5).unwrap_or(0) != 0,
                            "createdAt": r.get::<_, String>(6).unwrap_or_default(),
                        }))
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "impact": row }))
        }
        "chapter:retry-deletion" => {
            let op_id = args
                .first()
                .and_then(|v| v.as_str().or_else(|| v.get("operationId").and_then(|s| s.as_str())))
                .unwrap_or("")
                .trim();
            if op_id.is_empty() {
                return Ok(json!({ "success": false, "committed": false, "error": "OPERATION_ID_REQUIRED" }));
            }
            let now = now_sqlite();
            let changed = conn
                .execute(
                    "UPDATE chapter_deletion_operations
                     SET manuscript_status = 'done', knowledge_status = 'done', status = 'completed',
                         attempt_count = attempt_count + 1, completed_at = ?1, updated_at = ?1
                     WHERE operation_id = ?2",
                    params![now, op_id],
                )
                .map_err(|e| e.to_string())?;
            if changed == 0 {
                return Ok(json!({ "success": false, "committed": false, "error": "DELETION_OPERATION_NOT_FOUND" }));
            }
            Ok(json!({ "success": true, "committed": true, "operationId": op_id }))
        }
        "chapter:confirm-legacy-knowledge-absent" => {
            let op_id = args
                .first()
                .and_then(|v| v.as_str().or_else(|| v.get("operationId").and_then(|s| s.as_str())))
                .unwrap_or("")
                .trim();
            if op_id.is_empty() {
                return Ok(json!({ "success": false, "committed": false, "error": "OPERATION_ID_REQUIRED" }));
            }
            let now = now_sqlite();
            let changed = conn
                .execute(
                    "UPDATE chapter_deletion_operations
                     SET legacy_knowledge_authorization = 'confirmed_absent', legacy_knowledge_authorized_at = ?1,
                         knowledge_status = 'done', status = 'completed', completed_at = ?1, updated_at = ?1
                     WHERE operation_id = ?2",
                    params![now, op_id],
                )
                .map_err(|e| e.to_string())?;
            if changed == 0 {
                return Ok(json!({ "success": false, "committed": false, "error": "DELETION_OPERATION_NOT_FOUND" }));
            }
            Ok(json!({ "success": true, "committed": true }))
        }
        "chapter:remove-replaced-knowledge" | "chapter:remove-replaced-manuscripts" => {
            let col = if channel == "chapter:remove-replaced-knowledge" {
                "knowledge_cleaned"
            } else {
                "manuscript_cleaned"
            };
            // Frontend passes (draftId: number, expectedProjectPath: string); also support { impactId }.
            if let Some(draft_id) = args.first().and_then(|v| v.as_i64()) {
                let tbl = draft_table_name(conn);
                let ch_opt: Option<i64> = conn
                    .query_row(
                        &format!("SELECT chapter_number FROM {tbl} WHERE id = ?1"),
                        [draft_id],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?;
                let Some(ch) = ch_opt else {
                    return Ok(json!({ "success": false, "error": "DRAFT_NOT_FOUND" }));
                };
                conn.execute(
                    &format!("UPDATE replaced_chapter_impacts SET {col} = 1, updated_at = datetime('now') WHERE chapter_number = ?1"),
                    [ch],
                )
                .map_err(|e| e.to_string())?;
                return Ok(json!({ "success": true }));
            }
            let impact_id = args
                .first()
                .and_then(|v| v.as_str().or_else(|| v.get("impactId").and_then(|s| s.as_str())))
                .unwrap_or("")
                .trim();
            if impact_id.is_empty() {
                return Ok(json!({ "success": false, "error": "IMPACT_ID_REQUIRED" }));
            }
            let changed = conn
                .execute(
                    &format!("UPDATE replaced_chapter_impacts SET {col} = 1, updated_at = datetime('now') WHERE impact_id = ?1"),
                    [impact_id],
                )
                .map_err(|e| e.to_string())?;
            if changed == 0 {
                return Ok(json!({ "success": false, "error": "IMPACT_NOT_FOUND" }));
            }
            Ok(json!({ "success": true }))
        }

        _ => Err(format!("UNHANDLED_CAST_PLOT_CHANNEL:{channel}")),
    }
}
