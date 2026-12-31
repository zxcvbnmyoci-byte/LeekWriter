use std::fs;
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::handlers::db_core::{create_draft_record, draft_table_name, update_project_core_from_json};
use crate::state::{count_draft_units, now_iso, now_sqlite, sha256_hex};

/// 从 EPUB 压缩包或纯文本/Markdown 文件中提取纯文本内容（纯 Rust，零 Node 依赖）。
pub fn extract_manuscript_text(path: &Path) -> Result<String, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "epub" {
        return extract_epub_text(path);
    }
    fs::read_to_string(path).map_err(|e| e.to_string())
}

pub fn extract_epub_text(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    if archive.len() > 2_000 {
        return Err("EPUB_ENTRY_LIMIT_EXCEEDED".into());
    }
    let mut html_entries: Vec<(String, String)> = Vec::new();
    let mut total_bytes: u64 = 0;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(name) = entry.enclosed_name().map(|p| p.to_string_lossy().to_string()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if !(lower.ends_with(".xhtml") || lower.ends_with(".html") || lower.ends_with(".htm")) {
            continue;
        }
        let mut limited = entry.take(8 * 1024 * 1024);
        let mut buf = Vec::new();
        limited.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        total_bytes = total_bytes.saturating_add(buf.len() as u64);
        if total_bytes > 64 * 1024 * 1024 {
            return Err("EPUB_TOO_LARGE".into());
        }
        let raw = String::from_utf8_lossy(&buf);
        let plain = strip_html_tags(&raw);
        if !plain.trim().is_empty() {
            html_entries.push((name, plain));
        }
    }
    html_entries.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(html_entries
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n\n"))
}

fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '&' {
            out.push(ch);
            continue;
        }
        let mut entity = String::new();
        let mut closed = false;
        while let Some(&next) = chars.peek() {
            if next == ';' {
                chars.next();
                closed = true;
                break;
            }
            if next.is_whitespace() || next == '&' || entity.len() >= 12 {
                break;
            }
            entity.push(next);
            chars.next();
        }
        if !closed {
            out.push('&');
            out.push_str(&entity);
            continue;
        }
        match entity.as_str() {
            "nbsp" => out.push(' '),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "amp" => out.push('&'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            num if num.starts_with("#x") || num.starts_with("#X") => {
                if let Some(decoded) = u32::from_str_radix(&num[2..], 16).ok().and_then(char::from_u32) {
                    out.push(decoded);
                } else {
                    out.push('&');
                    out.push_str(&entity);
                    out.push(';');
                }
            }
            num if num.starts_with('#') => {
                if let Some(decoded) = num[1..].parse::<u32>().ok().and_then(char::from_u32) {
                    out.push(decoded);
                } else {
                    out.push('&');
                    out.push_str(&entity);
                    out.push(';');
                }
            }
            _ => {
                out.push('&');
                out.push_str(&entity);
                out.push(';');
            }
        }
    }
    out
}

