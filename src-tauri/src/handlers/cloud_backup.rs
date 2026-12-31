use std::io::Cursor;
use std::net::IpAddr;

use regex::Regex;
use reqwest::Method;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::handlers::archive::{restore_copy, Snapshot};
use crate::state::{
    constant_time_eq, delete_keychain_secret, is_safe_identifier, now_iso, save_keychain_secret,
    sha256_bytes, sha256_hex, AppState, CloudAccountRecord, CloudBindingRecord,
};

const REMOTE_ROOT: &str = "LeekWriterBackup";
const MAX_META_BYTES: usize = 256 * 1024;

async fn read_bounded_bytes(mut resp: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>, ()> {
    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|_| ())? {
        if bytes.len().saturating_add(chunk.len()) > max_bytes {
            return Err(());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(crate) fn parse_valid_generation_meta(bytes: &[u8]) -> Option<Value> {
    if bytes.len() > MAX_META_BYTES {
        return None;
    }
    let val = serde_json::from_slice::<Value>(bytes).ok()?;
    let obj = val.as_object()?;
    let gen_id = obj.get("generationId").and_then(Value::as_str)?;
    validate_generation_id(gen_id).ok()?;
    let sha = obj.get("archiveSha256").and_then(Value::as_str)?;
    if !is_valid_sha256_hex(sha) {
        return None;
    }
    Some(val)
}
pub fn validate_cloud_endpoint(endpoint: &str) -> Result<String, &'static str> {
    let normalized = normalize_endpoint(endpoint);
    let parsed = reqwest::Url::parse(&normalized).map_err(|_| "CLOUD_BACKUP_ENDPOINT_INVALID")?;
    if parsed.scheme() != "https" {
        return Err("CLOUD_BACKUP_ENDPOINT_HTTPS_REQUIRED");
    }
    let Some(host) = parsed.host_str() else {
        return Err("CLOUD_BACKUP_ENDPOINT_INVALID");
    };
    let host_lower = host.to_ascii_lowercase();
    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
    {
        return Err("CLOUD_BACKUP_ENDPOINT_PRIVATE_HOST_BLOCKED");
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        if is_private_or_loopback_ip(ip) {
            return Err("CLOUD_BACKUP_ENDPOINT_PRIVATE_HOST_BLOCKED");
        }
    }
    Ok(normalized)
}

fn is_private_or_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0b1100_0000) == 64)
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| is_private_or_loopback_ip(IpAddr::V4(v4)))
        }
    }
}

pub fn validate_generation_id(gen_id: &str) -> Result<&str, &'static str> {
    let trimmed = gen_id.trim();
    if is_safe_identifier(trimmed, 128) {
        Ok(trimmed)
    } else {
        Err("CLOUD_BACKUP_GENERATION_ID_INVALID")
    }
}

fn normalize_endpoint(endpoint: &str) -> String {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return "https://dav.jianguoyun.com/dav/".to_string();
    }
    if trimmed.ends_with('/') {
        trimmed.to_string()
    } else {
        format!("{trimmed}/")
    }
}

fn sanitize_book_id(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if cleaned.is_empty() {
        format!("book-{}", Uuid::new_v4().simple())
    } else {
        cleaned
    }
}

fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        // Prevent redirect-based HTTPS downgrade or SSRF forwarding Basic Auth credentials.
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(45))
        .build()
        .map_err(|e| e.to_string())
}

pub(crate) fn is_valid_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn is_safe_meta_filename(name: &str) -> bool {
    name.ends_with(".meta.json")
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.contains('\0')
        && !name.is_empty()
}

async fn ensure_remote_dir(
    client: &reqwest::Client,
    url: &str,
    user: &str,
    secret: &str,
) -> Result<(), String> {
    let mkcol = Method::from_bytes(b"MKCOL").map_err(|e| e.to_string())?;
    let resp = client
        .request(mkcol, url)
        .basic_auth(user, Some(secret))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    if matches!(status, 200 | 201 | 204 | 301 | 405) {
        Ok(())
    } else if status == 401 || status == 403 {
        Err("CLOUD_BACKUP_AUTH_FAILED".into())
    } else {
        Err(format!("MKCOL_{status}"))
    }
}

