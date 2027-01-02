use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use directories::{BaseDirs, ProjectDirs};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;
use uuid::Uuid;

pub const DEFAULT_MCP_PORT: u16 = 43129;
const MAX_ACTIVE_GRANTS: usize = 512;
const MAX_PREVIEW_CAPS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantKind {
    ReadFile,
    BookFile,
    WriteFile,
    ReadDir,
    ReadWriteDir,
}

#[derive(Debug, Clone)]
pub struct GrantEntry {
    pub path: PathBuf,
    pub kind: GrantKind,
}

impl GrantEntry {
    pub fn allows_read(&self) -> bool {
        true
    }

    pub fn allows_write(&self) -> bool {
        matches!(self.kind, GrantKind::WriteFile | GrantKind::ReadWriteDir)
    }

    pub fn is_dir_grant(&self) -> bool {
        matches!(self.kind, GrantKind::ReadDir | GrantKind::ReadWriteDir)
    }
}

pub fn is_safe_identifier(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentProject {
    pub name: String,
    pub path: String,
    pub updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_capability_id: Option<String>,
    #[serde(default)]
    pub author_stopped: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FinalizationAccess {
    #[default]
    None,
    DraftsOnly,
    New,
    Replace,
}

pub struct WritingLockState {
    // A per-handoff capability. Never expose it to the shelf, lists or activity log.
    pub session_key: String,
    pub metadata_revision: u64,
    pub idle_minutes: i64,
    pub finalization_access: FinalizationAccess,
    pub id: String,
    pub writer: String,
    pub project_id: String,
    pub lease_id: String,
    pub root_path: PathBuf,
    pub path: String,
    pub book: String,
    pub started_at: String,
    pub last_activity_at: String,
    pub acknowledged: bool,
    pub ack_tx: Option<oneshot::Sender<bool>>,
    pub db: Connection,
}

impl WritingLockState {
    pub fn to_view_json(&self) -> Value {
        json!({
            "id": self.id,
            "path": self.path,
            "name": self.book,
            "preparing": !self.acknowledged,
            "finalizationAccess": self.finalization_access,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WritingActivity {
    pub at: i64,
    pub book: String,
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chapter: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delta: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudAccountRecord {
    pub account_id: String,
    pub endpoint: String,
    pub username: String,
    pub secret: String,
    pub persistence: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudBindingRecord {
    pub local_project_id: String,
    pub cloud_book_id: String,
    pub local_endpoint_account_id: String,
    pub last_selected_parent_generation_ids: Vec<String>,
    pub mode: String,
    pub revision: i64,
}

pub struct OpenProject {
    pub project_id: String,
    pub lease_id: String,
    pub root_path: PathBuf,
    pub name: String,
    pub db: Connection,
}

pub struct McpServerHandle {
    pub shutdown_tx: oneshot::Sender<()>,
    pub port: u16,
    pub token: String,
}

pub struct AppInner {
    pub app_data_dir: PathBuf,
    pub global_generation: String,
    pub appearance_revision_floor: i64,
    pub config: Value,
    pub recent_projects: Vec<RecentProject>,
    pub open_project: Option<OpenProject>,
    pub grants: HashMap<String, GrantEntry>,
    pub grant_order: VecDeque<String>,
    pub preview_caps: HashMap<String, PathBuf>,
    pub preview_cap_order: VecDeque<String>,
    pub mcp_enabled: bool,
    pub mcp_starting: bool,
    pub mcp_error: Option<String>,
    pub mcp_server: Option<McpServerHandle>,
    pub writing_locks: Vec<WritingLockState>,
    pub stopped_books: std::collections::HashSet<String>,
    pub writing_activity: VecDeque<WritingActivity>,
    pub cloud_accounts: HashMap<String, CloudAccountRecord>,
    pub cloud_bindings: HashMap<String, CloudBindingRecord>,
    pub pending_close_request_id: Option<String>,
    pub close_attempt_count: u8,
    pub allow_window_close: bool,
}

impl AppInner {
    pub fn insert_grant(&mut self, grant_id: String, path: PathBuf, kind: GrantKind) {
        self.grants.insert(grant_id.clone(), GrantEntry { path, kind });
        self.grant_order.push_back(grant_id);
        while self.grant_order.len() > MAX_ACTIVE_GRANTS {
            if let Some(old_id) = self.grant_order.pop_front() {
                self.grants.remove(&old_id);
            }
        }
    }

    pub fn insert_preview_cap(&mut self, cap_id: String, path: PathBuf) {
        self.preview_caps.insert(cap_id.clone(), path);
        self.preview_cap_order.push_back(cap_id);
        while self.preview_cap_order.len() > MAX_PREVIEW_CAPS.max(self.recent_projects.len()) {
            if let Some(old_id) = self.preview_cap_order.pop_front() {
                self.preview_caps.remove(&old_id);
            }
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub inner: Arc<Mutex<AppInner>>,
}

impl AppState {
    pub fn initialize() -> Self {
        let app_data_dir = resolve_app_data_dir();
        let _ = fs::create_dir_all(&app_data_dir);
        migrate_legacy_electron_app_data(&app_data_dir);

        Self::initialize_in(app_data_dir)
    }

    pub(crate) fn initialize_in(app_data_dir: PathBuf) -> Self {
        let config_path = app_data_dir.join("config.json");
        let config = read_json_or(&config_path, default_global_config());

        let recent_path = app_data_dir.join("recent-projects.json");
        let recent_projects: Vec<RecentProject> = read_json_or(&recent_path, json!([]))
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| serde_json::from_value::<RecentProject>(v.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();

        let stopped_books = recent_projects.iter()
            .filter(|r| r.author_stopped)
            .filter_map(|r| r.project_id.clone())
            .collect();

        let cloud_accounts_path = app_data_dir.join("cloud-accounts.json");
        let mut cloud_accounts: HashMap<String, CloudAccountRecord> =
            serde_json::from_value(read_json_or(&cloud_accounts_path, json!({})))
                .unwrap_or_default();
        // Hydrate secrets from OS Keychain (and only strip legacy plaintext from disk once safely stored in Keychain).
        let mut migrated_any_secret = false;
        let mut retained_plaintext = false;
        for acc in cloud_accounts.values_mut() {
            if !acc.secret.is_empty() {
                if save_keychain_secret(&acc.account_id, &acc.secret) {
                    acc.persistence = "os-backed".into();
                    migrated_any_secret = true;
                } else {
                    retained_plaintext = true;
                }
            } else if let Some(secret) = load_keychain_secret(&acc.account_id) {
                acc.secret = secret;
                acc.persistence = "os-backed".into();
            }
        }
        if migrated_any_secret && !retained_plaintext {
            let sanitized = sanitize_cloud_accounts_for_disk(&cloud_accounts);
            let _ = write_private_json(&cloud_accounts_path, &sanitized);
        }

        let cloud_bindings_path = app_data_dir.join("cloud-bindings.json");
        let cloud_bindings: HashMap<String, CloudBindingRecord> =
            serde_json::from_value(read_json_or(&cloud_bindings_path, json!({})))
                .unwrap_or_default();

        let mcp_enabled = config
            .get("leekwriterMcpEnabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        Self {
            inner: Arc::new(Mutex::new(AppInner {
                app_data_dir,
                global_generation: Uuid::new_v4().to_string(),
                appearance_revision_floor: 0,
                config,
                recent_projects,
                open_project: None,
                grants: HashMap::new(),
                grant_order: VecDeque::new(),
                preview_caps: HashMap::new(),
                preview_cap_order: VecDeque::new(),
                mcp_enabled,
                mcp_starting: false,
                mcp_error: None,
                mcp_server: None,
                writing_locks: Vec::new(),
                stopped_books,
                writing_activity: VecDeque::with_capacity(64),
                cloud_accounts,
                cloud_bindings,
                pending_close_request_id: None,
                close_attempt_count: 0,
                allow_window_close: false,
            })),
        }
    }

    pub fn persist_config(inner: &AppInner) -> Result<(), String> {
        write_json(&inner.app_data_dir.join("config.json"), &inner.config)
    }

    pub fn persist_recent(inner: &AppInner) -> Result<(), String> {
        let value = serde_json::to_value(&inner.recent_projects).map_err(|e| e.to_string())?;
        write_json(&inner.app_data_dir.join("recent-projects.json"), &value)
    }

    pub fn persist_cloud_accounts(inner: &AppInner) -> Result<(), String> {
        let value = sanitize_cloud_accounts_for_disk(&inner.cloud_accounts);
        write_private_json(&inner.app_data_dir.join("cloud-accounts.json"), &value)
    }

    pub fn persist_cloud_bindings(inner: &AppInner) -> Result<(), String> {
        let value = serde_json::to_value(&inner.cloud_bindings).map_err(|e| e.to_string())?;
        write_json(&inner.app_data_dir.join("cloud-bindings.json"), &value)
    }

    pub fn record_activity(inner: &mut AppInner, entry: WritingActivity) {
        inner.writing_activity.push_front(entry);
        while inner.writing_activity.len() > 50 {
            inner.writing_activity.pop_back();
        }
    }
}

pub fn default_global_config() -> Value {
    json!({
        "theme": "light",
        "locale": "zh-CN",
        "defaultModelId": null,
        "defaultEmbeddingModelId": null,
        "defaultRerankModelId": null,
        "autoOpenNextChapterAfterFinalize": false,
        "backgroundStageNotifications": true,
        "leekwriterMcpEnabled": false,
        "editorFontSize": 18,
        "editorFontFamily": "serif",
        "autoSaveInterval": 30000
    })
}

pub fn resolve_app_data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("LEEKWRITER_APP_DATA_HOME") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    if let Some(proj) = ProjectDirs::from("com", "leekwriter", "LeekWriter") {
        return proj.data_dir().to_path_buf();
    }
    std::env::temp_dir().join("LeekWriter")
}

/// 首次从 Electron 版迁移到 Tauri 时，
/// 以只读方式把基础配置文件复制到 Tauri 数据目录，避免老用户升级后书房与配置归零。
pub fn migrate_legacy_electron_app_data(target_dir: &Path) {
    if std::env::var("LEEKWRITER_APP_DATA_HOME")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
    {
        return;
    }
    if target_dir.join("config.json").exists() || target_dir.join("recent-projects.json").exists() {
        return;
    }
    let Some(base_dirs) = BaseDirs::new() else {
        return;
    };
    let app_data_root = base_dirs.data_dir();
    // Read-only import paths. Released Electron builds used the old directory names.
    let candidates = [
        app_data_root.join("leekwriter-data"),
        app_data_root.join("leekwriter"),
        app_data_root.join("yauwriter-data"),
        app_data_root.join("yauwriter"),
    ];
    for legacy_dir in candidates {
        if !legacy_dir.is_dir() || legacy_dir == target_dir {
            continue;
        }
        let has_legacy_state = legacy_dir.join("config.json").is_file()
            || legacy_dir.join("recent-projects.json").is_file();
        if !has_legacy_state {
            continue;
        }
        copy_legacy_app_data_files(&legacy_dir, target_dir);
        break;
    }
}

pub fn copy_legacy_app_data_files(legacy_dir: &Path, target_dir: &Path) {
    let _ = fs::create_dir_all(target_dir);
    for file_name in [
        "config.json",
        "recent-projects.json",
        "prompts.json",
        "cloud-accounts.json",
        "cloud-bindings.json",
    ] {
        let src = legacy_dir.join(file_name);
        let dst = target_dir.join(file_name);
        if src.is_file() && !dst.exists() {
            if fs::copy(&src, &dst).is_ok() && file_name == "cloud-accounts.json" {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o600));
                }
            }
        }
    }
}

pub fn read_json_or(path: &Path, fallback: Value) -> Value {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(fallback)
}

fn write_json_internal(path: &Path, value: &Value, private: bool) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("data.json");
    let tmp_path = path.with_file_name(format!(".{file_name}.tmp-{}", Uuid::new_v4()));
    let write_res = (|| -> Result<(), String> {
        fs::write(&tmp_path, text).map_err(|e| e.to_string())?;
        if private {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))
                    .map_err(|e| e.to_string())?;
            }
        }
        fs::rename(&tmp_path, path).map_err(|e| e.to_string())
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

pub fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    write_json_internal(path, value, false)
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn sha256_hex(input: &str) -> String {
    sha256_bytes(input.as_bytes())
}

fn sanitize_cloud_accounts_for_disk(accounts: &HashMap<String, CloudAccountRecord>) -> Value {
    let mut map = serde_json::Map::new();
    for (id, acc) in accounts {
        map.insert(
            id.clone(),
            json!({
                "accountId": acc.account_id,
                "endpoint": acc.endpoint,
                "username": acc.username,
                "secret": "",
                "persistence": acc.persistence,
            }),
        );
    }
    Value::Object(map)
}

pub fn write_private_json(path: &Path, value: &Value) -> Result<(), String> {
    write_json_internal(path, value, true)
}

pub use crate::security::{delete_keychain_secret, load_keychain_secret, save_keychain_secret};

pub fn now_iso() -> String {
    Utc::now().to_rfc3339()
}

pub fn now_sqlite() -> String {
    Utc::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// 统计正文/草稿写作字数（与前端 src/shared/draft-units.ts 一致：非空白字符计数，英文单词按词计数）。
pub fn count_draft_units(text: &str) -> i64 {
    if text.is_empty() {
        return 0;
    }
    let mut cjk_and_punct: i64 = 0;
    let mut latin_words: i64 = 0;
    let mut in_latin = false;

    for ch in text.chars() {
        if ch.is_whitespace() {
            in_latin = false;
            continue;
        }
        if ch.is_ascii_alphanumeric() {
            if !in_latin {
                latin_words += 1;
                in_latin = true;
            }
        } else {
            in_latin = false;
            cjk_and_punct += 1;
        }
    }
    cjk_and_punct + latin_words
}

pub fn normalize_path_key(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    if cfg!(windows) {
        trimmed.to_lowercase()
    } else {
        trimmed.to_string()
    }
}

pub fn same_project_path(left: &Path, right: &str) -> bool {
    normalize_path_key(&left.to_string_lossy()) == normalize_path_key(right)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(s) => out.push(s),
        }
    }
    out
}

pub fn resolve_safe_subpath(root: &Path, target: &str) -> Result<PathBuf, String> {
    if target.contains('\0') {
        return Err("PATH_OUTSIDE_PROJECT_ROOT".to_string());
    }
    let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| normalize_lexical(root));
    let candidate = PathBuf::from(target);
    let joined = if candidate.is_absolute() {
        candidate
    } else {
        canonical_root.join(candidate)
    };
    let lexical = normalize_lexical(&joined);
    if !lexical.starts_with(&canonical_root) {
        return Err("PATH_OUTSIDE_PROJECT_ROOT".to_string());
    }

    // Walk up to the deepest existing ancestor and canonicalize it to defeat symlink escapes
    // even when intermediate child directories do not exist yet.
    let mut existing = lexical.as_path();
    let mut tail_parts: Vec<&std::ffi::OsStr> = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name() else {
            return Err("PATH_OUTSIDE_PROJECT_ROOT".to_string());
        };
        tail_parts.push(name);
        let Some(parent) = existing.parent() else {
            return Err("PATH_OUTSIDE_PROJECT_ROOT".to_string());
        };
        existing = parent;
    }
    let mut real = fs::canonicalize(existing).map_err(|_| "PATH_OUTSIDE_PROJECT_ROOT".to_string())?;
    for part in tail_parts.into_iter().rev() {
        real.push(part);
    }
    if !real.starts_with(&canonical_root) {
        return Err("PATH_OUTSIDE_PROJECT_ROOT".to_string());
    }
    Ok(real)
}

pub fn has_book_file_extension(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("leek"))
        && !path.is_dir()
}

pub fn is_book_file(path: &Path) -> bool {
    has_book_file_extension(path) && path.is_file()
}

pub fn project_db_path(project_root: &Path) -> PathBuf {
    if has_book_file_extension(project_root) {
        return project_root.to_owned();
    }
    let canonical = project_root.join(".ai-novel").join("project.db");
    if canonical.exists() {
        return canonical;
    }
    let legacy = project_root.join("project.db");
    if legacy.exists() {
        return legacy;
    }
    canonical
}

pub fn read_project_id_readonly(project_root: &Path) -> Option<String> {
    if is_book_file(project_root) {
        let db = crate::db::open_project_db_readonly(project_root).ok()?;
        return db.query_row("SELECT project_id FROM book_identity WHERE singleton=1", [], |r| r.get::<_,String>(0)).ok()
            .filter(|s| !s.is_empty());
    }
    let id_file = project_root.join(".ai-novel").join("project.id");
    let existing = fs::read_to_string(&id_file).ok()?;
    let trimmed = existing.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn ensure_project_id(project_root: &Path) -> Result<String, String> {
    if is_book_file(project_root) {
        return read_project_id_readonly(project_root).ok_or_else(|| "PROJECT_ID_MISSING".into());
    }
    let meta_dir = project_root.join(".ai-novel");
    let id_file = meta_dir.join("project.id");
    if meta_dir.is_symlink() || id_file.is_symlink() {
        return Err("PROJECT_DIRECTORY_UNSAFE".into());
    }
    if let Some(existing) = read_project_id_readonly(project_root) {
        return Ok(existing);
    }
    fs::create_dir_all(&meta_dir).map_err(|e| e.to_string())?;
    let id = Uuid::new_v4().to_string();
    let mut file = fs::File::create_new(&id_file).map_err(|e| e.to_string())?;
    std::io::Write::write_all(&mut file, id.as_bytes()).map_err(|e| e.to_string())?;
    Ok(id)
}

impl AppInner {
    /// 在持有同一把锁时校验会话并使用数据库，避免切换作品后误写新连接。
    pub fn verified_project(&self, session: &Value) -> Result<&OpenProject, String> {
        let (Some(pid), Some(lid), Some(path)) = (
            session["projectId"].as_str(),
            session["leaseId"].as_str(),
            session["projectPath"].as_str(),
        ) else {
            return Err("PROJECT_SESSION_REQUIRED".into());
        };
        let open = self.open_project.as_ref().ok_or("PROJECT_NOT_OPEN")?;
        if pid != open.project_id || lid != open.lease_id || !same_project_path(&open.root_path, path) {
            return Err("PROJECT_SESSION_DATABASE_MISMATCH".into());
        }
        Ok(open)
    }

    pub fn project_request<'a>(&self, args: &'a [Value]) -> Result<(&OpenProject, &'a [Value]), String> {
        let (session, params) = args.split_last().ok_or("PROJECT_SESSION_REQUIRED")?;
        Ok((self.verified_project(session)?, params))
    }
}
