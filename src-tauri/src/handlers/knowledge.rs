use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use walkdir::WalkDir;

use crate::handlers::import_run::extract_manuscript_text;
use crate::state::{now_sqlite, AppState};

pub const LOCAL_VECTOR_DIM: usize = 128;
const MAX_KB_FILE_BYTES: u64 = 32 * 1024 * 1024;

fn split_long_paragraph(para: &str, max_chars: usize) -> Vec<String> {
    let mut parts = Vec::new();
    let mut buf = String::new();
    let mut count = 0usize;
    for ch in para.chars() {
        buf.push(ch);
        count += 1;
        let is_break = matches!(ch, '。' | '！' | '？' | '.' | '!' | '?' | '\n');
        if (count >= max_chars) || (is_break && count >= (max_chars * 3) / 4) {
            let trimmed = buf.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_string());
            }
            buf.clear();
            count = 0;
        }
    }
    let tail = buf.trim();
    if !tail.is_empty() {
        parts.push(tail.to_string());
    }
    parts
}

fn chunk_text(text: &str, max_chars: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for para in text.split("\n\n") {
        let p = para.trim();
        if p.is_empty() {
            continue;
        }
        if p.chars().count() > max_chars {
            if !current.is_empty() {
                chunks.push(std::mem::take(&mut current));
            }
            chunks.extend(split_long_paragraph(p, max_chars));
            continue;
        }
        if !current.is_empty() && current.chars().count() + p.chars().count() + 2 > max_chars {
            chunks.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push_str("\n\n");
        }
        current.push_str(p);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    if chunks.is_empty() && !text.trim().is_empty() {
        chunks.push(text.trim().to_string());
    }
    chunks
}

/// 纯 Rust 轻量化本地语义特征向量（128 维 L2 归一化特征哈希：中文 2-gram + 英文词项 + SHA-256 符号投影）。
/// 零外部原生库依赖（无需 LanceDB / ONNX），可直接存入 SQLite BLOB 并做高精度余弦相似度检索。
pub fn compute_local_embedding(text: &str) -> Vec<f32> {
    let mut vec = vec![0.0f32; LOCAL_VECTOR_DIM];
    let lower = text.trim().to_lowercase();
    if lower.is_empty() {
        return vec;
    }

    let mut add_feature = |feat: &str, weight: f32| {
        let digest = Sha256::digest(feat.as_bytes());
        let bucket = (u16::from_le_bytes([digest[0], digest[1]]) as usize) % LOCAL_VECTOR_DIM;
        let sign = if digest[2] & 1 == 0 { 1.0f32 } else { -1.0f32 };
        vec[bucket] += sign * weight;
    };

    for token in lower.split(|c: char| !c.is_alphanumeric()) {
        if token.chars().count() >= 2 {
            add_feature(token, 1.5);
        }
    }

    let chars: Vec<char> = lower.chars().filter(|c| !c.is_whitespace()).collect();
    if chars.len() >= 2 {
        for w in chars.windows(2) {
            let gram: String = w.iter().collect();
            add_feature(&gram, 1.0);
        }
    }
    if chars.len() >= 3 {
        for w in chars.windows(3) {
            let gram: String = w.iter().collect();
            add_feature(&gram, 0.7);
        }
    }

    let norm = vec.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 0.0 {
        for v in &mut vec {
            *v /= norm;
        }
    }
    vec
}

fn encode_embedding(vec: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(vec.len() * 4);
    for &f in vec {
        bytes.extend_from_slice(&f.to_le_bytes());
    }
    bytes
}

fn decode_embedding(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    dot.max(0.0) as f64
}

fn lexical_score(query: &str, chunk: &str) -> f64 {
    let q_lower = query.trim().to_lowercase();
    if q_lower.is_empty() {
        return 0.0;
    }
    let c_lower = chunk.to_lowercase();
    let mut score = 0.0;
    if c_lower.contains(&q_lower) {
        score += 1.0;
    }
    for token in q_lower.split_whitespace() {
        if token.len() >= 2 && c_lower.contains(token) {
            score += 0.4;
        }
    }
    let chars: Vec<char> = q_lower.chars().filter(|c| !c.is_whitespace()).collect();
    if chars.len() >= 2 {
        let mut hits = 0usize;
        let total = chars.len() - 1;
        for w in chars.windows(2) {
            let gram: String = w.iter().collect();
            if c_lower.contains(&gram) {
                hits += 1;
            }
        }
        if total > 0 {
            score += (hits as f64) / (total as f64);
        }
    }
    score
}

pub fn reindex_document_chunks(conn: &Connection, doc_id: &str, content: &str) -> Result<usize, String> {
    let chunks = chunk_text(content, 600);
    let now = now_sqlite();
    conn.execute("DELETE FROM knowledge_chunks WHERE document_id = ?1", [doc_id])
        .map_err(|e| e.to_string())?;
    for (idx, chunk) in chunks.iter().enumerate() {
        let emb = compute_local_embedding(chunk);
        let blob = encode_embedding(&emb);
        let chunk_id = format!("{doc_id}:{idx}");
        conn.execute(
            "INSERT INTO knowledge_chunks (id, document_id, chunk_index, text, embedding, embedding_dim, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![chunk_id, doc_id, idx as i64, chunk, blob, LOCAL_VECTOR_DIM as i64, now],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(chunks.len().max(1))
}

/// 兼容旧库：对仅有 knowledge_documents 而尚未持久化 chunk 的文档按需补建索引。
fn ensure_missing_chunks_indexed(conn: &Connection) {
    let mut unindexed: Vec<(String, String)> = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT d.id, d.content FROM knowledge_documents d
         WHERE NOT EXISTS (SELECT 1 FROM knowledge_chunks c WHERE c.document_id = d.id)",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1).unwrap_or_default()))
        }) {
            unindexed.extend(rows.flatten());
        }
    }
    for (doc_id, content) in unindexed {
        let _ = reindex_document_chunks(conn, &doc_id, &content);
    }
}