fn parse_dav_hrefs(xml: &str) -> Vec<String> {
    let Ok(re) = Regex::new(r"(?i)<(?:[a-z0-9_-]+:)?href>([^<]+)</(?:[a-z0-9_-]+:)?href>") else {
        return Vec::new();
    };
    re.captures_iter(xml)
        .filter_map(|c| c.get(1).map(|m| m.as_str().trim().to_string()))
        .collect()
}

fn account_to_view(acc: &CloudAccountRecord) -> Value {
    json!({
        "accountId": acc.account_id,
        "endpoint": acc.endpoint,
        "username": acc.username,
        "persistence": acc.persistence,
    })
}

fn binding_to_view(b: &CloudBindingRecord) -> Value {
    json!({
        "localProjectId": b.local_project_id,
        "cloudBookId": b.cloud_book_id,
        "localEndpointAccountId": b.local_endpoint_account_id,
        "lastSelectedParentGenerationIds": b.last_selected_parent_generation_ids,
        "mode": b.mode,
        "revision": b.revision,
    })
}

// Compare again after uploads so a late response cannot undo a newer binding.
fn store_binding(inner: &mut crate::state::AppInner, binding: CloudBindingRecord) -> bool {
    let id = binding.local_project_id.clone();
    if inner.cloud_bindings.get(&id).map_or(0, |old| old.revision) != binding.revision - 1 {
        return false;
    }
    let previous = inner.cloud_bindings.insert(id.clone(), binding);
    if AppState::persist_cloud_bindings(inner).is_ok() {
        return true;
    }
    if let Some(previous) = previous {
        inner.cloud_bindings.insert(id, previous);
    } else {
        inner.cloud_bindings.remove(&id);
    }
    false
}

