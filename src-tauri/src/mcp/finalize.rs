// Agent finalization consumes a reviewed, saved version. No free-form replacement text.
use super::compute_draft_revision;
use crate::handlers::{
    db_cast_plot::commit_finalization_in_transaction,
    db_core::{
        create_draft_record, draft_table_name, finalize_variant, get_creative_variant_group,
        upsert_blueprint_one,
    },
};
use crate::state::{sha256_hex, FinalizationAccess, WritingLockState};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};

pub(super) fn definition() -> Value {
    json!({
        "name":"leekwriter_finalize",
        "description":"Finalize one saved version only with author permission. Supply lockId from leekwriter_set_mode with separate explicit allowFinalize authorization. Wish mode alone is drafts only. Use outline/book or blueprint/book or blueprint/chapter:N with slot and slots[slot].revision from read_creative_variants. For draft/chapter:N use a slot or omit slot for the editable draftRevision from read_chapter (workingDraft if present, otherwise non-final draft). Replacements also require replace access and expectedFinalRevision (existing finalization.revision or finalized draft.draftRevision).",
        "inputSchema":{"type":"object","additionalProperties":false,
            "required":["lockId","kind","scopeKey","expectedRevision"],
            "properties":{
                "lockId":{"type":"string"},
                "kind":{"type":"string","enum":["outline","blueprint","draft"]},
                "scopeKey":{"type":"string","pattern":"^(book|chapter:[1-9][0-9]*)$"},
                "slot":{"type":"integer","minimum":1,"maximum":6},
                "expectedRevision":{"type":"string","minLength":1},
                "expectedFinalRevision":{"type":"string","minLength":1}
            }
        }
    })
}

pub(super) fn add_revision(entry: &mut Value) {
    if entry.is_object() {
        entry["revision"] = json!(sha256_hex(&entry.to_string()));
    }
}

pub(super) fn variants(db: &Connection, kind: &str, scope: &str) -> Value {
    let mut group = get_creative_variant_group(db, kind, scope);
    if let Some(slots) = group["slots"].as_object_mut() {
        for entry in slots.values_mut() {
            add_revision(entry);
        }
    }
    add_revision(&mut group["finalization"]);
    group
}