pub(crate) fn insert_kb_doc(
    conn: &Connection,
    title: &str,
    source_name: &str,
    category: &str,
    content: &str,
) -> Result<(String, usize), String> {
    let id = Uuid::new_v4().to_string();
    let char_count = content.chars().count() as i64;
    let now = now_sqlite();
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO knowledge_documents (id, title, source_name, category, content, char_count, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
        params![id, title, source_name, category, content, char_count, now],
    )
    .map_err(|e| e.to_string())?;
    let chunk_count = reindex_document_chunks(&tx, &id, content)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok((id, chunk_count))
}

fn is_supported_kb_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "txt" | "md" | "markdown" | "json" | "epub"
    )
}

pub fn search_kb_docs(conn: &Connection, query: &str, top_k: usize) -> Vec<Value> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    ensure_missing_chunks_indexed(conn);
    let q_emb = compute_local_embedding(query);
    let mut hits: Vec<(f64, Value)> = Vec::new();

    if let Ok(mut stmt) = conn.prepare(
        "SELECT c.id, c.document_id, d.title, d.source_name, c.text, c.embedding
         FROM knowledge_chunks c
         JOIN knowledge_documents d ON d.id = c.document_id",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2).unwrap_or_default(),
                r.get::<_, String>(3).unwrap_or_default(),
                r.get::<_, String>(4).unwrap_or_default(),
                r.get::<_, Option<Vec<u8>>>(5).ok().flatten(),
            ))
        }) {
            for (chunk_id, doc_id, title, source_name, text, emb_blob) in rows.flatten() {
                // A place or rule may only appear in the document title.
                let lex = lexical_score(query, &text) + 0.6 * lexical_score(query, &title);
                let vec_sim = emb_blob
                    .as_deref()
                    .map(decode_embedding)
                    .map(|v| cosine_similarity(&q_emb, &v))
                    .unwrap_or(0.0);
                // 混合打分：关键词/2-gram + 本地特征向量余弦相似度
                let score = lex + vec_sim * 0.65;
                if lex > 0.0 || vec_sim > 0.25 {
                    let file_name = if !title.trim().is_empty() {
                        title
                    } else {
                        source_name
                    };
                    hits.push((
                        score,
                        json!({
                            "id": chunk_id,
                            "documentId": doc_id,
                            "fileName": file_name,
                            "text": text,
                            "score": (score * 1000.0).round() / 1000.0,
                        }),
                    ));
                }
            }
        }
    }
    hits.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    hits.into_iter().take(top_k).map(|(_, v)| v).collect()
}

