use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::handlers::db_core::draft_table_name;
use crate::state::{count_draft_units, now_sqlite, sha256_hex};

fn review_meta_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": r.get::<_, i64>(0)?,
        "baseDraftId": r.get::<_, i64>(1)?,
        "reviewIndex": r.get::<_, i64>(2)?,
        "contentId": r.get::<_, i64>(3)?,
        "createdAt": r.get::<_, String>(4).unwrap_or_default(),
    }))
}

fn revision_meta_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": r.get::<_, i64>(0)?,
        "baseDraftId": r.get::<_, i64>(1)?,
        "revisionIndex": r.get::<_, i64>(2)?,
        "revisionType": r.get::<_, String>(3).unwrap_or_else(|_| "refine".into()),
        "status": r.get::<_, String>(4).unwrap_or_else(|_| "pending".into()),
        "mergedToDraftId": r.get::<_, Option<i64>>(5).ok().flatten(),
        "userPrompt": r.get::<_, String>(6).unwrap_or_default(),
        "reviewSourceId": r.get::<_, Option<i64>>(7).ok().flatten(),
        "contentId": r.get::<_, i64>(8)?,
        "wordCount": r.get::<_, i64>(9).unwrap_or(0),
        "createdAt": r.get::<_, String>(10).unwrap_or_default(),
        "updatedAt": r.get::<_, String>(11).unwrap_or_default(),
    }))
}

fn build_source_draft_json(
    base_draft_id: i64,
    ch: Option<i64>,
    ver: Option<i64>,
    status: Option<String>,
    content: Option<String>,
) -> Value {
    match (ch, ver, status, content) {
        (Some(c), Some(v), Some(s), Some(body)) => json!({
            "id": base_draft_id,
            "chapterNumber": c,
            "version": v,
            "status": s,
            "content": body,
        }),
        _ => Value::Null,
    }
}

fn assert_expected_source(
    conn: &Connection,
    base_draft_id: i64,
    expected: Option<&Value>,
) -> Result<(), &'static str> {
    let tbl = draft_table_name(conn);
    let live: Option<(i64, i64, String, String)> = conn
        .query_row(
            &format!(
                "SELECT d.chapter_number, d.version, d.status, c.body
                 FROM {tbl} d JOIN contents c ON c.id = d.content_id
                 WHERE d.id = ?1 AND d.status IS NOT 'deleted'"
            ),
            [base_draft_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|_| "DRAFT_NOT_FOUND")?;
    let Some((ch, ver, status, body)) = live else {
        return Err("DRAFT_NOT_FOUND");
    };
    if let Some(exp) = expected {
        let ch_ok = exp
            .get("chapterNumber")
            .and_then(|v| v.as_i64())
            .map(|v| v == ch)
            .unwrap_or(true);
        let ver_ok = exp
            .get("version")
            .and_then(|v| v.as_i64())
            .map(|v| v == ver)
            .unwrap_or(true);
        let status_ok = exp
            .get("status")
            .and_then(|v| v.as_str())
            .map(|v| v == status)
            .unwrap_or(true);
        let content_ok = exp
            .get("content")
            .and_then(|v| v.as_str())
            .map(|v| v == body)
            .unwrap_or(true);
        if !ch_ok || !ver_ok || !status_ok || !content_ok {
            return Err("SOURCE_DRAFT_CHANGED");
        }
    }
    Ok(())
}