pub async fn handle(state: &AppState, channel: &str, args: &[Value]) -> Result<Value, String> {
    match channel {
        "cloud-backup:nutstore-accounts" => {
            let inner = state.inner.lock().map_err(|e| e.to_string())?;
            let accounts: Vec<Value> = inner.cloud_accounts.values().map(account_to_view).collect();
            Ok(json!({ "success": true, "accounts": accounts }))
        }

        "cloud-backup:view" => {
            let session = args.first().cloned().unwrap_or_else(|| json!({}));
            let proj_id = session
                .get("projectId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let inner = state.inner.lock().map_err(|e| e.to_string())?;
            inner.verified_project(&session)?;
            if let Some(binding) = inner.cloud_bindings.get(&proj_id) {
                let acc = inner
                    .cloud_accounts
                    .get(&binding.local_endpoint_account_id)
                    .map(account_to_view);
                Ok(json!({
                    "success": true,
                    "state": "configured",
                    "binding": binding_to_view(binding),
                    "account": acc,
                }))
            } else {
                Ok(json!({
                    "success": true,
                    "state": "unconfigured",
                    "binding": null,
                    "account": null,
                }))
            }
        }

        "cloud-backup:connect" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let endpoint = match validate_cloud_endpoint(
                req.get("endpoint").and_then(|v| v.as_str()).unwrap_or(""),
            ) {
                Ok(url) => url,
                Err(code) => {
                    return Ok(json!({
                        "success": false,
                        "state": "failed",
                        "errorCode": code
                    }));
                }
            };
            let username = req
                .get("username")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let secret = req
                .get("secret")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if username.is_empty() || secret.is_empty() {
                return Ok(json!({
                    "success": false,
                    "state": "failed",
                    "errorCode": "CLOUD_BACKUP_CREDENTIAL_INVALID"
                }));
            }

            let client = build_client()?;
            let propfind = Method::from_bytes(b"PROPFIND").map_err(|e| e.to_string())?;
            let resp = client
                .request(propfind, &endpoint)
                .header("Depth", "0")
                .basic_auth(&username, Some(&secret))
                .send()
                .await;

            match resp {
                Ok(r) if r.status().is_success() || r.status().as_u16() == 207 => {}
                Ok(r) if r.status().as_u16() == 401 || r.status().as_u16() == 403 => {
                    return Ok(json!({
                        "success": false,
                        "state": "failed",
                        "errorCode": "CLOUD_BACKUP_AUTH_FAILED"
                    }));
                }
                Ok(_) => {
                    return Ok(json!({
                        "success": false,
                        "state": "failed",
                        "errorCode": "CLOUD_BACKUP_ENDPOINT_INVALID"
                    }));
                }
                Err(_) => {
                    return Ok(json!({
                        "success": false,
                        "state": "failed",
                        "errorCode": "CLOUD_BACKUP_NETWORK_FAILED"
                    }));
                }
            }

            let account_id = req
                .get("accountId")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| is_safe_identifier(s, 64))
                .map(String::from)
                .unwrap_or_else(|| sha256_hex(&format!("{endpoint}|{username}"))[..16].to_string());
            let stored_in_keychain = save_keychain_secret(&account_id, &secret);
            let persistence = if stored_in_keychain {
                "os-backed".to_string()
            } else {
                "session-only".to_string()
            };
            let record = CloudAccountRecord {
                account_id: account_id.clone(),
                endpoint,
                username,
                secret,
                persistence,
            };
            let view = account_to_view(&record);
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            let previous = inner.cloud_accounts.insert(account_id.clone(), record);
            if AppState::persist_cloud_accounts(&inner).is_err() {
                if let Some(prev) = previous {
                    inner.cloud_accounts.insert(account_id, prev);
                } else {
                    inner.cloud_accounts.remove(&account_id);
                    if stored_in_keychain {
                        delete_keychain_secret(&account_id);
                    }
                }
                return Ok(json!({
                    "success": false,
                    "state": "failed",
                    "errorCode": "CLOUD_BACKUP_LOCAL_STATE_NOT_SAVED",
                }));
            }
            let mut resp_json = json!({
                "success": true,
                "state": "connected",
                "account": view,
            });
            if !stored_in_keychain {
                resp_json["warning"] = json!("CLOUD_CREDENTIAL_SESSION_ONLY");
            }
            Ok(resp_json)
        }

        "cloud-backup:confirm-binding" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let proj_id = req
                .get("projectSession")
                .and_then(|s| s.get("projectId"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let account_id = req
                .get("localEndpointAccountId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let cloud_book_id = sanitize_book_id(
                req.get("cloudBookId")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(&proj_id),
            );
            let parents: Vec<String> = req
                .get("lastSelectedParentGenerationIds")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();

            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            if inner.verified_project(&req["projectSession"]).is_err() {
                return Ok(
                    json!({ "success": false, "state": "failed", "errorCode": "CLOUD_BACKUP_SOURCE_CHANGED" }),
                );
            }
            if account_id.is_empty() || !inner.cloud_accounts.contains_key(&account_id) {
                return Ok(
                    json!({ "success": false, "state": "failed", "errorCode": "CLOUD_BACKUP_CREDENTIAL_UNAVAILABLE" }),
                );
            }
            if inner.cloud_bindings.get(&proj_id).map(|b| b.revision)
                != req["expectedRevision"].as_i64()
            {
                return Ok(
                    json!({ "success": false, "state": "failed", "errorCode": "CLOUD_BACKUP_BINDING_CONFLICT" }),
                );
            }
            let next_rev = inner
                .cloud_bindings
                .get(&proj_id)
                .map(|b| b.revision + 1)
                .unwrap_or(1);
            let binding = CloudBindingRecord {
                local_project_id: proj_id.clone(),
                cloud_book_id,
                local_endpoint_account_id: account_id,
                last_selected_parent_generation_ids: parents,
                mode: "writable".into(),
                revision: next_rev,
            };
            let view = binding_to_view(&binding);
            if !store_binding(&mut inner, binding) {
                return Ok(
                    json!({ "success": false, "state": "failed", "errorCode": "CLOUD_BACKUP_LOCAL_STATE_NOT_SAVED" }),
                );
            }
            Ok(json!({
                "success": true,
                "state": "configured",
                "binding": view,
            }))
        }

        "cloud-backup:list-books" => {
            let account_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let acc = {
                let inner = state.inner.lock().map_err(|e| e.to_string())?;
                inner.cloud_accounts.get(account_id).cloned()
            };
            let Some(acc) = acc else {
                return Ok(json!({
                    "success": false,
                    "state": "failed",
                    "errorCode": "CLOUD_BACKUP_CREDENTIAL_UNAVAILABLE"
                }));
            };
            let endpoint = match validate_cloud_endpoint(&acc.endpoint) {
                Ok(url) => url,
                Err(code) => {
                    return Ok(json!({
                        "success": false,
                        "state": "failed",
                        "errorCode": code
                    }));
                }
            };
            let client = build_client()?;
            let root_url = format!("{endpoint}{REMOTE_ROOT}/");
            let propfind = Method::from_bytes(b"PROPFIND").map_err(|e| e.to_string())?;
            let resp = client
                .request(propfind, &root_url)
                .header("Depth", "1")
                .basic_auth(&acc.username, Some(&acc.secret))
                .send()
                .await;
            let mut books = Vec::new();
            if let Ok(r) = resp {
                if r.status().is_success() || r.status().as_u16() == 207 {
                    let xml = r.text().await.unwrap_or_default();
                    for href in parse_dav_hrefs(&xml) {
                        let trimmed = href.trim_end_matches('/');
                        if let Some(seg) = trimmed.rsplit('/').next() {
                            if !seg.is_empty()
                                && seg != REMOTE_ROOT
                                && !seg.ends_with(".zip")
                                && !seg.ends_with(".json")
                            {
                                books.push(seg.to_string());
                            }
                        }
                    }
                }
            }
            books.sort();
            books.dedup();
            Ok(json!({ "success": true, "books": books }))
        }

        "cloud-backup:list" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let account_id = req
                .get("localEndpointAccountId")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let book_id = sanitize_book_id(
                req.get("cloudBookId")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
            );
            let acc = {
                let inner = state.inner.lock().map_err(|e| e.to_string())?;
                inner.cloud_accounts.get(account_id).cloned()
            };
            let Some(acc) = acc else {
                return Ok(json!({
                    "success": false,
                    "state": "failed",
                    "errorCode": "CLOUD_BACKUP_CREDENTIAL_UNAVAILABLE"
                }));
            };
            let endpoint = match validate_cloud_endpoint(&acc.endpoint) {
                Ok(url) => url,
                Err(code) => {
                    return Ok(json!({
                        "success": false,
                        "state": "failed",
                        "errorCode": code
                    }));
                }
            };
            let client = build_client()?;
            let book_url = format!("{endpoint}{REMOTE_ROOT}/{book_id}/");
            let propfind = Method::from_bytes(b"PROPFIND").map_err(|e| e.to_string())?;
            let mut generations = Vec::new();
            if let Ok(r) = client
                .request(propfind, &book_url)
                .header("Depth", "1")
                .basic_auth(&acc.username, Some(&acc.secret))
                .send()
                .await
            {
                if r.status().is_success() || r.status().as_u16() == 207 {
                    let xml = r.text().await.unwrap_or_default();
                    for href in parse_dav_hrefs(&xml) {
                        if let Some(name) = href.rsplit('/').next() {
                            if is_safe_meta_filename(name) {
                                let meta_url = format!("{book_url}{name}");
                                if let Ok(mr) = client
                                    .get(&meta_url)
                                    .basic_auth(&acc.username, Some(&acc.secret))
                                    .send()
                                    .await
                                {
                                    if mr.status().is_success() {
                                        if let Ok(bytes) = read_bounded_bytes(mr, MAX_META_BYTES).await {
                                            if let Some(val) = parse_valid_generation_meta(&bytes) {
                                                generations.push(val);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            generations.sort_by(|a, b| {
                let ta = a.get("createdAt").and_then(|v| v.as_str()).unwrap_or("");
                let tb = b.get("createdAt").and_then(|v| v.as_str()).unwrap_or("");
                tb.cmp(ta)
            });
            Ok(json!({
                "success": true,
                "state": "listed",
                "generations": generations,
            }))
        }

        "cloud-backup:backup" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let op_id = req
                .get("operationId")
                .and_then(|v| v.as_str())
                .map(String::from)
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            let proj_id = req
                .get("projectSession")
                .and_then(|s| s.get("projectId"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            let failure = |code: &str| {
                json!({
                    "success": false, "state": "failed", "errorCode": code, "operationId": op_id
                })
            };
            if req["disclosureConfirmed"] != true {
                return Ok(failure("CLOUD_BACKUP_DISCLOSURE_CONFIRMATION_REQUIRED"));
            }
            let (snapshot, mut binding, acc) = {
                let inner = state.inner.lock().map_err(|e| e.to_string())?;
                let Ok(open) = inner.verified_project(&req["projectSession"]) else {
                    return Ok(failure("CLOUD_BACKUP_SOURCE_CHANGED"));
                };
                let Some(binding) = inner.cloud_bindings.get(&proj_id) else {
                    return Ok(failure("CLOUD_BACKUP_NOT_CONFIGURED"));
                };
                if binding.mode != "writable" {
                    return Ok(failure("CLOUD_BACKUP_BINDING_READ_ONLY"));
                }
                let Some(acc) = inner.cloud_accounts.get(&binding.local_endpoint_account_id) else {
                    return Ok(failure("CLOUD_BACKUP_CREDENTIAL_UNAVAILABLE"));
                };
                (Snapshot::capture(open)?, binding.clone(), acc.clone())
            };
            let archive_bytes = match snapshot.bytes() {
                Ok(b) => b,
                Err(_) => return Ok(failure("CLOUD_BACKUP_ARCHIVE_FAILED")),
            };
            drop(snapshot);
            let archive_sha = sha256_bytes(&archive_bytes);
            let gen_id = format!("gen-{}", Uuid::new_v4().simple());
            let created_at = now_iso();
            let gen_view = json!({
                "cloudBookId": binding.cloud_book_id,
                "generationId": gen_id,
                "parentGenerationIds": binding.last_selected_parent_generation_ids,
                "createdAt": created_at,
                "originProjectId": proj_id,
                "portableSnapshotGeneration": gen_id,
                "archiveSha256": archive_sha,
                "archiveByteSize": archive_bytes.len(),
                "hasSibling": false,
                "siblingGenerationIds": [],
            });

            let endpoint = match validate_cloud_endpoint(&acc.endpoint) {
                Ok(url) => url,
                Err(code) => {
                    return Ok(json!({
                        "success": false,
                        "state": "failed",
                        "errorCode": code,
                        "operationId": op_id,
                    }));
                }
            };
            let client = build_client()?;
            let root_url = format!("{endpoint}{REMOTE_ROOT}/");
            let book_url = format!("{root_url}{}/", binding.cloud_book_id);
            if ensure_remote_dir(&client, &root_url, &acc.username, &acc.secret)
                .await
                .is_err()
                || ensure_remote_dir(&client, &book_url, &acc.username, &acc.secret)
                    .await
                    .is_err()
            {
                return Ok(json!({
                    "success": false,
                    "state": "failed",
                    "errorCode": "CLOUD_BACKUP_NETWORK_FAILED",
                    "operationId": op_id,
                }));
            }

            let zip_url = format!("{book_url}{gen_id}.zip");
            let put_zip = client
                .put(&zip_url)
                .basic_auth(&acc.username, Some(&acc.secret))
                .body(archive_bytes)
                .send()
                .await;
            if !matches!(put_zip, Ok(ref r) if r.status().is_success()) {
                return Ok(json!({
                    "success": false,
                    "state": "failed",
                    "errorCode": "CLOUD_BACKUP_NETWORK_FAILED",
                    "operationId": op_id,
                }));
            }

            let meta_url = format!("{book_url}{gen_id}.meta.json");
            let meta_bytes = serde_json::to_vec_pretty(&gen_view).unwrap_or_default();
            let put_meta = client
                .put(&meta_url)
                .basic_auth(&acc.username, Some(&acc.secret))
                .body(meta_bytes)
                .send()
                .await;
            if !matches!(put_meta, Ok(ref r) if r.status().is_success()) {
                return Ok(json!({
                    "success": false,
                    "state": "failed",
                    "errorCode": "CLOUD_BACKUP_NETWORK_FAILED",
                    "operationId": op_id,
                }));
            }

            binding.last_selected_parent_generation_ids = vec![gen_id.clone()];
            binding.revision += 1;
            let binding_view = binding_to_view(&binding);
            let saved = {
                let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
                store_binding(&mut inner, binding)
            };

            Ok(json!({
                "success": true,
                "state": if saved { "backup-complete" } else { "binding-not-saved" },
                "operationId": op_id,
                "generation": gen_view,
                "backupPoint": created_at,
                "bindingSaved": saved,
                "binding": saved.then_some(binding_view),
            }))
        }

        "cloud-backup:restore-copy" => {
            let req = args.first().cloned().unwrap_or_else(|| json!({}));
            let op_id = req
                .get("operationId")
                .and_then(|v| v.as_str())
                .map(String::from)
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            let account_id = req
                .get("localEndpointAccountId")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let book_id = sanitize_book_id(
                req.get("cloudBookId")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
            );
            let raw_gen_id = req
                .get("generationId")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let gen_id = match validate_generation_id(raw_gen_id) {
                Ok(id) => id,
                Err(code) => {
                    return Ok(json!({
                        "success": false,
                        "state": "failed",
                        "errorCode": code,
                        "operationId": op_id,
                    }));
                }
            };
            let grant_id = req
                .get("targetGrantId")
                .and_then(|v| v.as_str())
                .unwrap_or("");

            let (acc, target_dir) = {
                let inner = state.inner.lock().map_err(|e| e.to_string())?;
                let target = inner
                    .grants
                    .get(grant_id)
                    .filter(|g| g.allows_write() && g.is_dir_grant())
                    .map(|g| g.path.clone());
                (inner.cloud_accounts.get(account_id).cloned(), target)
            };
            let (Some(acc), Some(target_dir)) = (acc, target_dir) else {
                return Ok(json!({
                    "success": false,
                    "state": "failed",
                    "errorCode": "CLOUD_BACKUP_RESTORE_FAILED",
                    "operationId": op_id,
                }));
            };

            let endpoint = match validate_cloud_endpoint(&acc.endpoint) {
                Ok(url) => url,
                Err(code) => {
                    return Ok(json!({
                        "success": false,
                        "state": "failed",
                        "errorCode": code,
                        "operationId": op_id,
                    }));
                }
            };
            let client = build_client()?;
            let meta_url = format!("{endpoint}{REMOTE_ROOT}/{book_id}/{gen_id}.meta.json");
            let expected_sha = match client
                .get(&meta_url)
                .basic_auth(&acc.username, Some(&acc.secret))
                .send()
                .await
            {
                Ok(r) if r.status().is_success() => {
                    let meta_bytes = match read_bounded_bytes(r, MAX_META_BYTES).await {
                        Ok(b) => b,
                        Err(_) => {
                            return Ok(json!({
                                "success": false,
                                "state": "failed",
                                "errorCode": "CLOUD_BACKUP_ARCHIVE_INTEGRITY_MISMATCH",
                                "operationId": op_id,
                            }));
                        }
                    };
                    let meta_json = match serde_json::from_slice::<Value>(&meta_bytes) {
                        Ok(v) => v,
                        Err(_) => {
                            return Ok(json!({
                                "success": false,
                                "state": "failed",
                                "errorCode": "CLOUD_BACKUP_ARCHIVE_INTEGRITY_MISMATCH",
                                "operationId": op_id,
                            }));
                        }
                    };
                    match meta_json.get("archiveSha256").and_then(|s| s.as_str()) {
                        Some(sha) if is_valid_sha256_hex(sha) => sha.to_string(),
                        _ => {
                            return Ok(json!({
                                "success": false,
                                "state": "failed",
                                "errorCode": "CLOUD_BACKUP_ARCHIVE_INTEGRITY_MISMATCH",
                                "operationId": op_id,
                            }));
                        }
                    }
                }
                _ => {
                    return Ok(json!({
                        "success": false,
                        "state": "failed",
                        "errorCode": "CLOUD_BACKUP_ARCHIVE_INTEGRITY_MISMATCH",
                        "operationId": op_id,
                    }));
                }
            };

            let zip_url = format!("{endpoint}{REMOTE_ROOT}/{book_id}/{gen_id}.zip");
            let resp = client
                .get(&zip_url)
                .basic_auth(&acc.username, Some(&acc.secret))
                .send()
                .await;
            let bytes = match resp {
                Ok(mut r) if r.status().is_success() => {
                    let mut bytes = Vec::new();
                    while let Some(chunk) = r.chunk().await.map_err(|e| e.to_string())? {
                        if bytes.len().saturating_add(chunk.len())
                            > super::archive::MAX_DOWNLOAD_BYTES
                        {
                            return Ok(json!({
                                "success": false, "state": "failed", "operationId": op_id,
                                "errorCode": "CLOUD_BACKUP_RESTORE_FAILED",
                            }));
                        }
                        bytes.extend_from_slice(&chunk);
                    }
                    bytes
                }
                _ => {
                    return Ok(json!({
                        "success": false,
                        "state": "failed",
                        "errorCode": "CLOUD_BACKUP_RESTORE_FAILED",
                        "operationId": op_id,
                    }))
                }
            };
            let actual = sha256_bytes(&bytes);
            if !constant_time_eq(actual.as_bytes(), expected_sha.as_bytes()) {
                return Ok(json!({
                    "success": false,
                    "state": "failed",
                    "errorCode": "CLOUD_BACKUP_ARCHIVE_INTEGRITY_MISMATCH",
                    "operationId": op_id,
                }));
            }
            let name = format!("LeekWriter-restored-{}", Uuid::new_v4().simple());
            let dest = target_dir.join(&name);
            let mut receipt = match restore_copy(Cursor::new(bytes), &dest) {
                Ok(receipt) => receipt,
                Err(error) => {
                    return Ok(json!({
                        "success": false, "state": "failed", "operationId": op_id,
                        "errorCode": match error.as_str() {
                            "NEWER_SCHEMA_READ_ONLY" => "CLOUD_BACKUP_RESTORE_ARCHIVE_NEWER",
                            "PORTABLE_ARCHIVE_TARGET_UNWRITABLE" => "CLOUD_BACKUP_RESTORE_TARGET_UNWRITABLE",
                            _ => "CLOUD_BACKUP_RESTORE_FAILED",
                        },
                    }))
                }
            };
            receipt["snapshotGeneration"] = json!(gen_id);
            let project_id = receipt["targetProjectId"]
                .as_str()
                .ok_or("PORTABLE_ARCHIVE_INVALID")?
                .to_string();
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            let updated =
                super::project::upsert_recent(&mut inner, name, std::path::Path::new(receipt["targetProjectRoot"].as_str().ok_or("PORTABLE_ARCHIVE_INVALID")?), project_id.clone());
            let binding = CloudBindingRecord {
                local_project_id: project_id,
                cloud_book_id: book_id,
                local_endpoint_account_id: account_id.to_string(),
                last_selected_parent_generation_ids: vec![gen_id.to_string()],
                mode: "origin-readonly".into(),
                revision: 1,
            };
            let view = binding_to_view(&binding);
            let saved = store_binding(&mut inner, binding);
            Ok(json!({
                "success": true, "operationId": op_id,
                "state": if saved { "restore-complete" } else { "binding-not-saved" },
                "receipt": receipt, "bindingSaved": saved, "binding": saved.then_some(view),
                "recentProjectUpdated": updated
            }))
        }

        "cloud-backup:cancel" => Ok(json!({ "success": true, "cancelled": true })),

        "cloud-backup:clear-credential" => {
            let account_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let mut inner = state.inner.lock().map_err(|e| e.to_string())?;
            let affected_bindings = inner
                .cloud_bindings
                .values()
                .filter(|b| b.local_endpoint_account_id == account_id)
                .count();
            let previous = inner.cloud_accounts.remove(account_id);
            if AppState::persist_cloud_accounts(&inner).is_err() {
                if let Some(prev) = previous {
                    inner.cloud_accounts.insert(account_id.to_string(), prev);
                }
                return Ok(json!({
                    "success": false,
                    "state": "failed",
                    "errorCode": "CLOUD_BACKUP_LOCAL_STATE_NOT_SAVED",
                }));
            }
            delete_keychain_secret(account_id);
            Ok(json!({
                "success": true,
                "state": "unconfigured",
                "affectedBindings": affected_bindings,
            }))
        }

        _ => Err(format!("UNHANDLED_CLOUD_BACKUP_CHANNEL:{channel}")),
    }
}