// One final and one editable version can coexist. Never use an archived version as a working copy.
pub(super) fn draft(
    db: &Connection,
    chapter: i64,
    finalized: bool,
) -> Result<Option<Value>, String> {
    let table = draft_table_name(db);
    let status = if finalized {
        "d.status='finalized'"
    } else {
        "d.status IN ('draft','reviewed','revised')"
    };
    db.query_row(
        &format!(
            "SELECT d.id,d.version,d.status,d.word_count,c.body
        FROM {table} d JOIN contents c ON c.id=d.content_id
        WHERE d.chapter_number=?1 AND {status} ORDER BY d.version DESC,d.id DESC LIMIT 1"
        ),
        [chapter],
        |r| {
            let id = r.get::<_, i64>(0)?;
            let ver = r.get::<_, i64>(1)?;
            let body = r.get::<_, String>(4)?;
            Ok(
                json!({"id":id,"version":ver,"draftRevision":compute_draft_revision(id,ver,&body),
                "status":r.get::<_,String>(2)?,"wordCount":r.get::<_,i64>(3)?,"content":body}),
            )
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

pub(super) fn chapter_number(kind: &str, scope: &str) -> Result<Option<i64>, String> {
    if scope == "book" && matches!(kind, "outline" | "blueprint") {
        return Ok(None);
    }
    if matches!(kind, "blueprint" | "draft") {
        if let Some(n) = scope
            .strip_prefix("chapter:")
            .and_then(|v| v.parse::<i64>().ok())
        {
            if n > 0 && n <= 9_007_199_254_740_991 && scope == format!("chapter:{n}") {
                return Ok(Some(n));
            }
        }
    }
    Err("INVALID_FINALIZATION_SCOPE".into())
}

pub(super) fn run(lock: &WritingLockState, args: &Value) -> Result<Value, String> {
    if args["lockId"].as_str() != Some(lock.id.as_str()) {
        return Err("STALE_WRITING_LOCK".into());
    }
    if matches!(lock.finalization_access, FinalizationAccess::None | FinalizationAccess::DraftsOnly) {
        return Err("FINALIZATION_PERMISSION_REQUIRED".into());
    }
    let kind = args["kind"].as_str().ok_or("INVALID_FINALIZATION_KIND")?;
    let scope = args["scopeKey"]
        .as_str()
        .ok_or("INVALID_FINALIZATION_SCOPE")?;
    let chapter = chapter_number(kind, scope)?;
    let slot = match args.get("slot") {
        None if kind == "draft" => None,
        Some(v) if matches!(v.as_i64(), Some(1..=6)) => v.as_i64(),
        _ => return Err("FINALIZATION_SLOT_REQUIRED".into()),
    };
    let expected = args["expectedRevision"]
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or("FINALIZATION_REVISION_REQUIRED")?;
    let tx = lock.db.unchecked_transaction().map_err(|e| e.to_string())?;
    let group = variants(&tx, kind, scope);
    let (working, previous) = match (kind, chapter) {
        ("draft", Some(n)) => (draft(&tx, n, false)?, draft(&tx, n, true)?),
        _ => (None, None),
    };
    let final_entry = if kind == "draft" {
        previous.as_ref().unwrap_or(&Value::Null)
    } else {
        &group["finalization"]
    };
    let current_rev = final_entry[if kind == "draft" {
        "draftRevision"
    } else {
        "revision"
    }]
    .as_str();
    let (source, rev) = match slot {
        Some(i) => (&group["slots"][i.to_string()], "revision"),
        None => (
            working.as_ref().ok_or("WORKING_DRAFT_REQUIRED")?,
            "draftRevision",
        ),
    };
    let content = source["content"]
        .as_str()
        .filter(|v| !v.trim().is_empty())
        .ok_or("EMPTY_FINALIZATION_SOURCE")?;
    if source[rev].as_str() != Some(expected) {
        return Err("FINALIZATION_REVISION_CONFLICT".into());
    }
    if current_rev.is_some() && lock.finalization_access != FinalizationAccess::Replace {
        return Err("FINALIZATION_REPLACEMENT_NOT_AUTHORIZED".into());
    }
    if current_rev != args["expectedFinalRevision"].as_str() {
        return Err("FINALIZATION_BASE_CONFLICT".into());
    }

    let mut receipt = json!({"kind":kind,"scopeKey":scope,"sourceSlot":slot,"title":source["title"],"content":content});
    if let Some(n) = chapter {
        if kind == "blueprint" {
            let existing = tx
                .query_row(
                    "SELECT key_events FROM blueprints WHERE chapter_number=?1",
                    [n],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let mut plan = json!({"chapterNumber":n,"notes":content});
            if existing.is_none() {
                plan["title"] = json!(format!("第{n}章"));
            }
            if existing.flatten().unwrap_or_default().trim().is_empty() {
                plan["keyEvents"] = json!(content);
            }
            upsert_blueprint_one(&tx, &plan)?;
        } else {
            let id = match working.as_ref().filter(|w| w["content"] == content) {
                Some(w) => w["id"].as_i64().ok_or("DRAFT_NOT_FOUND")?,
                None => create_draft_record(&tx, n, "write", content)?,
            };
            // Preserve the previous manuscript and any unmerged editable draft without leaving
            // stale working copies behind after finalizing a candidate slot.
            let tbl = draft_table_name(&tx);
            if let Some(old) = previous {
                tx.execute(
                    &format!(
                        "UPDATE {tbl} SET status='superseded' WHERE id=?1 AND status='finalized'"
                    ),
                    [old["id"].as_i64().ok_or("DRAFT_NOT_FOUND")?],
                )
                .map_err(|e| e.to_string())?;
            }
            if let Some(old_working_id) = working
                .as_ref()
                .and_then(|w| w["id"].as_i64())
                .filter(|wid| *wid != id)
            {
                tx.execute(
                    &format!(
                        "UPDATE {tbl} SET status='superseded', updated_at=datetime('now') WHERE id=?1 AND status IN ('draft','reviewed','revised')"
                    ),
                    [old_working_id],
                )
                .map_err(|e| e.to_string())?;
            }
            let committed = commit_finalization_in_transaction(&tx, &json!({"draftId":id}))?;
            if committed["committed"] != true {
                return Err("FINALIZATION_NOT_COMMITTED".into());
            }
            if slot.is_some() {
                let _ = tx.execute(
                    "DELETE FROM book_extras WHERE key = ?1",
                    [format!("manuscript:chapter:{n}")],
                );
            }
            receipt["draftId"] = json!(id);
            receipt["finalizationId"] = committed["finalizationId"].clone();
        }
        receipt["chapterNumber"] = json!(n);
    }
    finalize_variant(&tx, &receipt)?;
    tx.commit().map_err(|e| e.to_string())?;
    receipt.as_object_mut().unwrap().remove("content");
    receipt["success"] = json!(true);
    Ok(receipt)
}
