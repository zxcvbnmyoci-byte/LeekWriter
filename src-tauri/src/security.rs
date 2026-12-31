use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::state::{constant_time_eq, is_safe_identifier, resolve_app_data_dir};

const KEYCHAIN_SERVICE: &str = "com.leekwriter.cloud-backup";
const VAULT_FILE_NAME: &str = "cloud-secrets.vault.json";

#[derive(Debug, Default, Serialize, Deserialize)]
struct EncryptedVaultFile {
    version: u8,
    entries: HashMap<String, EncryptedSecretEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedSecretEntry {
    pub nonce_hex: String,
    pub ciphertext_b64: String,
    pub mac_hex: String,
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut k_block = [0u8; 64];
    if key.len() > 64 {
        let hashed = Sha256::digest(key);
        k_block[..32].copy_from_slice(&hashed);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    outer.finalize().into()
}

fn xor_sha256_ctr(enc_key: &[u8; 32], nonce: &[u8; 16], input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut counter: u32 = 0;
    for chunk in input.chunks(32) {
        let mut h = Sha256::new();
        h.update(enc_key);
        h.update(nonce);
        h.update(counter.to_be_bytes());
        let stream = h.finalize();
        for (i, b) in chunk.iter().enumerate() {
            out.push(b ^ stream[i]);
        }
        counter = counter.wrapping_add(1);
    }
    out
}

fn derive_vault_keys(master: &[u8]) -> ([u8; 32], [u8; 32]) {
    let enc_key = hmac_sha256(master, b"leekwriter-vault-enc-v1");
    let mac_key = hmac_sha256(master, b"leekwriter-vault-mac-v1");
    (enc_key, mac_key)
}

fn read_existing_master_seed(app_data_dir: &Path) -> Option<[u8; 32]> {
    let key_path = app_data_dir.join(".vault-key");
    let existing = fs::read(&key_path).ok()?;
    if existing.len() != 32 {
        return None;
    }
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&existing);
    Some(arr)
}

fn atomic_write_private(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp-{}", Uuid::new_v4().simple()));
    fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

fn machine_master_seed(app_data_dir: &Path) -> [u8; 32] {
    if let Some(existing) = read_existing_master_seed(app_data_dir) {
        return existing;
    }
    let seed = format!(
        "{}:{}:{}:{}",
        Uuid::new_v4(),
        Uuid::new_v4(),
        std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .unwrap_or_default(),
        app_data_dir.to_string_lossy()
    );
    let digest: [u8; 32] = Sha256::digest(seed.as_bytes()).into();
    let key_path = app_data_dir.join(".vault-key");
    let _ = atomic_write_private(&key_path, &digest);
    digest
}

pub fn seal_secret(master: &[u8], account_id: &str, plaintext: &str) -> EncryptedSecretEntry {
    let (enc_key, mac_key) = derive_vault_keys(master);
    let nonce_uuid = Uuid::new_v4();
    let nonce: [u8; 16] = *nonce_uuid.as_bytes();
    let ciphertext = xor_sha256_ctr(&enc_key, &nonce, plaintext.as_bytes());
    let mut mac_input = Vec::with_capacity(account_id.len() + 1 + nonce.len() + ciphertext.len());
    mac_input.extend_from_slice(account_id.as_bytes());
    mac_input.push(0);
    mac_input.extend_from_slice(&nonce);
    mac_input.extend_from_slice(&ciphertext);
    let mac = hmac_sha256(&mac_key, &mac_input);
    EncryptedSecretEntry {
        nonce_hex: hex::encode(nonce),
        ciphertext_b64: base64::engine::general_purpose::STANDARD.encode(&ciphertext),
        mac_hex: hex::encode(mac),
    }
}

pub fn open_secret(master: &[u8], account_id: &str, entry: &EncryptedSecretEntry) -> Option<String> {
    let (enc_key, mac_key) = derive_vault_keys(master);
    let nonce_vec = hex::decode(&entry.nonce_hex).ok()?;
    if nonce_vec.len() != 16 {
        return None;
    }
    let mut nonce = [0u8; 16];
    nonce.copy_from_slice(&nonce_vec);
    let ciphertext = base64::engine::general_purpose::STANDARD
        .decode(&entry.ciphertext_b64)
        .ok()?;
    let expected_mac = hex::decode(&entry.mac_hex).ok()?;
    let mut mac_input = Vec::with_capacity(account_id.len() + 1 + nonce.len() + ciphertext.len());
    mac_input.extend_from_slice(account_id.as_bytes());
    mac_input.push(0);
    mac_input.extend_from_slice(&nonce);
    mac_input.extend_from_slice(&ciphertext);
    let computed_mac = hmac_sha256(&mac_key, &mac_input);
    if !constant_time_eq(&computed_mac, &expected_mac) {
        return None;
    }
    let plain_bytes = xor_sha256_ctr(&enc_key, &nonce, &ciphertext);
    String::from_utf8(plain_bytes).ok()
}

fn vault_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(VAULT_FILE_NAME)
}

pub fn save_vault_secret_in(app_data_dir: &Path, account_id: &str, secret: &str) -> bool {
    if !is_safe_identifier(account_id, 128) || secret.is_empty() {
        return false;
    }
    let path = vault_path(app_data_dir);
    let mut vault: EncryptedVaultFile = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(EncryptedVaultFile {
            version: 1,
            entries: HashMap::new(),
        });
    let master = machine_master_seed(app_data_dir);
    let sealed = seal_secret(&master, account_id, secret);
    vault.version = 1;
    vault.entries.insert(account_id.to_string(), sealed);
    let _ = fs::create_dir_all(app_data_dir);
    let Ok(text) = serde_json::to_string_pretty(&vault) else {
        return false;
    };
    atomic_write_private(&path, text.as_bytes()).is_ok()
}

pub fn load_vault_secret_in(app_data_dir: &Path, account_id: &str) -> Option<String> {
    if !is_safe_identifier(account_id, 128) {
        return None;
    }
    let path = vault_path(app_data_dir);
    let vault: EncryptedVaultFile = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())?;
    let entry = vault.entries.get(account_id)?;
    let master = read_existing_master_seed(app_data_dir)?;
    open_secret(&master, account_id, entry)
}

