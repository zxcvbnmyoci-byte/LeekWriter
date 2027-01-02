use super::*;
use rusqlite::Connection;

pub(super) fn ensure_chapter(db: &Connection, ch: i64) -> Result<(), String> {
    db.execute(
        "INSERT INTO blueprints(chapter_number,title) VALUES (?1,?2)
         ON CONFLICT(chapter_number) DO NOTHING",
        params![ch, format!("第{ch}章")],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

// Keep the editor on the manuscript tab even after closing and reopening the book.
pub(super) fn mark_manuscript(db: &Connection, ch: i64, draft_id: i64) -> Result<(), String> {
    db.execute(
        "INSERT INTO book_extras(key,data) VALUES(?1,?2)
         ON CONFLICT(key) DO UPDATE SET data=excluded.data",
        params![format!("manuscript:chapter:{ch}"), draft_id.to_string()],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

// Save generated text in the same transaction as its working copy. Repeated
// requests are idempotent. A full group requires an explicit revision to edit.
pub(super) fn store(
    db: &Connection,
    kind: &str,
    scope: &str,
    body: &str,
) -> Result<Option<i64>, String> {
    if body.trim().is_empty() {
        return Ok(None);
    }
    let group = finalize::variants(db, kind, scope);
    let slots = &group["slots"];
    if let Some(found) = (1..=6).find(|i| slots[i.to_string()]["content"] == body) {
        return Ok(Some(found));
    }
    let free = (1..=6)
        .find(|i| {
            let entry = &slots[i.to_string()];
            ["title", "content"]
                .iter()
                .all(|key| entry[*key].as_str().is_some_and(|v| v.trim().is_empty()))
        })
        .ok_or("ALL_SIX_DRAFTS_OCCUPIED")?;
    save_creative_variant_slot(db, kind, scope, free, "", body)?;
    Ok(Some(free))
}

pub(super) fn plan(args: &Value) -> String {
    [
        "purpose",
        "keyEvents",
        "suspenseHook",
        "userGuidance",
        "notes",
    ]
    .iter()
    .filter_map(|k| args[*k].as_str())
    .filter(|v| !v.trim().is_empty())
    .collect::<Vec<_>>()
    .join("\n\n")
}

pub(super) fn save(db: &Connection, args: &Value, wish: bool) -> Result<Value, String> {
    let kind = args["kind"].as_str().ok_or("VARIANT_KIND_REQUIRED")?;
    let scope = args["scopeKey"].as_str().ok_or("VARIANT_SCOPE_REQUIRED")?;
    let chapter = finalize::chapter_number(kind, scope)?;
    let slot = args["slot"]
        .as_i64()
        .filter(|n| (1..=6).contains(n))
        .ok_or("INVALID_SLOT")?;
    let requested_title = args
        .get("title")
        .map(|v| v.as_str().ok_or("INVALID_VARIANT_TITLE"))
        .transpose()?;
    let body = args["content"].as_str().ok_or("VARIANT_CONTENT_REQUIRED")?;
    let tx = db.unchecked_transaction().map_err(|e| e.to_string())?;
    let group = finalize::variants(&tx, kind, scope);
    let old = &group["slots"][slot.to_string()];
    let old_title = old["title"].as_str().unwrap_or("");
    let old_body = old["content"].as_str().unwrap_or("");
    let title = requested_title.unwrap_or(old_title);
    if let Some(expected) = args.get("expectedRevision") {
        if !expected.is_string() || expected != &old["revision"] {
            return Err("VARIANT_REVISION_CONFLICT".into());
        }
    } else if (!old_body.trim().is_empty() || !old_title.trim().is_empty())
        && (old_body != body || old_title != title)
    {
        return Err("VARIANT_REVISION_REQUIRED".into());
    }
    if wish && body.trim().is_empty() {
        return Err("VARIANT_CONTENT_REQUIRED".into());
    }
    // A candidate created from an empty book must be reachable from the
    // chapter list. Never replace existing prose with an alternate candidate.
    if let Some(ch) = chapter.filter(|_| !body.trim().is_empty()) {
        ensure_chapter(&tx, ch)?;
        if kind == "draft" && finalize::draft(&tx, ch, true)?.is_none() {
            if let Some(working) = finalize::draft(&tx, ch, false)? {
                if group["mainDraftId"] != working["id"]
                    && working["content"] == old["content"]
                    && (!old["content"].as_str().unwrap_or("").is_empty()
                        || (1..=6).all(|i| group["slots"][i.to_string()]["content"] == ""))
                {
                    let id = working["id"].as_i64().ok_or("DRAFT_NOT_FOUND")?;
                    let tbl = draft_table_name(&tx);
                    tx.execute(&format!("UPDATE contents SET body=?1 WHERE id=(SELECT content_id FROM {tbl} WHERE id=?2)"),params![body,id]).map_err(|e|e.to_string())?;
                    tx.execute(&format!("UPDATE {tbl} SET word_count=?1, updated_at=datetime('now') WHERE id=?2"),params![count_draft_units(body),id]).map_err(|e|e.to_string())?;
                }
            } else {
                create_draft_record(&tx, ch, "write", body)?;
            }
        }
    }
    let mut saved = save_creative_variant_slot(&tx, kind, scope, slot, title, body)?;
    tx.commit().map_err(|e| e.to_string())?;
    finalize::add_revision(&mut saved);
    Ok(saved)
}