pub fn handle(conn: &Connection, channel: &str, args: &[Value]) -> Result<Value, String> {
    match channel {
        // ===== Reviews =====
        "db:review-next-index" => {
            let draft_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let next: i64 = conn
                .query_row(
                    "SELECT COALESCE(MAX(review_index), 0) + 1 FROM reviews WHERE base_draft_id = ?1",
                    [draft_id],
                    |r| r.get(0),
                )
                .unwrap_or(1);
            Ok(json!(next))
        }

        "db:review-create" => {
            let p = args.first().cloned().unwrap_or_else(|| json!({}));
            let base_draft_id = p.get("baseDraftId").and_then(|v| v.as_i64()).unwrap_or(0);
            let content = p.get("content").and_then(|v| v.as_str()).unwrap_or("");
            let expected = p.get("expectedSource");
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            if let Err(code) = assert_expected_source(&tx, base_draft_id, expected) {
                return Ok(json!({ "success": false, "errorCode": code, "error": code }));
            }
            let next_idx: i64 = tx
                .query_row(
                    "SELECT COALESCE(MAX(review_index), 0) + 1 FROM reviews WHERE base_draft_id = ?1",
                    [base_draft_id],
                    |r| r.get(0),
                )
                .unwrap_or(1);
            tx.execute("INSERT INTO contents (body) VALUES (?1)", [content])
                .map_err(|e| e.to_string())?;
            let content_id = tx.last_insert_rowid();
            let src_ch = expected.and_then(|e| e.get("chapterNumber")).and_then(|v| v.as_i64());
            let src_ver = expected.and_then(|e| e.get("version")).and_then(|v| v.as_i64());
            let src_status = expected.and_then(|e| e.get("status")).and_then(|v| v.as_str());
            let src_content = expected.and_then(|e| e.get("content")).and_then(|v| v.as_str());
            tx.execute(
                "INSERT INTO reviews (base_draft_id, review_index, source_draft_chapter_number, source_draft_version, source_draft_status, source_content, content_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![base_draft_id, next_idx, src_ch, src_ver, src_status, src_content, content_id],
            )
            .map_err(|e| e.to_string())?;
            let id = tx.last_insert_rowid();
            tx.commit().map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "id": id, "reviewIndex": next_idx }))
        }

        "db:review-list" => {
            let base_draft_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let mut stmt = conn
                .prepare(
                    "SELECT id, base_draft_id, review_index, content_id, created_at
                     FROM reviews WHERE base_draft_id = ?1 ORDER BY review_index ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows: Vec<Value> = stmt
                .query_map([base_draft_id], review_meta_row)
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            Ok(Value::Array(rows))
        }

        "db:review-get-latest" => {
            let base_draft_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let row = conn
                .query_row(
                    "SELECT r.id, r.base_draft_id, r.review_index, r.content_id, r.created_at,
                            c.body, r.source_draft_chapter_number, r.source_draft_version, r.source_draft_status, r.source_content
                     FROM reviews r JOIN contents c ON c.id = r.content_id
                     WHERE r.base_draft_id = ?1 ORDER BY r.review_index DESC LIMIT 1",
                    [base_draft_id],
                    |r| {
                        let mut meta = review_meta_row(r)?;
                        let base_id = r.get::<_, i64>(1)?;
                        meta["content"] = json!(r.get::<_, String>(5).unwrap_or_default());
                        meta["sourceDraft"] = build_source_draft_json(
                            base_id,
                            r.get::<_, Option<i64>>(6).ok().flatten(),
                            r.get::<_, Option<i64>>(7).ok().flatten(),
                            r.get::<_, Option<String>>(8).ok().flatten(),
                            r.get::<_, Option<String>>(9).ok().flatten(),
                        );
                        Ok(meta)
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(row.unwrap_or(Value::Null))
        }

        "db:review-get-full" => {
            let review_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let row = conn
                .query_row(
                    "SELECT r.id, r.base_draft_id, r.review_index, r.content_id, r.created_at,
                            c.body, r.source_draft_chapter_number, r.source_draft_version, r.source_draft_status, r.source_content
                     FROM reviews r JOIN contents c ON c.id = r.content_id
                     WHERE r.id = ?1",
                    [review_id],
                    |r| {
                        let mut meta = review_meta_row(r)?;
                        let base_id = r.get::<_, i64>(1)?;
                        meta["content"] = json!(r.get::<_, String>(5).unwrap_or_default());
                        meta["sourceDraft"] = build_source_draft_json(
                            base_id,
                            r.get::<_, Option<i64>>(6).ok().flatten(),
                            r.get::<_, Option<i64>>(7).ok().flatten(),
                            r.get::<_, Option<String>>(8).ok().flatten(),
                            r.get::<_, Option<String>>(9).ok().flatten(),
                        );
                        Ok(meta)
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(row.unwrap_or(Value::Null))
        }

        "db:review-cycle-get" => {
            let review_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let review = conn
                .query_row(
                    "SELECT id, base_draft_id, created_at FROM reviews WHERE id = ?1",
                    [review_id],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2).unwrap_or_default())),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let Some((rid, draft_id, created_at)) = review else {
                return Ok(Value::Null);
            };
            let rev_status: Option<String> = conn
                .query_row(
                    "SELECT status FROM revisions WHERE review_source_id = ?1 ORDER BY id DESC LIMIT 1",
                    [rid],
                    |r| r.get(0),
                )
                .optional()
                .unwrap_or(None);
            let mapped_status = match rev_status.as_deref() {
                Some("merged") => "merge-committed",
                Some("pending") => "revision-pending",
                Some("discarded") => "discarded",
                _ => "review-committed",
            };
            Ok(json!({
                "cycleId": format!("cycle-{rid}"),
                "reviewId": rid,
                "baseDraftId": draft_id,
                "revisionStatus": mapped_status,
                "createdAt": created_at,
            }))
        }

        // ===== Revisions =====
        "db:revision-next-index" => {
            let draft_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let next: i64 = conn
                .query_row(
                    "SELECT COALESCE(MAX(revision_index), 0) + 1 FROM revisions WHERE base_draft_id = ?1",
                    [draft_id],
                    |r| r.get(0),
                )
                .unwrap_or(1);
            Ok(json!(next))
        }

        "db:revision-create" => {
            let p = args.first().cloned().unwrap_or_else(|| json!({}));
            let base_draft_id = p.get("baseDraftId").and_then(|v| v.as_i64()).unwrap_or(0);
            let rev_type = p.get("revisionType").and_then(|v| v.as_str()).unwrap_or("refine");
            let user_prompt = p.get("userPrompt").and_then(|v| v.as_str()).unwrap_or("");
            let review_source_id = p.get("reviewSourceId").and_then(|v| v.as_i64());
            let content = p.get("content").and_then(|v| v.as_str()).unwrap_or("");
            let wc = p
                .get("wordCount")
                .and_then(|v| v.as_i64())
                .unwrap_or_else(|| count_draft_units(content));
            let expected = p.get("expectedSource");
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            if let Err(code) = assert_expected_source(&tx, base_draft_id, expected) {
                return Ok(json!({ "success": false, "errorCode": code, "error": code }));
            }
            let next_idx: i64 = tx
                .query_row(
                    "SELECT COALESCE(MAX(revision_index), 0) + 1 FROM revisions WHERE base_draft_id = ?1",
                    [base_draft_id],
                    |r| r.get(0),
                )
                .unwrap_or(1);
            tx.execute("INSERT INTO contents (body) VALUES (?1)", [content])
                .map_err(|e| e.to_string())?;
            let content_id = tx.last_insert_rowid();
            let src_ch = expected.and_then(|e| e.get("chapterNumber")).and_then(|v| v.as_i64());
            let src_ver = expected.and_then(|e| e.get("version")).and_then(|v| v.as_i64());
            let src_status = expected.and_then(|e| e.get("status")).and_then(|v| v.as_str());
            let src_content = expected.and_then(|e| e.get("content")).and_then(|v| v.as_str());
            tx.execute(
                "INSERT INTO revisions (base_draft_id, revision_index, revision_type, status, user_prompt, review_source_id, source_draft_chapter_number, source_draft_version, source_draft_status, source_content, content_id, word_count)
                 VALUES (?1, ?2, ?3, 'pending', ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![base_draft_id, next_idx, rev_type, user_prompt, review_source_id, src_ch, src_ver, src_status, src_content, content_id, wc],
            )
            .map_err(|e| e.to_string())?;
            let id = tx.last_insert_rowid();
            tx.commit().map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "id": id, "revisionIndex": next_idx }))
        }

        "db:revision-list" => {
            let base_draft_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let mut stmt = conn
                .prepare(
                    "SELECT id, base_draft_id, revision_index, revision_type, status, merged_to_draft_id,
                            user_prompt, review_source_id, content_id, word_count, created_at, updated_at
                     FROM revisions WHERE base_draft_id = ?1 ORDER BY revision_index ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows: Vec<Value> = stmt
                .query_map([base_draft_id], revision_meta_row)
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            Ok(Value::Array(rows))
        }

        "db:revision-get-pending" => {
            let base_draft_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let mut stmt = conn
                .prepare(
                    "SELECT id, base_draft_id, revision_index, revision_type, status, merged_to_draft_id,
                            user_prompt, review_source_id, content_id, word_count, created_at, updated_at
                     FROM revisions WHERE base_draft_id = ?1 AND status = 'pending' ORDER BY revision_index ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows: Vec<Value> = stmt
                .query_map([base_draft_id], revision_meta_row)
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            Ok(Value::Array(rows))
        }

        "db:revision-get-full" => {
            let rev_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let row = conn
                .query_row(
                    "SELECT r.id, r.base_draft_id, r.revision_index, r.revision_type, r.status, r.merged_to_draft_id,
                            r.user_prompt, r.review_source_id, r.content_id, r.word_count, r.created_at, r.updated_at,
                            c.body, r.source_draft_chapter_number, r.source_draft_version, r.source_draft_status, r.source_content
                     FROM revisions r JOIN contents c ON c.id = r.content_id
                     WHERE r.id = ?1",
                    [rev_id],
                    |r| {
                        let mut meta = revision_meta_row(r)?;
                        let base_id = r.get::<_, i64>(1)?;
                        meta["content"] = json!(r.get::<_, String>(12).unwrap_or_default());
                        meta["sourceDraft"] = build_source_draft_json(
                            base_id,
                            r.get::<_, Option<i64>>(13).ok().flatten(),
                            r.get::<_, Option<i64>>(14).ok().flatten(),
                            r.get::<_, Option<String>>(15).ok().flatten(),
                            r.get::<_, Option<String>>(16).ok().flatten(),
                        );
                        Ok(meta)
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(row.unwrap_or(Value::Null))
        }

        "db:revision-merge" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let rev_id = req.get("revisionId").and_then(|v| v.as_i64()).unwrap_or(0);
            let target_draft_id = req.get("targetDraftId").and_then(|v| v.as_i64()).unwrap_or(0);
            let expected_content = req.get("expectedDraftContent").and_then(|v| v.as_str());
            let merged_content = req.get("mergedContent").and_then(|v| v.as_str()).unwrap_or("");
            let wc = req
                .get("wordCount")
                .and_then(|v| v.as_i64())
                .unwrap_or_else(|| count_draft_units(merged_content));
            let tbl = draft_table_name(conn);
            let rev_info: Option<(i64, String, Option<i64>, Option<i64>)> = conn
                .query_row(
                    "SELECT base_draft_id, status, merged_to_draft_id, review_source_id FROM revisions WHERE id = ?1",
                    [rev_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let Some((base_draft_id, rev_status, merged_to_draft_id, review_source_id)) = rev_info else {
                return Ok(json!({ "success": false, "error": "REVISION_NOT_FOUND" }));
            };
            if base_draft_id != target_draft_id {
                return Ok(json!({ "success": false, "error": "REVISION_TARGET_CHANGED" }));
            }
            let draft_info: Option<(i64, i64, i64, String, String)> = conn
                .query_row(
                    &format!(
                        "SELECT d.chapter_number, d.version, d.content_id, d.status, c.body
                         FROM {tbl} d JOIN contents c ON c.id = d.content_id WHERE d.id = ?1 AND d.status IS NOT 'deleted'"
                    ),
                    [target_draft_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let Some((ch_num, version, content_id, status, current_body)) = draft_info else {
                return Ok(json!({ "success": false, "error": "DRAFT_NOT_FOUND" }));
            };
            let merged_hash = sha256_hex(merged_content);
            if rev_status == "merged" && merged_to_draft_id == Some(target_draft_id) && current_body == merged_content {
                let mut receipt = json!({
                    "revisionId": rev_id,
                    "targetDraftId": target_draft_id,
                    "status": "revised",
                    "wordCount": wc,
                    "idempotent": true,
                    "chapterNumber": ch_num,
                    "version": version,
                });
                if let Some(rid) = review_source_id {
                    receipt["reviewCycle"] = json!({
                        "cycleId": format!("cycle-{rid}"),
                        "mergedHash": merged_hash,
                        "disposition": "completed",
                    });
                }
                return Ok(json!({ "success": true, "receipt": receipt }));
            }
            if rev_status != "pending" {
                return Ok(json!({ "success": false, "error": "REVISION_NOT_PENDING" }));
            }
            if status == "finalized" {
                return Ok(json!({ "success": false, "error": "FINALIZED_DRAFT_IMMUTABLE" }));
            }
            if let Some(exp) = expected_content {
                if current_body != exp {
                    return Ok(json!({ "success": false, "error": "DRAFT_CONTENT_CONFLICT" }));
                }
            }
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            tx.execute("UPDATE contents SET body = ?1 WHERE id = ?2", params![merged_content, content_id])
                .map_err(|e| e.to_string())?;
            tx.execute(
                &format!("UPDATE {tbl} SET status = 'revised', word_count = ?1, updated_at = datetime('now') WHERE id = ?2"),
                params![wc, target_draft_id],
            )
            .map_err(|e| e.to_string())?;
            tx.execute(
                "UPDATE revisions SET status = 'merged', merged_to_draft_id = ?1, updated_at = datetime('now') WHERE id = ?2",
                params![target_draft_id, rev_id],
            )
            .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
            let mut receipt = json!({
                "revisionId": rev_id,
                "targetDraftId": target_draft_id,
                "status": "revised",
                "wordCount": wc,
                "idempotent": false,
                "chapterNumber": ch_num,
                "version": version,
            });
            if let Some(rid) = review_source_id {
                receipt["reviewCycle"] = json!({
                    "cycleId": format!("cycle-{rid}"),
                    "mergedHash": merged_hash,
                    "disposition": "not-required",
                });
            }
            Ok(json!({ "success": true, "receipt": receipt }))
        }

        "db:revision-mark-merged" => {
            let rev_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let target_draft_id = args.get(1).and_then(|v| v.as_i64());
            conn.execute(
                "UPDATE revisions SET status = 'merged', merged_to_draft_id = ?1, updated_at = datetime('now') WHERE id = ?2",
                params![target_draft_id, rev_id],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }

        "db:revision-mark-discarded" => {
            let rev_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            conn.execute(
                "UPDATE revisions SET status = 'discarded', updated_at = datetime('now') WHERE id = ?1",
                [rev_id],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }

        "db:revision-replace-pending" => {
            let base_draft_id = args.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let new_content = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let wc = count_draft_units(new_content);
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            tx.execute(
                "UPDATE revisions SET status = 'discarded', updated_at = datetime('now') WHERE base_draft_id = ?1 AND status = 'pending'",
                [base_draft_id],
            )
            .map_err(|e| e.to_string())?;
            let next_idx: i64 = tx
                .query_row(
                    "SELECT COALESCE(MAX(revision_index), 0) + 1 FROM revisions WHERE base_draft_id = ?1",
                    [base_draft_id],
                    |r| r.get(0),
                )
                .unwrap_or(1);
            tx.execute("INSERT INTO contents (body) VALUES (?1)", [new_content])
                .map_err(|e| e.to_string())?;
            let cid = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO revisions (base_draft_id, revision_index, revision_type, status, content_id, word_count)
                 VALUES (?1, ?2, 'refine', 'pending', ?3, ?4)",
                params![base_draft_id, next_idx, cid, wc],
            )
            .map_err(|e| e.to_string())?;
            let id = tx.last_insert_rowid();
            tx.commit().map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "id": id, "revisionIndex": next_idx }))
        }

        // ===== Post-Process Runs & Steps =====
        "db:post-process-create-run" => {
            let p = args.first().cloned().unwrap_or_else(|| json!({}));
            let run_id = Uuid::new_v4().to_string();
            let src_type = p.get("triggerSourceType").and_then(|v| v.as_str()).unwrap_or("");
            let mut src_id = p.get("triggerSourceId").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if let Some(fin_id) = p
                .get("finalizedSource")
                .and_then(|fs| fs.get("finalizationId"))
                .and_then(|v| v.as_str())
            {
                src_id = format!("finalization:{fin_id}");
            }
            let src_label = p.get("sourceLabel").and_then(|v| v.as_str()).unwrap_or("");
            let steps = p.get("steps").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO post_process_runs (id, trigger_source_type, trigger_source_id, source_label, all_critical_passed)
                 VALUES (?1, ?2, ?3, ?4, 0)",
                params![run_id, src_type, src_id, src_label],
            )
            .map_err(|e| e.to_string())?;
            for step in &steps {
                let key = step.get("key").and_then(|v| v.as_str()).unwrap_or("");
                let label = step.get("label").and_then(|v| v.as_str()).unwrap_or("");
                let critical = if step.get("critical").and_then(|v| v.as_bool()).unwrap_or(false) { 1 } else { 0 };
                tx.execute(
                    "INSERT INTO post_process_steps (run_id, step_key, label, critical) VALUES (?1, ?2, ?3, ?4)",
                    params![run_id, key, label, critical],
                )
                .map_err(|e| e.to_string())?;
            }
            tx.commit().map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "id": run_id }))
        }

        "db:post-process-get-latest-run" => {
            let src_type = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let src_id = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let row = conn
                .query_row(
                    "SELECT id, trigger_source_type, trigger_source_id, source_label, all_critical_passed, created_at, updated_at
                     FROM post_process_runs
                     WHERE trigger_source_type = ?1 AND trigger_source_id = ?2
                     ORDER BY created_at DESC LIMIT 1",
                    params![src_type, src_id],
                    |r| {
                        Ok(json!({
                            "id": r.get::<_, String>(0)?,
                            "triggerSourceType": r.get::<_, String>(1).unwrap_or_default(),
                            "triggerSourceId": r.get::<_, String>(2).unwrap_or_default(),
                            "sourceLabel": r.get::<_, String>(3).unwrap_or_default(),
                            "allCriticalPassed": r.get::<_, i64>(4).unwrap_or(0) != 0,
                            "createdAt": r.get::<_, String>(5).unwrap_or_default(),
                            "updatedAt": r.get::<_, String>(6).unwrap_or_default(),
                        }))
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(row.unwrap_or(Value::Null))
        }

        "db:post-process-get-steps" => {
            let run_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let mut stmt = conn
                .prepare(
                    "SELECT id, run_id, step_key, label, critical, ok, error_msg, attempt_count, completed_at, last_attempt_at
                     FROM post_process_steps WHERE run_id = ?1 ORDER BY id ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows: Vec<Value> = stmt
                .query_map([run_id], |r| {
                    Ok(json!({
                        "id": r.get::<_, i64>(0)?,
                        "runId": r.get::<_, String>(1)?,
                        "stepKey": r.get::<_, String>(2).unwrap_or_default(),
                        "label": r.get::<_, String>(3).unwrap_or_default(),
                        "critical": r.get::<_, i64>(4).unwrap_or(0) != 0,
                        "ok": r.get::<_, i64>(5).unwrap_or(0) != 0,
                        "errorMsg": r.get::<_, String>(6).unwrap_or_default(),
                        "attemptCount": r.get::<_, i64>(7).unwrap_or(0),
                        "completedAt": r.get::<_, String>(8).unwrap_or_default(),
                        "lastAttemptAt": r.get::<_, String>(9).unwrap_or_default(),
                    }))
                })
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            Ok(Value::Array(rows))
        }

        "db:post-process-mark-step-ok" => {
            let run_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let step_key = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let now = now_sqlite();
            let changed = conn
                .execute(
                    "UPDATE post_process_steps
                     SET ok = 1, error_msg = '', attempt_count = attempt_count + 1, completed_at = ?1, last_attempt_at = ?1
                     WHERE run_id = ?2 AND step_key = ?3",
                    params![now, run_id, step_key],
                )
                .map_err(|e| e.to_string())?;
            if changed == 0 {
                return Ok(json!({ "success": false, "error": "POST_PROCESS_STEP_NOT_FOUND" }));
            }
            let pending_critical: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM post_process_steps WHERE run_id = ?1 AND critical = 1 AND ok = 0",
                    [run_id],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let _ = conn.execute(
                "UPDATE post_process_runs SET all_critical_passed = ?1, updated_at = ?2 WHERE id = ?3",
                params![if pending_critical == 0 { 1 } else { 0 }, now, run_id],
            );
            Ok(json!({ "success": true, "allCriticalPassed": pending_critical == 0 }))
        }

        "db:post-process-mark-step-failed" => {
            let run_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let step_key = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let err = args.get(2).and_then(|v| v.as_str()).unwrap_or("");
            let now = now_sqlite();
            let changed = conn
                .execute(
                    "UPDATE post_process_steps
                     SET ok = 0, error_msg = ?1, attempt_count = attempt_count + 1, last_attempt_at = ?2
                     WHERE run_id = ?3 AND step_key = ?4",
                    params![err, now, run_id, step_key],
                )
                .map_err(|e| e.to_string())?;
            if changed == 0 {
                return Ok(json!({ "success": false, "error": "POST_PROCESS_STEP_NOT_FOUND" }));
            }
            let _ = conn.execute(
                "UPDATE post_process_runs SET all_critical_passed = 0, updated_at = ?1 WHERE id = ?2",
                params![now, run_id],
            );
            Ok(json!({ "success": true }))
        }

        "db:post-process-is-all-passed" => {
            let first = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let second_opt = args.get(1).and_then(|v| v.as_str());
            let run_id_opt: Option<String> = if let Some(src_id) = second_opt {
                conn.query_row(
                    "SELECT id FROM post_process_runs
                     WHERE trigger_source_type = ?1 AND trigger_source_id = ?2
                     ORDER BY created_at DESC LIMIT 1",
                    params![first, src_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?
            } else {
                Some(first.to_string())
            };
            let Some(run_id) = run_id_opt else {
                return Ok(json!(false));
            };
            let exists: bool = conn
                .query_row(
                    "SELECT 1 FROM post_process_runs WHERE id = ?1 LIMIT 1",
                    [&run_id],
                    |_| Ok(true),
                )
                .unwrap_or(false);
            if !exists {
                return Ok(json!(false));
            }
            let pending: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM post_process_steps WHERE run_id = ?1 AND critical = 1 AND ok = 0",
                    [&run_id],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            Ok(json!(pending == 0))
        }

        // ===== Recovery Candidates =====
        "db:recovery-candidate-list" => {
            let mut stmt = conn
                .prepare(
                    "SELECT id, kind, scope_key, status, payload_json, created_at, updated_at
                     FROM recovery_candidates WHERE status != 'resolved' ORDER BY updated_at DESC",
                )
                .map_err(|e| e.to_string())?;
            let rows: Vec<Value> = stmt
                .query_map([], |r| {
                    let payload: Value = serde_json::from_str(&r.get::<_, String>(4).unwrap_or_else(|_| "{}".into()))
                        .unwrap_or_else(|_| json!({}));
                    Ok(json!({
                        "id": r.get::<_, String>(0)?,
                        "kind": r.get::<_, String>(1).unwrap_or_default(),
                        "scopeKey": r.get::<_, String>(2).unwrap_or_default(),
                        "status": r.get::<_, String>(3).unwrap_or_default(),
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

        "db:recovery-candidate-record" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let id = req
                .get("id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(String::from)
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            let kind = req.get("kind").and_then(|v| v.as_str()).unwrap_or("draft");
            let scope_key = req.get("scopeKey").and_then(|v| v.as_str()).unwrap_or("");
            let status = req.get("status").and_then(|v| v.as_str()).unwrap_or("pending");
            let payload = serde_json::to_string(&req).unwrap_or_else(|_| "{}".into());
            let now = now_sqlite();
            conn.execute(
                "INSERT INTO recovery_candidates (id, kind, scope_key, status, payload_json, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
                 ON CONFLICT(id) DO UPDATE SET status = excluded.status, payload_json = excluded.payload_json, updated_at = excluded.updated_at",
                params![id, kind, scope_key, status, payload, now],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "id": id }))
        }

        "db:recovery-candidate-update" => {
            let id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let patch = args.get(1).cloned().unwrap_or_else(|| json!({}));
            let status = patch.get("status").and_then(|v| v.as_str()).unwrap_or("pending");
            let payload = serde_json::to_string(&patch).unwrap_or_else(|_| "{}".into());
            conn.execute(
                "UPDATE recovery_candidates SET status = ?1, payload_json = ?2, updated_at = datetime('now') WHERE id = ?3",
                params![status, payload, id],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }

        "db:recovery-candidate-resolve" => {
            let id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            conn.execute(
                "UPDATE recovery_candidates SET status = 'resolved', updated_at = datetime('now') WHERE id = ?1",
                [id],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }

        // ===== LLM Calls & Finalization Link =====
        "db:log-llm-call" => {
            let p = args.first().cloned().unwrap_or_else(|| json!({}));
            let model_id = p.get("modelId").and_then(|v| v.as_str()).unwrap_or("");
            let model_name = p.get("modelName").and_then(|v| v.as_str()).unwrap_or("");
            let purpose = p.get("purpose").and_then(|v| v.as_str()).unwrap_or("");
            let prompt_tokens = p.get("promptTokens").and_then(|v| v.as_i64()).unwrap_or(0);
            let completion_tokens = p.get("completionTokens").and_then(|v| v.as_i64()).unwrap_or(0);
            let total_tokens = p
                .get("totalTokens")
                .and_then(|v| v.as_i64())
                .unwrap_or(prompt_tokens + completion_tokens);
            let duration_ms = p.get("durationMs").and_then(|v| v.as_i64()).unwrap_or(0);
            let success = if p.get("success").and_then(|v| v.as_bool()).unwrap_or(true) { 1 } else { 0 };
            let err = p.get("errorMessage").and_then(|v| v.as_str()).unwrap_or("");
            conn.execute(
                "INSERT INTO llm_calls (model_id, model_name, purpose, prompt_tokens, completion_tokens, total_tokens, duration_ms, success, error_message)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![model_id, model_name, purpose, prompt_tokens, completion_tokens, total_tokens, duration_ms, success, err],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "id": conn.last_insert_rowid() }))
        }

        "db:get-llm-history" => {
            let limit = args.first().and_then(|v| v.as_i64()).unwrap_or(100).clamp(1, 500);
            let mut stmt = conn
                .prepare(
                    "SELECT id, model_id, model_name, purpose, prompt_tokens, completion_tokens, total_tokens, duration_ms, success, error_message, created_at
                     FROM llm_calls ORDER BY id DESC LIMIT ?1",
                )
                .map_err(|e| e.to_string())?;
            let rows: Vec<Value> = stmt
                .query_map([limit], |r| {
                    Ok(json!({
                        "id": r.get::<_, i64>(0)?,
                        "modelId": r.get::<_, String>(1).unwrap_or_default(),
                        "modelName": r.get::<_, String>(2).unwrap_or_default(),
                        "purpose": r.get::<_, String>(3).unwrap_or_default(),
                        "promptTokens": r.get::<_, i64>(4).unwrap_or(0),
                        "completionTokens": r.get::<_, i64>(5).unwrap_or(0),
                        "totalTokens": r.get::<_, i64>(6).unwrap_or(0),
                        "durationMs": r.get::<_, i64>(7).unwrap_or(0),
                        "success": r.get::<_, i64>(8).unwrap_or(1) != 0,
                        "errorMessage": r.get::<_, String>(9).unwrap_or_default(),
                        "createdAt": r.get::<_, String>(10).unwrap_or_default(),
                    }))
                })
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            Ok(Value::Array(rows))
        }

        "db:get-llm-stats" => {
            let (total_calls, total_tokens, prompt_tokens, completion_tokens) = conn
                .query_row(
                    "SELECT COUNT(*), COALESCE(SUM(total_tokens), 0), COALESCE(SUM(prompt_tokens), 0), COALESCE(SUM(completion_tokens), 0) FROM llm_calls",
                    [],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)),
                )
                .unwrap_or((0, 0, 0, 0));
            Ok(json!({
                "totalCalls": total_calls,
                "totalTokens": total_tokens,
                "promptTokens": prompt_tokens,
                "completionTokens": completion_tokens,
            }))
        }

        "db:finalization-link-knowledge-document" => {
            let fin_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let doc_id = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            conn.execute(
                "UPDATE finalization_outbox_all SET knowledge_document_id = ?1, updated_at = datetime('now') WHERE finalization_id = ?2",
                params![doc_id, fin_id],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }

        _ => Err(format!("UNHANDLED_REVIEW_WORKFLOW_CHANNEL:{channel}")),
    }
}