pub fn handle(state: &AppState, channel: &str, args: &[Value]) -> Result<Value, String> {
    let inner = state.inner.lock().map_err(|e| e.to_string())?;
    let (proj, args) = inner.project_request(args)?;
    let conn = &proj.db;

    match channel {
        "kb:list-documents" => {
            ensure_missing_chunks_indexed(conn);
            let mut stmt = conn
                .prepare(
                    "SELECT d.id, d.title, d.source_name, d.created_at,
                            COALESCE((SELECT COUNT(*) FROM knowledge_chunks c WHERE c.document_id = d.id), 1)
                     FROM knowledge_documents d
                     ORDER BY d.created_at DESC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| {
                    let id: String = r.get(0)?;
                    let title: String = r.get::<_, String>(1).unwrap_or_default();
                    let source_name: String = r.get::<_, String>(2).unwrap_or_default();
                    let created_at: String = r.get::<_, String>(3).unwrap_or_default();
                    let chunk_count: i64 = r.get::<_, i64>(4).unwrap_or(1).max(1);
                    Ok(json!({
                        "id": id,
                        "fileName": if !title.trim().is_empty() { title } else { source_name.clone() },
                        "importedAt": created_at,
                        "chunkCount": chunk_count,
                        "filePath": source_name,
                    }))
                })
                .map_err(|e| e.to_string())?;
            Ok(Value::Array(rows.flatten().collect()))
        }

        "kb:stats" => {
            ensure_missing_chunks_indexed(conn);
            let doc_count: i64 = conn
                .query_row("SELECT COUNT(*) FROM knowledge_documents", [], |r| r.get(0))
                .unwrap_or(0);
            let total_chunks: i64 = conn
                .query_row("SELECT COUNT(*) FROM knowledge_chunks", [], |r| r.get(0))
                .unwrap_or(0);
            Ok(json!({
                "documentCount": doc_count,
                "totalChunks": total_chunks,
                "vectorDimension": LOCAL_VECTOR_DIM,
            }))
        }

        "kb:get-vectorless-count" => {
            ensure_missing_chunks_indexed(conn);
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM knowledge_chunks WHERE embedding IS NULL OR embedding_dim != ?1",
                    [LOCAL_VECTOR_DIM as i64],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            Ok(json!({ "count": count }))
        }

        "kb:get-vector-rebuild-status" => {
            ensure_missing_chunks_indexed(conn);
            let total_chunks: i64 = conn
                .query_row("SELECT COUNT(*) FROM knowledge_chunks", [], |r| r.get(0))
                .unwrap_or(0);
            let vectorless: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM knowledge_chunks WHERE embedding IS NULL OR embedding_dim != ?1",
                    [LOCAL_VECTOR_DIM as i64],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            Ok(json!({
                "embeddingConfigured": true,
                "canRebuild": true,
                "totalChunks": total_chunks,
                "vectorlessCount": vectorless,
                "activeVectorDimension": LOCAL_VECTOR_DIM,
            }))
        }

        "kb:backfill-vectors" => {
            ensure_missing_chunks_indexed(conn);
            let mut targets: Vec<(String, String)> = Vec::new();
            if let Ok(mut stmt) = conn.prepare(
                "SELECT id, text FROM knowledge_chunks WHERE embedding IS NULL OR embedding_dim != ?1",
            ) {
                if let Ok(rows) = stmt.query_map([LOCAL_VECTOR_DIM as i64], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1).unwrap_or_default()))
                }) {
                    targets.extend(rows.flatten());
                }
            }
            let mut processed = 0usize;
            let mut failed = 0usize;
            for (cid, text) in targets {
                let blob = encode_embedding(&compute_local_embedding(&text));
                match conn.execute(
                    "UPDATE knowledge_chunks SET embedding = ?1, embedding_dim = ?2, updated_at = datetime('now') WHERE id = ?3",
                    params![blob, LOCAL_VECTOR_DIM as i64, cid],
                ) {
                    Ok(_) => processed += 1,
                    Err(_) => failed += 1,
                }
            }
            Ok(json!({ "success": failed == 0, "processed": processed, "failed": failed }))
        }

        "kb:import-document" => {
            let grant_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let Some(grant) = inner.grants.get(grant_id) else {
                return Ok(json!({ "success": false, "error": "GRANT_NOT_FOUND" }));
            };
            if grant.is_dir_grant() {
                return Ok(json!({ "success": false, "error": "GRANT_KIND_MISMATCH" }));
            }
            let path = &grant.path;
            let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
            if meta.file_type().is_symlink() || meta.len() > MAX_KB_FILE_BYTES {
                return Ok(json!({ "success": false, "error": "KB_FILE_REJECTED" }));
            }
            let content = extract_manuscript_text(path)?;
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("document.txt")
                .to_string();
            let (id, chunks) = insert_kb_doc(conn, &file_name, &file_name, "reference", &content)?;
            Ok(json!({
                "success": true,
                "documentId": id,
                "fileName": file_name,
                "chunkCount": chunks,
            }))
        }

        "kb:import-folder" => {
            let grant_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let Some(grant) = inner.grants.get(grant_id) else {
                return Ok(json!({ "success": false, "error": "GRANT_NOT_FOUND" }));
            };
            if !grant.is_dir_grant() {
                return Ok(json!({ "success": false, "error": "GRANT_KIND_MISMATCH" }));
            }
            let dir = &grant.path;
            let mut imported = 0usize;
            for entry in WalkDir::new(dir).max_depth(4).into_iter().flatten() {
                if entry.path_is_symlink() || !entry.file_type().is_file() || !is_supported_kb_file(entry.path()) {
                    continue;
                }
                if entry.metadata().is_ok_and(|m| m.len() > MAX_KB_FILE_BYTES) {
                    continue;
                }
                if let Ok(content) = extract_manuscript_text(entry.path()) {
                    let name = entry
                        .path()
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("doc.txt");
                    if insert_kb_doc(conn, name, name, "reference", &content).is_ok() {
                        imported += 1;
                    }
                }
            }
            Ok(json!({ "success": true, "importedCount": imported }))
        }

        "kb:import-text" | "kb:import-planning-text" | "kb:import-reference-text" => {
            let text = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let file_name = args
                .get(1)
                .and_then(|v| v.as_str())
                .unwrap_or("note.md");
            let category = if channel == "kb:import-planning-text" {
                "planning"
            } else {
                "reference"
            };
            let (id, chunks) = insert_kb_doc(conn, file_name, file_name, category, text)?;
            Ok(json!({
                "success": true,
                "documentId": id,
                "fileName": file_name,
                "chunkCount": chunks,
            }))
        }

        "kb:read-document-copy" => {
            let doc_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let row = conn
                .query_row(
                    "SELECT id, title, source_name, content, updated_at FROM knowledge_documents WHERE id = ?1",
                    [doc_id],
                    |r| {
                        Ok(json!({
                            "success": true,
                            "documentId": r.get::<_, String>(0)?,
                            "fileName": r.get::<_, String>(1).unwrap_or_default(),
                            "filePath": r.get::<_, String>(2).unwrap_or_default(),
                            "content": r.get::<_, String>(3).unwrap_or_default(),
                            "updatedAt": r.get::<_, String>(4).unwrap_or_default(),
                        }))
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;
            Ok(row.unwrap_or_else(|| json!({ "success": false, "error": "DOCUMENT_NOT_FOUND" })))
        }

        "kb:save-document-copy" => {
            let doc_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let content = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let char_count = content.chars().count() as i64;
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            let changed = tx
                .execute(
                    "UPDATE knowledge_documents SET content = ?1, char_count = ?2, updated_at = datetime('now') WHERE id = ?3",
                    params![content, char_count, doc_id],
                )
                .map_err(|e| e.to_string())?;
            if changed == 0 {
                return Ok(json!({ "success": false, "error": "DOCUMENT_NOT_FOUND" }));
            }
            let chunk_count = reindex_document_chunks(&tx, doc_id, content)?;
            tx.commit().map_err(|e| e.to_string())?;
            Ok(json!({ "success": true, "chunkCount": chunk_count }))
        }

        "kb:reindex-document-copy" => {
            let doc_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let content: Option<String> = conn
                .query_row(
                    "SELECT content FROM knowledge_documents WHERE id = ?1",
                    [doc_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let Some(body) = content else {
                return Ok(json!({ "success": false, "error": "DOCUMENT_NOT_FOUND" }));
            };
            let chunk_count = reindex_document_chunks(conn, doc_id, &body)?;
            Ok(json!({ "success": true, "chunkCount": chunk_count }))
        }

        "kb:remove-document" => {
            let doc_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            conn.execute("DELETE FROM knowledge_chunks WHERE document_id = ?1", [doc_id])
                .map_err(|e| e.to_string())?;
            conn.execute("DELETE FROM knowledge_documents WHERE id = ?1", [doc_id])
                .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }

        "kb:clear-all" => {
            conn.execute("DELETE FROM knowledge_chunks", [])
                .map_err(|e| e.to_string())?;
            conn.execute("DELETE FROM knowledge_documents", [])
                .map_err(|e| e.to_string())?;
            Ok(json!({ "success": true }))
        }

        "kb:search" | "kb:search-writing-context" => {
            let query = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let top_k = args
                .get(1)
                .and_then(|v| v.as_u64())
                .unwrap_or(6)
                .clamp(1, 50) as usize;
            Ok(Value::Array(search_kb_docs(conn, query, top_k)))
        }

        _ => Err(format!("UNHANDLED_KB_CHANNEL:{channel}")),
    }
}
