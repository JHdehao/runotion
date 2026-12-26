//! 跨平台系统钥匙串集成：保护 AI API Key，避免明文落盘到 SQLite `app_prefs`。
//!
//! 零第三方原生依赖、零 `unsafe`：
//! - macOS：原生 `/usr/bin/security`（Keychain Services）
//! - Linux：原生 freedesktop Secret Service（`secret-tool`，经 stdin 传入密钥不入命令行参数）
//! - Windows：原生 Windows DPAPI（`ProtectedData` CurrentUser 作用域加密文件）
//! - iOS / Android / 无桌面钥匙串环境：自动优雅回退到本地应用私有 SQLite，并在 UI 中明确提示。
//! - 测试环境（`cfg(test)` 或 `RUNOTION_KEYCHAIN_BACKEND=memory`）：隔离进程内内存存储，不污染宿主真实钥匙串。

use crate::ai_bridge::PREF_AI_ROUTE;
use crate::i18n::Locale;
use runotion_agent::ModelRoute;
use runotion_core::{SqliteStore, Store};
use std::cell::RefCell;
use std::collections::HashMap;

pub const KEYCHAIN_SERVICE: &str = "com.jhdehao.runotion";
pub const KEYCHAIN_ACCOUNT_AI_API_KEY: &str = "ai_route_api_key";
pub const PREF_AI_KEY_IN_KEYCHAIN: &str = "ai.route.api_key_in_keychain";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeychainBackendKind {
    MacOsKeychain,
    LinuxSecretService,
    WindowsDpapi,
    MemoryTest,
    Unavailable,
}