pub fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    let mut in_comment = false;
    let mut in_script = false;
    let mut in_style = false;
    let lower_bytes = input.as_bytes();
    let len = lower_bytes.len();
    let mut i = 0usize;

    let starts_ascii_ci = |pos: usize, pat: &[u8]| -> bool {
        if pos + pat.len() > len {
            return false;
        }
        lower_bytes[pos..pos + pat.len()]
            .iter()
            .zip(pat.iter())
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
    };

    while i < len {
        if in_comment {
            if starts_ascii_ci(i, b"-->") {
                i += 3;
                in_comment = false;
            } else {
                i += 1;
            }
            continue;
        }
        if in_script {
            if starts_ascii_ci(i, b"</script>") {
                i += 9;
                in_script = false;
            } else {
                i += 1;
            }
            continue;
        }
        if in_style {
            if starts_ascii_ci(i, b"</style>") {
                i += 8;
                in_style = false;
            } else {
                i += 1;
            }
            continue;
        }
        if in_tag {
            if lower_bytes[i] == b'>' {
                in_tag = false;
            }
            i += 1;
            continue;
        }
        if lower_bytes[i] == b'<' {
            if starts_ascii_ci(i, b"<!--") {
                in_comment = true;
                i += 4;
                continue;
            }
            if starts_ascii_ci(i, b"<script")
                && lower_bytes
                    .get(i + 7)
                    .is_some_and(|b| matches!(b, b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/'))
            {
                in_script = true;
                i += 7;
                continue;
            }
            if starts_ascii_ci(i, b"<style")
                && lower_bytes
                    .get(i + 6)
                    .is_some_and(|b| matches!(b, b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/'))
            {
                in_style = true;
                i += 6;
                continue;
            }
            if starts_ascii_ci(i, b"</p")
                || starts_ascii_ci(i, b"<br")
                || starts_ascii_ci(i, b"</div")
                || starts_ascii_ci(i, b"</h")
                || starts_ascii_ci(i, b"</li")
            {
                out.push('\n');
            }
            in_tag = true;
            i += 1;
            continue;
        }
        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    decode_html_entities(&out)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn read_run_snapshot(conn: &Connection, run_id: &str) -> Option<Value> {
    conn.query_row(
        "SELECT id, project_path, stage, status, lease_id, lease_expires_at,
                source_files_json, total_chapters, processed_chapters,
                global_facts_json, last_error, created_at, updated_at
         FROM import_runs WHERE id = ?1",
        [run_id],
        |r| {
            let files: Value = serde_json::from_str(&r.get::<_, String>(6).unwrap_or_else(|_| "[]".into()))
                .unwrap_or_else(|_| json!([]));
            let facts: Value = serde_json::from_str(&r.get::<_, String>(9).unwrap_or_else(|_| "{}".into()))
                .unwrap_or_else(|_| json!({}));
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "runId": r.get::<_, String>(0)?,
                "projectPath": r.get::<_, String>(1).unwrap_or_default(),
                "stage": r.get::<_, String>(2).unwrap_or_else(|_| "inspection".into()),
                "status": r.get::<_, String>(3).unwrap_or_else(|_| "running".into()),
                "leaseId": r.get::<_, String>(4).unwrap_or_default(),
                "leaseExpiresAt": r.get::<_, String>(5).unwrap_or_default(),
                "sourceFiles": files,
                "totalChapters": r.get::<_, i64>(7).unwrap_or(0),
                "processedChapters": r.get::<_, i64>(8).unwrap_or(0),
                "globalFacts": facts,
                "lastError": r.get::<_, String>(10).unwrap_or_default(),
                "createdAt": r.get::<_, String>(11).unwrap_or_default(),
                "updatedAt": r.get::<_, String>(12).unwrap_or_default(),
            }))
        },
    )
    .optional()
    .ok()
    .flatten()
}

pub fn handle(conn: &Connection, channel: &str, args: &[Value]) -> Result<Value, String> {
    match channel {
        "db:import-run-list-resumable" => {
            let project_path = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let mut stmt = conn
                .prepare(
                    "SELECT id FROM import_runs
                     WHERE status IN ('running', 'paused', 'inspection', 'parsing', 'failed')
                       AND (?1 = '' OR project_path = ?1)
                     ORDER BY updated_at DESC LIMIT 20",
                )
                .map_err(|e| e.to_string())?;
            let ids: Vec<String> = stmt
                .query_map([project_path], |r| r.get(0))
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            let runs: Vec<Value> = ids
                .iter()
                .filter_map(|id| read_run_snapshot(conn, id))
                .collect();
            Ok(Value::Array(runs))
        }

        "db:import-run-get" => {
            let run_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            Ok(read_run_snapshot(conn, run_id).unwrap_or(Value::Null))
        }

        "db:import-run-list-chapters" => {
            let run_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let mut stmt = conn
                .prepare(
                    "SELECT chapter_number, title, content, word_count, status, blueprint_json, summary_text
                     FROM import_run_chapters WHERE run_id = ?1 ORDER BY chapter_number ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows: Vec<Value> = stmt
                .query_map([run_id], |r| {
                    let bp: Value = serde_json::from_str(&r.get::<_, String>(5).unwrap_or_else(|_| "null".into()))
                        .unwrap_or(Value::Null);
                    Ok(json!({
                        "chapterNumber": r.get::<_, i64>(0)?,
                        "title": r.get::<_, String>(1).unwrap_or_default(),
                        "content": r.get::<_, String>(2).unwrap_or_default(),
                        "wordCount": r.get::<_, i64>(3).unwrap_or(0),
                        "status": r.get::<_, String>(4).unwrap_or_else(|_| "pending".into()),
                        "blueprint": bp,
                        "summary": r.get::<_, String>(6).unwrap_or_default(),
                    }))
                })
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            Ok(Value::Array(rows))
        }

        "db:import-run-prepare-inspection" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let run_id = req
                .get("runId")
                .or_else(|| req.get("id"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(String::from)
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            let project_path = req
                .get("projectPath")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let files_json = req
                .get("sourceFiles")
                .or_else(|| req.get("files"))
                .map(|v| serde_json::to_string(v).unwrap_or_else(|_| "[]".into()))
                .unwrap_or_else(|| "[]".into());
            let lease_id = Uuid::new_v4().to_string();
            let now = now_sqlite();
            let expires = (chrono::Utc::now() + chrono::Duration::minutes(15)).to_rfc3339();
            conn.execute(
                "INSERT INTO import_runs (id, project_path, stage, status, lease_id, lease_expires_at, source_files_json, total_chapters, processed_chapters, global_facts_json, last_error, created_at, updated_at)
                 VALUES (?1, ?2, 'inspection', 'inspection', ?3, ?4, ?5, 0, 0, '{}', '', ?6, ?6)
                 ON CONFLICT(id) DO UPDATE SET
                   stage = 'inspection',
                   status = 'inspection',
                   lease_id = excluded.lease_id,
                   lease_expires_at = excluded.lease_expires_at,
                   source_files_json = excluded.source_files_json,
                   updated_at = excluded.updated_at",
                params![run_id, project_path, lease_id, expires, files_json, now],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({
                "success": true,
                "run": read_run_snapshot(conn, &run_id),
                "lease": { "runId": run_id, "leaseId": lease_id, "expiresAt": expires }
            }))
        }

        "db:import-run-finalize-parsing" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let run_id = req
                .get("runId")
                .or_else(|| req.get("id"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let chapters = req
                .get("chapters")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM import_run_chapters WHERE run_id = ?1", [run_id])
                .map_err(|e| e.to_string())?;
            for (idx, ch) in chapters.iter().enumerate() {
                let ch_num = ch
                    .get("chapterNumber")
                    .and_then(|v| v.as_i64())
                    .unwrap_or((idx + 1) as i64);
                let title = ch
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let content = ch.get("content").and_then(|v| v.as_str()).unwrap_or("");
                let wc = ch
                    .get("wordCount")
                    .and_then(|v| v.as_i64())
                    .unwrap_or_else(|| count_draft_units(content));
                tx.execute(
                    "INSERT INTO import_run_chapters (run_id, chapter_number, title, content, word_count, status)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'parsed')",
                    params![run_id, ch_num, title, content, wc],
                )
                .map_err(|e| e.to_string())?;
            }
            let total = chapters.len() as i64;
            tx.execute(
                "UPDATE import_runs SET stage = 'parsed', status = 'running', total_chapters = ?1, updated_at = datetime('now') WHERE id = ?2",
                params![total, run_id],
            )
            .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
            Ok(json!({
                "success": true,
                "run": read_run_snapshot(conn, run_id),
                "totalChapters": total
            }))
        }

        "db:import-run-author-preview" => {
            let run_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let Some(run) = read_run_snapshot(conn, run_id) else {
                return Ok(Value::Null);
            };
            let mut stmt = conn
                .prepare(
                    "SELECT chapter_number, title, word_count, status FROM import_run_chapters WHERE run_id = ?1 ORDER BY chapter_number ASC",
                )
                .map_err(|e| e.to_string())?;
            let chapters: Vec<Value> = stmt
                .query_map([run_id], |r| {
                    Ok(json!({
                        "chapterNumber": r.get::<_, i64>(0)?,
                        "title": r.get::<_, String>(1).unwrap_or_default(),
                        "wordCount": r.get::<_, i64>(2).unwrap_or(0),
                        "status": r.get::<_, String>(3).unwrap_or_default(),
                    }))
                })
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            let total_words: i64 = chapters
                .iter()
                .filter_map(|c| c.get("wordCount").and_then(|v| v.as_i64()))
                .sum();
            Ok(json!({
                "runId": run_id,
                "run": run,
                "chapterCount": chapters.len(),
                "totalWords": total_words,
                "chapters": chapters,
            }))
        }

        "db:import-run-advance-stage" => {
            let run_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let stage = args
                .get(1)
                .and_then(|v| v.as_str().or_else(|| v.get("stage").and_then(|s| s.as_str())))
                .unwrap_or("running");
            conn.execute(
                "UPDATE import_runs SET stage = ?1, updated_at = datetime('now') WHERE id = ?2",
                params![stage, run_id],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "run": read_run_snapshot(conn, run_id) }))
        }

        "db:import-run-renew-execution" => {
            let run_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let lease_id = args
                .get(1)
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(String::from)
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            let expires = (chrono::Utc::now() + chrono::Duration::minutes(15)).to_rfc3339();
            conn.execute(
                "UPDATE import_runs SET lease_id = ?1, lease_expires_at = ?2, updated_at = datetime('now') WHERE id = ?3",
                params![lease_id, expires, run_id],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({
                "success": true,
                "lease": { "runId": run_id, "leaseId": lease_id, "expiresAt": expires }
            }))
        }

        "db:import-run-complete-batch" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let run_id = req.get("runId").and_then(|v| v.as_str()).unwrap_or("");
            let chapters = req
                .get("chapters")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            for ch in &chapters {
                let ch_num = ch.get("chapterNumber").and_then(|v| v.as_i64()).unwrap_or(0);
                let bp = ch
                    .get("blueprint")
                    .map(|v| serde_json::to_string(v).unwrap_or_else(|_| "null".into()))
                    .unwrap_or_else(|| "null".into());
                let summary = ch.get("summary").and_then(|v| v.as_str()).unwrap_or("");
                tx.execute(
                    "UPDATE import_run_chapters SET status = 'completed', blueprint_json = ?1, summary_text = ?2
                     WHERE run_id = ?3 AND chapter_number = ?4",
                    params![bp, summary, run_id, ch_num],
                )
                .map_err(|e| e.to_string())?;
            }
            let done_count: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM import_run_chapters WHERE run_id = ?1 AND status = 'completed'",
                    [run_id],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            tx.execute(
                "UPDATE import_runs SET processed_chapters = ?1, updated_at = datetime('now') WHERE id = ?2",
                params![done_count, run_id],
            )
            .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "processedChapters": done_count, "run": read_run_snapshot(conn, run_id) }))
        }

        "db:import-run-complete" => {
            let run_id = args
                .first()
                .and_then(|v| v.as_str().or_else(|| v.get("runId").and_then(|s| s.as_str())))
                .unwrap_or("");
            conn.execute(
                "UPDATE import_runs SET stage = 'completed', status = 'completed', updated_at = datetime('now') WHERE id = ?1",
                [run_id],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "run": read_run_snapshot(conn, run_id) }))
        }

        "db:import-run-fail" => {
            let run_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let err = args.get(1).and_then(|v| v.as_str()).unwrap_or("IMPORT_FAILED");
            conn.execute(
                "UPDATE import_runs SET status = 'failed', last_error = ?1, updated_at = datetime('now') WHERE id = ?2",
                params![err, run_id],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "run": read_run_snapshot(conn, run_id) }))
        }

        "db:import-run-request-cancel" | "db:import-run-cancel-at-boundary" => {
            let run_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            conn.execute(
                "UPDATE import_runs SET status = 'cancelled', updated_at = datetime('now') WHERE id = ?1",
                [run_id],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "run": read_run_snapshot(conn, run_id) }))
        }

        "db:import-run-restart" | "db:import-run-start-resume" => {
            let run_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let lease_id = Uuid::new_v4().to_string();
            let expires = (chrono::Utc::now() + chrono::Duration::minutes(15)).to_rfc3339();
            conn.execute(
                "UPDATE import_runs SET status = 'running', lease_id = ?1, lease_expires_at = ?2, last_error = '', updated_at = datetime('now') WHERE id = ?3",
                params![lease_id, expires, run_id],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({
                "success": true,
                "run": read_run_snapshot(conn, run_id),
                "lease": { "runId": run_id, "leaseId": lease_id, "expiresAt": expires }
            }))
        }

        "db:import-run-effect-receipt-prepare" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let receipt_id = req
                .get("receiptId")
                .or_else(|| req.get("effectKey"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(String::from)
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            let run_id = req.get("runId").and_then(|v| v.as_str()).unwrap_or("");
            let payload_json = serde_json::to_string(&req).unwrap_or_else(|_| "{}".into());
            let now = now_sqlite();
            conn.execute(
                "INSERT INTO import_run_effect_receipts (receipt_id, run_id, status, payload_json, created_at, updated_at)
                 VALUES (?1, ?2, 'prepared', ?3, ?4, ?4)
                 ON CONFLICT(receipt_id) DO UPDATE SET payload_json = excluded.payload_json, updated_at = excluded.updated_at",
                params![receipt_id, run_id, payload_json, now],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({
                "success": true,
                "receiptId": receipt_id,
                "status": "prepared"
            }))
        }

        "db:import-run-effect-receipt-get" => {
            let receipt_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let row = conn
                .query_row(
                    "SELECT receipt_id, run_id, status, payload_json, created_at, updated_at
                     FROM import_run_effect_receipts WHERE receipt_id = ?1",
                    [receipt_id],
                    |r| {
                        let payload: Value = serde_json::from_str(&r.get::<_, String>(3).unwrap_or_else(|_| "{}".into()))
                            .unwrap_or_else(|_| json!({}));
                        Ok(json!({
                            "receiptId": r.get::<_, String>(0)?,
                            "runId": r.get::<_, String>(1).unwrap_or_default(),
                            "status": r.get::<_, String>(2).unwrap_or_default(),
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

        "db:import-run-effect-receipt-commit" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let receipt_id = req
                .get("receiptId")
                .or_else(|| req.get("effectKey"))
                .and_then(|v| v.as_str())
                .or_else(|| args.first().and_then(|v| v.as_str()))
                .unwrap_or("");
            conn.execute(
                "UPDATE import_run_effect_receipts SET status = 'committed', updated_at = datetime('now') WHERE receipt_id = ?1",
                [receipt_id],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "receiptId": receipt_id, "status": "committed" }))
        }

        "db:import-global-facts-commit" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            if let Some(core_patch) = req.get("projectCore").or_else(|| req.get("core")) {
                update_project_core_from_json(conn, core_patch)?;
            } else {
                update_project_core_from_json(conn, &req)?;
            }
            if let Some(run_id) = req.get("runId").and_then(|v| v.as_str()) {
                let facts_json = serde_json::to_string(&req).unwrap_or_else(|_| "{}".into());
                let _ = conn.execute(
                    "UPDATE import_runs SET global_facts_json = ?1, updated_at = datetime('now') WHERE id = ?2",
                    params![facts_json, run_id],
                );
            }
            Ok(json!({
                "success": true,
                "committedAt": now_iso(),
                "payloadHash": sha256_hex(&serde_json::to_string(&req).unwrap_or_default()),
            }))
        }

        "db:draft-import-finalized-batch" => {
            let items = args
                .first()
                .and_then(|v| v.as_array().or_else(|| v.get("chapters").and_then(|c| c.as_array())))
                .cloned()
                .unwrap_or_default();
            if items.is_empty() {
                return Ok(json!({ "success": true, "importedCount": 0, "draftIds": [] }));
            }
            let tbl = draft_table_name(conn);
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            let now = now_sqlite();
            let mut draft_ids = Vec::with_capacity(items.len());
            for (idx, item) in items.iter().enumerate() {
                let ch_num = item
                    .get("chapterNumber")
                    .and_then(|v| v.as_i64())
                    .unwrap_or((idx + 1) as i64);
                let title = item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("第{ch_num}章"));
                let content = item.get("content").and_then(|v| v.as_str()).unwrap_or("");
                let wc = count_draft_units(content);
                let _ = tx.execute(
                    "INSERT INTO blueprints (chapter_number, title, updated_at) VALUES (?1, ?2, datetime('now'))
                     ON CONFLICT(chapter_number) DO UPDATE SET title = excluded.title, updated_at = datetime('now')",
                    params![ch_num, title],
                );
                let draft_id = create_draft_record(&tx, ch_num, "import", content)?;
                tx.execute(
                    &format!(
                        "UPDATE {tbl} SET status = 'superseded', updated_at = datetime('now')
                         WHERE chapter_number = ?1 AND status = 'finalized' AND id != ?2"
                    ),
                    params![ch_num, draft_id],
                )
                .map_err(|e| e.to_string())?;
                tx.execute(
                    &format!("UPDATE {tbl} SET status = 'finalized', word_count = ?1, updated_at = datetime('now') WHERE id = ?2"),
                    params![wc, draft_id],
                )
                .map_err(|e| e.to_string())?;
                let fin_id = Uuid::new_v4().to_string();
                let hash = sha256_hex(content);
                let target_file = format!("Chapter_{ch_num}.md");
                tx.execute(
                    "INSERT INTO finalization_outbox_all (finalization_id, draft_id, chapter_number, chapter_title, content_hash, content_revision, content_snapshot, target_file_name, publication_status, published_at, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7, 'published', ?8, ?8, ?8)",
                    params![fin_id, draft_id, ch_num, title, hash, content, target_file, now],
                )
                .map_err(|e| e.to_string())?;
                draft_ids.push(draft_id);
            }
            tx.commit().map_err(|e| e.to_string())?;
            Ok(json!({
                "success": true,
                "importedCount": draft_ids.len(),
                "draftIds": draft_ids,
            }))
        }

        _ => Err(format!("UNHANDLED_IMPORT_RUN_CHANNEL:{channel}")),
    }
}