pub fn delete_vault_secret_in(app_data_dir: &Path, account_id: &str) {
    if !is_safe_identifier(account_id, 128) {
        return;
    }
    let path = vault_path(app_data_dir);
    let Ok(text) = fs::read_to_string(&path) else {
        return;
    };
    let Ok(mut vault) = serde_json::from_str::<EncryptedVaultFile>(&text) else {
        return;
    };
    if vault.entries.remove(account_id).is_some() {
        if let Ok(updated) = serde_json::to_string_pretty(&vault) {
            let _ = atomic_write_private(&path, updated.as_bytes());
        }
    }
}

/// 跨平台持久化安全凭据：
/// - macOS 优先写入系统 Keychain，失败时回退到受保护的本地认证加密保险库；
/// - Linux 优先尝试 libsecret (`secret-tool`)，不可用时回退到本地认证加密保险库；
/// - Windows 使用本地认证加密保险库持久化，确保重启后凭据不丢失。
pub fn save_keychain_secret(account_id: &str, secret: &str) -> bool {
    if !is_safe_identifier(account_id, 128) || secret.is_empty() {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        if save_macos_keychain(account_id, secret) {
            return true;
        }
    }
    #[cfg(target_os = "linux")]
    {
        if save_linux_secret_tool(account_id, secret) {
            return true;
        }
    }
    save_vault_secret_in(&resolve_app_data_dir(), account_id, secret)
}

pub fn load_keychain_secret(account_id: &str) -> Option<String> {
    if !is_safe_identifier(account_id, 128) {
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(val) = load_macos_keychain(account_id) {
            return Some(val);
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(val) = load_linux_secret_tool(account_id) {
            return Some(val);
        }
    }
    load_vault_secret_in(&resolve_app_data_dir(), account_id)
}

pub fn delete_keychain_secret(account_id: &str) {
    if !is_safe_identifier(account_id, 128) {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        delete_macos_keychain(account_id);
    }
    #[cfg(target_os = "linux")]
    {
        delete_linux_secret_tool(account_id);
    }
    delete_vault_secret_in(&resolve_app_data_dir(), account_id);
}

#[cfg(target_os = "macos")]
fn save_macos_keychain(account_id: &str, secret: &str) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let escape_arg = |s: &str| {
        let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    };
    if secret.contains('\n') || secret.contains('\r') || secret.contains('\0') {
        return false;
    }
    let line = format!(
        "add-generic-password -U -s {} -a {} -w {}\n",
        escape_arg(KEYCHAIN_SERVICE),
        escape_arg(account_id),
        escape_arg(secret),
    );
    let Ok(mut child) = Command::new("/usr/bin/security")
        .arg("-i")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        if stdin.write_all(line.as_bytes()).is_err() {
            return false;
        }
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn load_macos_keychain(account_id: &str) -> Option<String> {
    use std::process::Command;
    let out = Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-s",
            KEYCHAIN_SERVICE,
            "-a",
            account_id,
            "-w",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout)
        .trim_end_matches(['\r', '\n'])
        .to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(target_os = "macos")]
fn delete_macos_keychain(account_id: &str) {
    use std::process::Command;
    let _ = Command::new("/usr/bin/security")
        .args([
            "delete-generic-password",
            "-s",
            KEYCHAIN_SERVICE,
            "-a",
            account_id,
        ])
        .output();
}

#[cfg(target_os = "linux")]
fn save_linux_secret_tool(account_id: &str, secret: &str) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let Ok(mut child) = Command::new("secret-tool")
        .args([
            "store",
            "--label=LeekWriter Cloud Backup",
            "service",
            KEYCHAIN_SERVICE,
            "account",
            account_id,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        if stdin.write_all(secret.as_bytes()).is_err() {
            return false;
        }
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn load_linux_secret_tool(account_id: &str) -> Option<String> {
    use std::process::Command;
    let out = Command::new("secret-tool")
        .args(["lookup", "service", KEYCHAIN_SERVICE, "account", account_id])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout)
        .trim_end_matches(['\r', '\n'])
        .to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(target_os = "linux")]
fn delete_linux_secret_tool(account_id: &str) {
    use std::process::Command;
    let _ = Command::new("secret-tool")
        .args(["clear", "service", KEYCHAIN_SERVICE, "account", account_id])
        .output();
}