impl KeychainBackendKind {
    pub fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::MacOsKeychain => locale.t("macOS 系统钥匙串", "macOS Keychain"),
            Self::LinuxSecretService => {
                locale.t("Linux 系统密钥环 (Secret Service)", "Linux Secret Service")
            }
            Self::WindowsDpapi => locale.t("Windows DPAPI 凭证保护", "Windows DPAPI"),
            Self::MemoryTest => locale.t("测试内存钥匙串", "In-Memory Test Keychain"),
            Self::Unavailable => locale.t("本地数据库回退", "Local SQLite Fallback"),
        }
    }

    pub fn is_secure_os_store(self) -> bool {
        !matches!(self, Self::Unavailable)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeychainPersistOutcome {
    pub stored_in_keychain: bool,
    pub backend: KeychainBackendKind,
}

thread_local! {
    static TEST_VAULT: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// 测试辅助：清空当前测试线程的隔离内存钥匙串
#[cfg(test)]
pub fn clear_test_vault() {
    TEST_VAULT.with(|v| v.borrow_mut().clear());
}

/// 探测当前平台可用的系统钥匙串后端
pub fn active_backend_kind() -> KeychainBackendKind {
    if let Ok(override_kind) = std::env::var("RUNOTION_KEYCHAIN_BACKEND") {
        match override_kind.trim().to_ascii_lowercase().as_str() {
            "memory" | "test" => return KeychainBackendKind::MemoryTest,
            "disabled" | "none" | "off" => return KeychainBackendKind::Unavailable,
            _ => {}
        }
    }

    if cfg!(test) {
        return KeychainBackendKind::MemoryTest;
    }

    #[cfg(target_os = "macos")]
    {
        if std::path::Path::new("/usr/bin/security").exists() {
            KeychainBackendKind::MacOsKeychain
        } else {
            KeychainBackendKind::Unavailable
        }
    }

    #[cfg(target_os = "linux")]
    {
        let has_session = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
            || std::env::var_os("XDG_RUNTIME_DIR").is_some();
        if has_session && command_exists("secret-tool") {
            KeychainBackendKind::LinuxSecretService
        } else {
            KeychainBackendKind::Unavailable
        }
    }

    #[cfg(target_os = "windows")]
    {
        if command_exists("powershell") || command_exists("pwsh") {
            KeychainBackendKind::WindowsDpapi
        } else {
            KeychainBackendKind::Unavailable
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        KeychainBackendKind::Unavailable
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn command_exists(bin: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(bin);
        if candidate.is_file() {
            return true;
        }
        #[cfg(target_os = "windows")]
        {
            if dir.join(format!("{bin}.exe")).is_file() {
                return true;
            }
        }
    }
    false
}

/// 将密钥写入系统钥匙串
pub fn store_secret(account: &str, secret: &str) -> Result<KeychainBackendKind, String> {
    let backend = active_backend_kind();
    match backend {
        KeychainBackendKind::MemoryTest => {
            TEST_VAULT.with(|v| {
                v.borrow_mut().insert(account.to_string(), secret.to_string());
            });
            Ok(backend)
        }
        KeychainBackendKind::Unavailable => Err("system keychain unavailable".to_string()),
        KeychainBackendKind::MacOsKeychain => {
            #[cfg(target_os = "macos")]
            {
                let status = std::process::Command::new("/usr/bin/security")
                    .args([
                        "add-generic-password",
                        "-U",
                        "-s",
                        KEYCHAIN_SERVICE,
                        "-a",
                        account,
                        "-w",
                        secret,
                    ])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .map_err(|e| format!("security add failed: {e}"))?;
                if status.success() {
                    Ok(backend)
                } else {
                    Err(format!("security exited with {status}"))
                }
            }
            #[cfg(not(target_os = "macos"))]
            Err("macos keychain unsupported on this target".to_string())
        }
        KeychainBackendKind::LinuxSecretService => {
            #[cfg(target_os = "linux")]
            {
                use std::io::Write;
                let mut child = std::process::Command::new("secret-tool")
                    .args([
                        "store",
                        "--label",
                        &format!("Runotion API Key ({account})"),
                        "service",
                        KEYCHAIN_SERVICE,
                        "account",
                        account,
                    ])
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .map_err(|e| format!("secret-tool spawn failed: {e}"))?;
                if let Some(mut stdin) = child.stdin.take() {
                    stdin
                        .write_all(secret.as_bytes())
                        .map_err(|e| format!("secret-tool stdin write failed: {e}"))?;
                }
                let status = child
                    .wait()
                    .map_err(|e| format!("secret-tool wait failed: {e}"))?;
                if status.success() {
                    Ok(backend)
                } else {
                    Err(format!("secret-tool exited with {status}"))
                }
            }
            #[cfg(not(target_os = "linux"))]
            Err("linux secret-tool unsupported on this target".to_string())
        }
        KeychainBackendKind::WindowsDpapi => {
            #[cfg(target_os = "windows")]
            {
                use std::io::Write;
                let path = dpapi_secret_path(account)?;
                let ps = if command_exists("pwsh") {
                    "pwsh"
                } else {
                    "powershell"
                };
                let script = "$s=[Console]::In.ReadToEnd(); Add-Type -AssemblyName System.Security; \
                    $b=[Text.Encoding]::UTF8.GetBytes($s); \
                    $e=[Security.Cryptography.ProtectedData]::Protect($b,$null,[Security.Cryptography.DataProtectionScope]::CurrentUser); \
                    [IO.File]::WriteAllBytes($env:RUNOTION_DPAPI_PATH,$e)";
                let mut child = std::process::Command::new(ps)
                    .args(["-NoProfile", "-NonInteractive", "-Command", script])
                    .env("RUNOTION_DPAPI_PATH", &path)
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .map_err(|e| format!("dpapi spawn failed: {e}"))?;
                if let Some(mut stdin) = child.stdin.take() {
                    stdin
                        .write_all(secret.as_bytes())
                        .map_err(|e| format!("dpapi stdin failed: {e}"))?;
                }
                let status = child
                    .wait()
                    .map_err(|e| format!("dpapi wait failed: {e}"))?;
                if status.success() {
                    Ok(backend)
                } else {
                    Err(format!("dpapi exited with {status}"))
                }
            }
            #[cfg(not(target_os = "windows"))]
            Err("windows dpapi unsupported on this target".to_string())
        }
    }
}

/// 从系统钥匙串读取密钥
pub fn load_secret(account: &str) -> Result<Option<String>, String> {
    let backend = active_backend_kind();
    match backend {
        KeychainBackendKind::MemoryTest => {
            Ok(TEST_VAULT.with(|v| v.borrow().get(account).cloned().filter(|s| !s.is_empty())))
        }
        KeychainBackendKind::Unavailable => Ok(None),
        KeychainBackendKind::MacOsKeychain => {
            #[cfg(target_os = "macos")]
            {
                let out = std::process::Command::new("/usr/bin/security")
                    .args([
                        "find-generic-password",
                        "-s",
                        KEYCHAIN_SERVICE,
                        "-a",
                        account,
                        "-w",
                    ])
                    .output()
                    .map_err(|e| format!("security lookup failed: {e}"))?;
                if !out.status.success() {
                    return Ok(None);
                }
                let s = String::from_utf8_lossy(&out.stdout)
                    .trim_end_matches(['\r', '\n'])
                    .to_string();
                Ok((!s.is_empty()).then_some(s))
            }
            #[cfg(not(target_os = "macos"))]
            Ok(None)
        }
        KeychainBackendKind::LinuxSecretService => {
            #[cfg(target_os = "linux")]
            {
                let out = std::process::Command::new("secret-tool")
                    .args(["lookup", "service", KEYCHAIN_SERVICE, "account", account])
                    .output()
                    .map_err(|e| format!("secret-tool lookup failed: {e}"))?;
                if !out.status.success() {
                    return Ok(None);
                }
                let s = String::from_utf8_lossy(&out.stdout)
                    .trim_end_matches(['\r', '\n'])
                    .to_string();
                Ok((!s.is_empty()).then_some(s))
            }
            #[cfg(not(target_os = "linux"))]
            Ok(None)
        }
        KeychainBackendKind::WindowsDpapi => {
            #[cfg(target_os = "windows")]
            {
                let path = dpapi_secret_path(account)?;
                if !path.is_file() {
                    return Ok(None);
                }
                let ps = if command_exists("pwsh") {
                    "pwsh"
                } else {
                    "powershell"
                };
                let script = "Add-Type -AssemblyName System.Security; \
                    $e=[IO.File]::ReadAllBytes($env:RUNOTION_DPAPI_PATH); \
                    $b=[Security.Cryptography.ProtectedData]::Unprotect($e,$null,[Security.Cryptography.DataProtectionScope]::CurrentUser); \
                    [Console]::Out.Write([Text.Encoding]::UTF8.GetString($b))";
                let out = std::process::Command::new(ps)
                    .args(["-NoProfile", "-NonInteractive", "-Command", script])
                    .env("RUNOTION_DPAPI_PATH", &path)
                    .output()
                    .map_err(|e| format!("dpapi read failed: {e}"))?;
                if !out.status.success() {
                    return Ok(None);
                }
                let s = String::from_utf8_lossy(&out.stdout).to_string();
                Ok((!s.is_empty()).then_some(s))
            }
            #[cfg(not(target_os = "windows"))]
            Ok(None)
        }
    }
}

/// 从系统钥匙串删除密钥
pub fn delete_secret(account: &str) -> Result<(), String> {
    let backend = active_backend_kind();
    match backend {
        KeychainBackendKind::MemoryTest => {
            TEST_VAULT.with(|v| {
                v.borrow_mut().remove(account);
            });
            Ok(())
        }
        KeychainBackendKind::Unavailable => Ok(()),
        KeychainBackendKind::MacOsKeychain => {
            #[cfg(target_os = "macos")]
            {
                let _ = std::process::Command::new("/usr/bin/security")
                    .args([
                        "delete-generic-password",
                        "-s",
                        KEYCHAIN_SERVICE,
                        "-a",
                        account,
                    ])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            }
            Ok(())
        }
        KeychainBackendKind::LinuxSecretService => {
            #[cfg(target_os = "linux")]
            {
                let _ = std::process::Command::new("secret-tool")
                    .args(["clear", "service", KEYCHAIN_SERVICE, "account", account])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            }
            Ok(())
        }
        KeychainBackendKind::WindowsDpapi => {
            #[cfg(target_os = "windows")]
            {
                if let Ok(path) = dpapi_secret_path(account) {
                    let _ = std::fs::remove_file(path);
                }
            }
            Ok(())
        }
    }
}

#[cfg(target_os = "windows")]
fn dpapi_secret_path(account: &str) -> Result<std::path::PathBuf, String> {
    let dir = crate::resolve_standard_data_dir().join("secrets");
    std::fs::create_dir_all(&dir).map_err(|e| format!("create secrets dir failed: {e}"))?;
    let safe: String = account
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    Ok(dir.join(format!("{safe}.dpapi")))
}

/// 持久化 AI 模型路由：API Key 优先写入系统钥匙串，不向 SQLite 明文落盘；不可用时自动安全回退。
pub fn persist_route_with_keychain(
    store: &SqliteStore,
    route: &ModelRoute,
) -> KeychainPersistOutcome {
    let mut sanitized = route.clone();
    match route.api_key.as_deref().filter(|k| !k.is_empty()) {
        Some(secret) => match store_secret(KEYCHAIN_ACCOUNT_AI_API_KEY, secret) {
            Ok(backend) => {
                sanitized.api_key = None;
                if let Ok(json) = serde_json::to_string(&sanitized) {
                    let _ = store.set_pref(PREF_AI_ROUTE, &json);
                }
                let _ = store.set_pref(PREF_AI_KEY_IN_KEYCHAIN, "true");
                KeychainPersistOutcome {
                    stored_in_keychain: true,
                    backend,
                }
            }
            Err(_) => {
                // 系统钥匙串不可用（例如无桌面环境的无头会话），优雅回落本地 SQLite
                if let Ok(json) = serde_json::to_string(route) {
                    let _ = store.set_pref(PREF_AI_ROUTE, &json);
                }
                let _ = store.set_pref(PREF_AI_KEY_IN_KEYCHAIN, "false");
                KeychainPersistOutcome {
                    stored_in_keychain: false,
                    backend: KeychainBackendKind::Unavailable,
                }
            }
        },
        None => {
            let _ = delete_secret(KEYCHAIN_ACCOUNT_AI_API_KEY);
            if let Ok(json) = serde_json::to_string(&sanitized) {
                let _ = store.set_pref(PREF_AI_ROUTE, &json);
            }
            let _ = store.set_pref(PREF_AI_KEY_IN_KEYCHAIN, "false");
            KeychainPersistOutcome {
                stored_in_keychain: false,
                backend: active_backend_kind(),
            }
        }
    }
}

/// 从 SQLite 与系统钥匙串恢复 AI 模型路由；若发现旧版明文 API Key，自动迁移到系统钥匙串并擦除 SQLite 明文。
/// 返回 `(ModelRoute, api_key_stored_in_keychain)`。
pub fn load_route_with_keychain(store: &SqliteStore) -> Option<(ModelRoute, bool)> {
    let raw = store.get_pref(PREF_AI_ROUTE).ok().flatten()?;
    let mut route = serde_json::from_str::<ModelRoute>(&raw).ok()?;
    let key_in_kc = store
        .get_pref(PREF_AI_KEY_IN_KEYCHAIN)
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_str::<bool>(&v).ok())
        .unwrap_or(false);

    if let Some(legacy_plain) = route.api_key.as_deref().filter(|k| !k.is_empty()) {
        // 旧版明文迁移：尝试迁入系统钥匙串并清掉 SQLite 明文
        if store_secret(KEYCHAIN_ACCOUNT_AI_API_KEY, legacy_plain).is_ok() {
            let mut stripped = route.clone();
            stripped.api_key = None;
            if let Ok(json) = serde_json::to_string(&stripped) {
                let _ = store.set_pref(PREF_AI_ROUTE, &json);
            }
            let _ = store.set_pref(PREF_AI_KEY_IN_KEYCHAIN, "true");
            return Some((route, true));
        }
        return Some((route, false));
    }

    if key_in_kc {
        if let Ok(Some(secret)) = load_secret(KEYCHAIN_ACCOUNT_AI_API_KEY) {
            route.api_key = Some(secret);
            return Some((route, true));
        }
        return Some((route, false));
    }

    Some((route, false))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use runotion_agent::ProviderKind;

    #[test]
    fn keychain_strips_plaintext_from_sqlite_and_restores_on_load() {
        clear_test_vault();
        let store = SqliteStore::open_in_memory("kc-test").unwrap();
        let route = ModelRoute {
            label: "Anthropic".into(),
            provider: ProviderKind::Anthropic,
            base_url: runotion_agent::config::DEFAULT_ANTHROPIC_BASE_URL.into(),
            model: "claude-sonnet-4-5".into(),
            api_key: Some("sk-ant-secret-999".into()),
            ..ModelRoute::default()
        };

        let out = persist_route_with_keychain(&store, &route);
        assert!(out.stored_in_keychain);

        // SQLite 中绝不能出现明文 API Key
        let raw_pref = store.get_pref(PREF_AI_ROUTE).unwrap().unwrap();
        assert!(!raw_pref.contains("sk-ant-secret-999"));
        assert_eq!(
            store.get_pref(PREF_AI_KEY_IN_KEYCHAIN).unwrap().as_deref(),
            Some("true")
        );

        // 恢复时自动从钥匙串回填
        let (restored, in_kc) = load_route_with_keychain(&store).unwrap();
        assert!(in_kc);
        assert_eq!(restored.api_key.as_deref(), Some("sk-ant-secret-999"));

        // 清空 Key 时同步清除钥匙串条目
        let local = ModelRoute::local_default();
        let cleared = persist_route_with_keychain(&store, &local);
        assert!(!cleared.stored_in_keychain);
        assert_eq!(load_secret(KEYCHAIN_ACCOUNT_AI_API_KEY).unwrap(), None);
    }

    #[test]
    fn legacy_plaintext_pref_auto_migrates_to_keychain() {
        clear_test_vault();
        let store = SqliteStore::open_in_memory("kc-migrate").unwrap();
        let legacy = ModelRoute {
            label: "OpenAI".into(),
            provider: ProviderKind::OpenAiCompat,
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4o-mini".into(),
            api_key: Some("sk-legacy-plain-42".into()),
            ..ModelRoute::default()
        };
        let legacy_json = serde_json::to_string(&legacy).unwrap();
        store.set_pref(PREF_AI_ROUTE, &legacy_json).unwrap();

        let (loaded, in_kc) = load_route_with_keychain(&store).unwrap();
        assert!(in_kc);
        assert_eq!(loaded.api_key.as_deref(), Some("sk-legacy-plain-42"));

        // 迁移后 SQLite 明文已被擦除
        let migrated_json = store.get_pref(PREF_AI_ROUTE).unwrap().unwrap();
        assert!(!migrated_json.contains("sk-legacy-plain-42"));
    }
}
