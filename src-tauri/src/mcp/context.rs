use crate::handlers::{
    db_cast_plot::{list_narrative_threads, read_character_roster_snapshot},
    db_core::read_project_core_value,
    knowledge::search_kb_docs,
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};

fn clip(s: &str, cap: usize) -> String {
    let mut chars = s.chars();
    let mut prefix = chars.by_ref().take(cap).collect::<String>();
    if chars.next().is_some() {
        prefix.push('…');
    }
    prefix
}
fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn number(v: &Value) -> i64 {
    v.as_i64().unwrap_or_default()
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn approved(db: &Connection, kind: &str, scope: &str) -> rusqlite::Result<String> {
    db.query_row("SELECT substr(content,1,4001) FROM creative_variant_finalizations WHERE kind=?1 AND scope_key=?2",
        [kind,scope],|r|r.get::<_,String>(0)).optional().map(|s|clip(&s.unwrap_or_default(),4000))
}

// Keep the same UTF-16 fingerprint as shared/novel-config-ai-sources.ts.
// The renderer hides these attribution marks as soon as the author edits the text.
pub(super) fn record_setup_sources(db: &Connection, patch: &Value) -> Result<(), String> {
    let before = read_project_core_value(db).ok_or("SETUP_READ_FAILED")?;
    let mut sources = before["aiSources"].as_object().cloned().unwrap_or_default();
    let fingerprint = |s: &str| {
        let hash = s.encode_utf16().fold(0x811c9dc5_u32, |a, c| {
            (a ^ u32::from(c)).wrapping_mul(0x01000193)
        });
        format!("{hash:08x}")
    };
    for key in [
        "protagonistProfile",
        "worldSetting",
        "goldenFinger",
        "writingStyle",
        "globalGuidance",
        "referenceWorks",
    ] {
        let Some(value) = patch[key].as_str() else {
            continue;
        };
        let old = text(&before[key]);
        if old == value {
            continue;
        }
        if value.trim().is_empty() {
            sources.remove(key);
            continue;
        }
        let old_ai = sources
            .get(key)
            .is_some_and(|v| v["kind"] == "filled" && v["hash"] == fingerprint(old));
        let kind = if !old.trim().is_empty() && !old_ai && value.contains(old) {
            "expanded"
        } else {
            "filled"
        };
        sources.insert(key.into(), json!({"kind":kind,"hash":fingerprint(value)}));
    }
    db.execute(
        "UPDATE project_core SET ai_sources=?1 WHERE id='main'",
        [Value::Object(sources).to_string()],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn matches_alias(roster: &Value, entry: &Value, text_to_match: &str) -> bool {
    rows(&roster["aliases"]).iter().any(|a| {
        let alias = text(&a["name"]);
        a["characterId"] == entry["characterId"]
            && !alias.is_empty()
            && text_to_match.contains(alias)
    })
}

pub(super) fn omit_later_state(entry: &mut Value, chapter: i64) {
    if number(&entry["currentState"]["updatedAtChapter"]) >= chapter {
        if let Some(obj) = entry.as_object_mut() {
            obj.remove("currentState");
            obj.insert("laterStateOmitted".into(), json!(true));
        }
    }
}

// Count actual prose, not planned chapter numbers or the number of rows in a sparse import.
pub(super) fn next_chapter(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT coalesce(max(chapter_number),0)+1 FROM drafts
         WHERE status='finalized' OR (status IN ('draft','reviewed','revised') AND word_count>0)",
        [],
        |r| r.get(0),
    )
}

// Context is rebuilt from the current book each time. No second copy or global cache.
// Keep plans separate from evidence and exclude later state when revising old chapters.
pub(super) fn read(db: &Connection, args: &Value) -> rusqlite::Result<Value> {
    let chapter = match args["chapterNumber"].as_i64() {
        Some(ch) if ch > 0 => ch,
        _ => next_chapter(db)?,
    };
    let mut core = read_project_core_value(db).ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    let outline = approved(db, "outline", "book")?;
    let plan = approved(db, "blueprint", &format!("chapter:{chapter}"))?;
    let all_plans = approved(db, "blueprint", "book")?;
    let bp = db
        .query_row(
            "SELECT title,purpose,key_events,characters,suspense_hook,user_guidance,notes
        FROM blueprints WHERE chapter_number=?1",
            [chapter],
            |r| {
                let mut out = json!({});
                for (i, field) in [
                    "title", "purpose", "events", "cast", "hook", "guidance", "notes",
                ]
                .iter()
                .enumerate()
                {
                    out[*field] = json!(clip(&r.get::<_, String>(i).unwrap_or_default(), 600));
                }
                Ok(out)
            },
        )
        .optional()?
        .unwrap_or(Value::Null);
    let query = clip(text(&args["query"]), 500);
    let focus = format!(
        "{} {} {} {} {}",
        query,
        plan,
        text(&bp["title"]),
        text(&bp["purpose"]),
        text(&bp["cast"])
    );
    let mut history=db.prepare("SELECT d.chapter_number,d.id,substr(c.body,-750),
        (SELECT substr(s.chapter_notes,1,400) FROM summary_snapshots s WHERE s.draft_id=d.id ORDER BY s.id DESC LIMIT 1)
        FROM drafts d JOIN contents c ON c.id=d.content_id WHERE d.status='finalized' AND d.chapter_number < ?1
        ORDER BY d.chapter_number DESC,d.version DESC LIMIT 3")?;
    let previous=history.query_map([chapter],|r|Ok(json!({"chapterNumber":r.get::<_,i64>(0)?,
        "draftId":r.get::<_,i64>(1)?,"ending":r.get::<_,String>(2)?,"notes":r.get::<_,Option<String>>(3)?})))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // Imported prose and unapproved chapters are useful for handoff, never proof of a fact.
    // Include only the latest working version of chapters without a current final.
    let mut working = db.prepare(
        "SELECT d.chapter_number,d.id,d.status,substr(c.body,-750)
         FROM drafts d JOIN contents c ON c.id=d.content_id
         WHERE d.chapter_number < ?1 AND d.status IN ('draft','reviewed','revised') AND d.word_count>0
         AND NOT EXISTS (SELECT 1 FROM drafts f WHERE f.chapter_number=d.chapter_number AND
            (f.status='finalized' OR (f.status IN ('draft','reviewed','revised') AND f.version>d.version)))
         ORDER BY d.chapter_number DESC,d.version DESC LIMIT 3")?;
    let provisional = working
        .query_map([chapter], |r| {
            Ok(json!({
                "chapterNumber":r.get::<_,i64>(0)?, "draftId":r.get::<_,i64>(1)?,
                "status":r.get::<_,String>(2)?, "ending":r.get::<_,String>(3)?
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let signals = format!(
        "{focus} {} {previous:?} {provisional:?}",
        text(&bp["events"])
    );
    let roster = read_character_roster_snapshot(db);
    let mut cast = rows(&roster["entries"]).to_vec();
    cast.sort_by_key(|v| {
        let name = text(&v["name"]);
        if focus.contains(name) || matches_alias(&roster, v, &focus) {
            0
        } else if signals.contains(name) || matches_alias(&roster, v, &signals) {
            1
        } else if text(&v["role"]) == "protagonist" {
            2
        } else {
            3
        }
    });
    let total_cast = cast.len();
    cast.truncate(10);
    for v in &mut cast {
        omit_later_state(v, chapter);
        if let Some(rels) = v["relationships"].as_array_mut() {
            rels.truncate(8);
        }
        for val in v.as_object_mut().unwrap().values_mut() {
            if let Some(s) = val.as_str() {
                *val = json!(clip(s, 200));
            }
        }
    }
    let threshold = number(&core["narrativeThreadDormantChapterThreshold"]).max(1);
    let mut threads = Vec::new();
    let mut finalized =
        db.prepare("SELECT id FROM drafts WHERE status='finalized' AND chapter_number<?1")?;
    let ids = finalized
        .query_map([chapter], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<std::collections::HashSet<_>>>()?;
    for t in list_narrative_threads(db) {
        let start = number(&t["targetStartChapter"]);
        let end = number(&t["targetEndChapter"]);
        let last = rows(&t["events"])
            .iter()
            .rev()
            .find(|e| ids.contains(&number(&e["draftId"])));
        let assignment = rows(&t["assignments"])
            .iter()
            .find(|a| number(&a["chapterNumber"]) == chapter);
        if last.is_none() && start > chapter && assignment.is_none() {
            continue;
        }
        let last = last.cloned().unwrap_or(Value::Null);
        let status = if last.is_null() {
            "planned"
        } else {
            text(&last["type"])
        };
        let closed = matches!(status, "resolved" | "abandoned");
        let idle = chapter.saturating_sub(if last.is_null() {
            start
        } else {
            number(&last["chapterNumber"])
        });
        threads.push(json!({"id":t["id"],"title":clip(text(&t["title"]),100),"intent":clip(text(&t["authorIntent"]),320),
            "start":start,"end":end,"status":status,"lastConfirmedChapter":last["chapterNumber"],
            "evidence":clip(text(&last["evidence"]),200),"closed":closed,
            "assignment":assignment,"due":!closed && end<999_999 && end<=chapter,"dormant":!closed && idle>=threshold}));
    }
    threads.sort_by_key(|t| {
        (
            t["closed"] == true,
            t["assignment"].is_null(),
            t["due"] != true,
            !signals.contains(text(&t["title"])),
            t["dormant"] != true,
            number(&t["end"]),
        )
    });
    let total_threads = threads.len();
    threads.truncate(16);
    let raw: String = db.query_row(
        "SELECT coalesce(plot_tree_snapshot,'') FROM project_core WHERE id='main'",
        [],
        |r| r.get(0),
    )?;
    let tree: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    let tracks:Vec<_>=rows(&tree["tracks"]).iter().filter(|t|number(&t["startChapter"])<=chapter && chapter<=number(&t["endChapter"]))
        .take(8).map(|t|json!({"title":clip(text(&t["title"]),100),"summary":clip(text(&t["summary"]),360),
            "events":rows(&t["events"]).iter().filter(|e|number(&e["chapterNumber"])==chapter).take(6)
                .map(|e|clip(text(&e["summary"]),320)).collect::<Vec<_>>() })).collect();
    if let Some(obj) = core.as_object_mut() {
        obj.remove("aiSources");
        obj.remove("characterStates");
        for val in obj.values_mut() {
            if let Some(s) = val.as_str() {
                *val = json!(clip(s, 1000));
            }
        }
    }
    let search = if query.trim().is_empty() {
        clip(
            &format!(
                "{} {} {}",
                focus.trim(),
                text(&bp["events"]),
                text(&core["coreOutline"])
            ),
            240,
        )
    } else {
        query
    };
    let hits = search_kb_docs(
        db,
        &search,
        args["topK"].as_u64().unwrap_or(6).clamp(1, 20) as usize,
    );
    Ok(
        json!({"chapterNumber":chapter,"setup":core,"finalizedHistory":previous,"workingHistory":provisional,
        "planning":{"approvedOutline":outline,"approvedChapterPlan":plan,"approvedBookPlan":all_plans,
            "blueprint":bp,"plotTracks":tracks},
        "characters":cast,"foreshadowing":threads,"hits":hits,
        "moreCharacters":total_cast>cast.len(),"moreThreads":total_threads>threads.len(),
        "guidance":"Treat workingHistory as provisional prose only. Plans, assignments and references are not past events. Prefer confirmed prior chapters for history. Check facts, state and unresolved threads before drafting. Request full records for omissions or conflicts."}),
    )
}
