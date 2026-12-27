//! 跨平台系统钥匙串集成：保护 AI API Key，避免明文落盘到 SQLite `app_prefs`。
//!
//! 零第三方原生依赖、零 `unsafe`：
//! - macOS：原生 `/usr/bin/security`（Keychain Services）
//! - Linux：原生 freedesktop Secret Service（`secret-tool`，经 stdin 传入密钥不入命令行参数）
//! - Windows：原生 Windows DPAPI（`ProtectedData` CurrentUser 作用域加密文件）
//! - iOS / Android / 无桌面钥匙串环境：自动优雅回退到本地应用私有 SQLite，并在 UI 中明确提示。
//! - 测试环境（仅 `cfg(test)`，可用 `RUNOTION_KEYCHAIN_BACKEND=memory` 覆盖）：隔离进程内内存存储，不污染宿主真实钥匙串。

use crate::ai_bridge::PREF_AI_ROUTE;
use crate::i18n::Locale;
use runotion_agent::{ModelRoute, ProviderKind};
use runotion_core::{SqliteStore, Store};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;

pub const KEYCHAIN_SERVICE: &str = "com.jhdehao.runotion";
pub const KEYCHAIN_ACCOUNT_AI_API_KEY: &str = "ai_route_api_key";
pub const PREF_AI_KEY_IN_KEYCHAIN: &str = "ai.route.api_key_in_keychain";
/// 当前钥匙串密钥所属的模型端点（Provider + base_url），避免把 A 厂商密钥发往 B 厂商
pub const PREF_AI_KEY_ENDPOINT: &str = "ai.route.api_key_endpoint";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyEndpoint {
    pub provider: ProviderKind,
    pub base_url: String,
}

fn normalize_base_url(raw: &str) -> String {
    raw.trim().trim_end_matches('/').to_ascii_lowercase()
}

/// 构造指定 Provider + base_url 的规范化端点标识
pub fn endpoint_for(provider: ProviderKind, base_url: &str) -> KeyEndpoint {
    KeyEndpoint {
        provider,
        base_url: normalize_base_url(base_url),
    }
}

/// 提取路由的规范化端点标识
pub fn route_key_endpoint(route: &ModelRoute) -> KeyEndpoint {
    endpoint_for(route.provider, &route.base_url)
}

/// 是否为本地/局域网 OpenAI 兼容端点（环回、私有 LAN IP 或 localhost 主机名，无需云端 API Key）
pub fn is_local_endpoint(base_url: &str) -> bool {
    let normalized = normalize_base_url(base_url);
    let after_scheme = normalized.split("://").nth(1).unwrap_or(&normalized);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or(after_scheme);
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    let host = host.trim_end_matches('.');
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || matches!(ip, std::net::IpAddr::V4(v4) if v4.is_private() || v4.is_link_local())
        }
        Err(_) => false,
    }
}

fn stored_key_endpoint(store: &SqliteStore) -> Option<KeyEndpoint> {
    let raw = store.get_pref(PREF_AI_KEY_ENDPOINT).ok().flatten()?;
    serde_json::from_str(&raw).ok()
}

fn set_stored_key_endpoint(store: &SqliteStore, endpoint: &KeyEndpoint) -> Result<(), String> {
    let json = serde_json::to_string(endpoint)
        .map_err(|e| format!("序列化密钥端点失败：{e}"))?;
    store
        .set_pref(PREF_AI_KEY_ENDPOINT, &json)
        .map_err(|e| format!("写入密钥端点失败：{e}"))
}

fn clear_stored_key_endpoint(store: &SqliteStore) -> Result<(), String> {
    store
        .set_pref(PREF_AI_KEY_ENDPOINT, "\"\"")
        .map_err(|e| format!("清除密钥端点失败：{e}"))
}

/// 记录第一条持久化错误，避免后续失败覆盖根因
fn record_persist_error(error: &mut Option<String>, err: String) {
    if error.is_none() {
        *error = Some(err);
    }
}

/// 仅当钥匙串中密钥归属的端点与期望端点一致时才读取，防止跨厂商误用旧密钥
pub fn load_secret_for_endpoint(store: &SqliteStore, endpoint: &KeyEndpoint) -> Option<String> {
    if stored_key_endpoint(store).as_ref() != Some(endpoint) {
        return None;
    }
    load_secret(KEYCHAIN_ACCOUNT_AI_API_KEY).ok().flatten()
}

/// macOS `security add-generic-password` 参数：不携带 `-w <secret>`，由 security 交互式提示读取
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn macos_security_add_args(account: &str) -> Vec<String> {
    vec![
        "add-generic-password".to_string(),
        "-U".to_string(),
        "-s".to_string(),
        KEYCHAIN_SERVICE.to_string(),
        "-a".to_string(),
        account.to_string(),
    ]
}

/// 经 pty 写入交互式密码提示（输入 + 确认两行）
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn macos_security_prompt_payload(secret: &str) -> String {
    format!("{secret}\n{secret}\n")
}

/// 向子进程 stdin 写入载荷并等待退出；任何失败路径都会 kill + wait 回收子进程，避免僵尸进程泄漏
fn finish_child_with_input(
    child: &mut std::process::Child,
    payload: &[u8],
    label: &str,
) -> Result<(std::process::ExitStatus, String), String> {
    use std::io::{Read, Write};
    if let Some(mut stdin) = child.stdin.take()
        && let Err(e) = stdin.write_all(payload)
    {
        drop(stdin);
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("{label} stdin write failed: {e}"));
    }
    let status = match child.wait() {
        Ok(status) => status,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{label} wait failed: {e}"));
        }
    };
    let mut stderr = String::new();
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut stderr);
    }
    Ok((status, stderr))
}

fn stderr_suffix(stderr: &str) -> String {
    let trimmed = stderr.trim();
    if trimmed.is_empty() {
        String::new()
    } else {
        format!(": {trimmed}")
    }
}

/// PowerShell 宿主优先级：优先 pwsh（PowerShell 7），失败时回退系统自带 powershell
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn powershell_candidates(has_pwsh: bool, has_powershell: bool) -> Vec<&'static str> {
    let mut hosts = Vec::new();
    if has_pwsh {
        hosts.push("pwsh");
    }
    if has_powershell {
        hosts.push("powershell");
    }
    hosts
}

/// 判断删除命令失败是否只是条目不存在（视为已删除成功）
#[cfg_attr(
    not(any(target_os = "macos", target_os = "linux", test)),
    allow(dead_code)
)]
fn is_delete_not_found(stderr: &str, code: Option<i32>) -> bool {
    if code == Some(44) {
        return true;
    }
    let lower = stderr.to_ascii_lowercase();
    lower.contains("could not be found")
        || lower.contains("not found")
        || lower.contains("no such")
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeychainPersistOutcome {
    pub stored_in_keychain: bool,
    pub backend: KeychainBackendKind,
    /// 持久化过程中的首个错误（若设置未完整落盘，调用方应提示用户而不是假装成功）
    pub error: Option<String>,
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
    // 仅测试构建允许环境变量覆盖，生产二进制不能被继承的环境变量强制降级到内存/明文回退
    #[cfg(test)]
    if let Ok(override_kind) = std::env::var("RUNOTION_KEYCHAIN_BACKEND") {
        match override_kind.trim().to_ascii_lowercase().as_str() {
            "memory" | "test" => return KeychainBackendKind::MemoryTest,
            "disabled" | "none" | "off" => return KeychainBackendKind::Unavailable,
            _ => {}
        }
    }

    #[cfg(test)]
    {
        KeychainBackendKind::MemoryTest
    }

    #[cfg(all(not(test), target_os = "macos"))]
    {
        if std::path::Path::new("/usr/bin/security").exists() {
            KeychainBackendKind::MacOsKeychain
        } else {
            KeychainBackendKind::Unavailable
        }
    }

    #[cfg(all(not(test), target_os = "linux"))]
    {
        let has_session = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
            || std::env::var_os("XDG_RUNTIME_DIR").is_some();
        if has_session && command_exists("secret-tool") {
            KeychainBackendKind::LinuxSecretService
        } else {
            KeychainBackendKind::Unavailable
        }
    }

    #[cfg(all(not(test), target_os = "windows"))]
    {
        if command_exists("powershell") || command_exists("pwsh") {
            KeychainBackendKind::WindowsDpapi
        } else {
            KeychainBackendKind::Unavailable
        }
    }

    #[cfg(all(not(test), not(any(target_os = "macos", target_os = "linux", target_os = "windows"))))]
    {
        KeychainBackendKind::Unavailable
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
#[cfg_attr(test, allow(dead_code))]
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
                // 通过 /usr/bin/script 分配 pty 走 security 交互式密码提示，密钥仅经 stdin/pty 传入，
                // 不出现在 argv（ps / 审计日志 / EDR 均不可见）
                let mut child = std::process::Command::new("/usr/bin/script")
                    .args(["-q", "/dev/null", "/usr/bin/security"])
                    .args(macos_security_add_args(account))
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::piped())
                    .spawn()
                    .map_err(|e| format!("security add spawn failed: {e}"))?;
                let (status, stderr) = finish_child_with_input(
                    &mut child,
                    macos_security_prompt_payload(secret).as_bytes(),
                    "security add",
                )?;
                if status.success() {
                    Ok(backend)
                } else {
                    Err(format!(
                        "security exited with {status}{}",
                        stderr_suffix(&stderr)
                    ))
                }
            }
            #[cfg(not(target_os = "macos"))]
            Err("macos keychain unsupported on this target".to_string())
        }
        KeychainBackendKind::LinuxSecretService => {
            #[cfg(target_os = "linux")]
            {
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
                    .stderr(std::process::Stdio::piped())
                    .spawn()
                    .map_err(|e| format!("secret-tool spawn failed: {e}"))?;
                let (status, stderr) =
                    finish_child_with_input(&mut child, secret.as_bytes(), "secret-tool")?;
                if status.success() {
                    Ok(backend)
                } else {
                    Err(format!(
                        "secret-tool exited with {status}{}",
                        stderr_suffix(&stderr)
                    ))
                }
            }
            #[cfg(not(target_os = "linux"))]
            Err("linux secret-tool unsupported on this target".to_string())
        }
        KeychainBackendKind::WindowsDpapi => {
            #[cfg(target_os = "windows")]
            {
                let path = dpapi_secret_path(account)?;
                let hosts =
                    powershell_candidates(command_exists("pwsh"), command_exists("powershell"));
                if hosts.is_empty() {
                    return Err("dpapi unavailable: neither pwsh nor powershell found".to_string());
                }
                let script = "$s=[Console]::In.ReadToEnd(); Add-Type -AssemblyName System.Security; \
                    $b=[Text.Encoding]::UTF8.GetBytes($s); \
                    $e=[Security.Cryptography.ProtectedData]::Protect($b,$null,[Security.Cryptography.DataProtectionScope]::CurrentUser); \
                    [IO.File]::WriteAllBytes($env:RUNOTION_DPAPI_PATH,$e)";
                let mut last_err = String::new();
                for host in hosts {
                    let mut child = match std::process::Command::new(host)
                        .args(["-NoProfile", "-NonInteractive", "-Command", script])
                        .env("RUNOTION_DPAPI_PATH", &path)
                        .stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::piped())
                        .spawn()
                    {
                        Ok(child) => child,
                        Err(e) => {
                            last_err = format!("dpapi spawn ({host}) failed: {e}");
                            continue;
                        }
                    };
                    match finish_child_with_input(&mut child, secret.as_bytes(), "dpapi") {
                        Ok((status, stderr)) if status.success() => return Ok(backend),
                        Ok((status, stderr)) => {
                            last_err = format!(
                                "dpapi ({host}) exited with {status}{}",
                                stderr_suffix(&stderr)
                            );
                        }
                        Err(e) => {
                            last_err = format!("dpapi ({host}): {e}");
                        }
                    }
                }
                Err(last_err)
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
                let hosts =
                    powershell_candidates(command_exists("pwsh"), command_exists("powershell"));
                if hosts.is_empty() {
                    return Err("dpapi unavailable: neither pwsh nor powershell found".to_string());
                }
                let script = "Add-Type -AssemblyName System.Security; \
                    $e=[IO.File]::ReadAllBytes($env:RUNOTION_DPAPI_PATH); \
                    $b=[Security.Cryptography.ProtectedData]::Unprotect($e,$null,[Security.Cryptography.DataProtectionScope]::CurrentUser); \
                    [Console]::Out.Write([Text.Encoding]::UTF8.GetString($b))";
                let mut last_err = String::new();
                for host in hosts {
                    let out = match std::process::Command::new(host)
                        .args(["-NoProfile", "-NonInteractive", "-Command", script])
                        .env("RUNOTION_DPAPI_PATH", &path)
                        .output()
                    {
                        Ok(out) => out,
                        Err(e) => {
                            last_err = format!("dpapi read ({host}) spawn failed: {e}");
                            continue;
                        }
                    };
                    if out.status.success() {
                        let s = String::from_utf8_lossy(&out.stdout).to_string();
                        return Ok((!s.is_empty()).then_some(s));
                    }
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    last_err = format!(
                        "dpapi read ({host}) exited with {}{}",
                        out.status,
                        stderr_suffix(&stderr)
                    );
                }
                Err(last_err)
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
                let out = std::process::Command::new("/usr/bin/security")
                    .args([
                        "delete-generic-password",
                        "-s",
                        KEYCHAIN_SERVICE,
                        "-a",
                        account,
                    ])
                    .output()
                    .map_err(|e| format!("security delete spawn failed: {e}"))?;
                if out.status.success() {
                    Ok(())
                } else {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    if is_delete_not_found(&stderr, out.status.code()) {
                        Ok(())
                    } else {
                        Err(format!(
                            "security delete failed: {}{}",
                            out.status,
                            stderr_suffix(&stderr)
                        ))
                    }
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                Ok(())
            }
        }
        KeychainBackendKind::LinuxSecretService => {
            #[cfg(target_os = "linux")]
            {
                let out = std::process::Command::new("secret-tool")
                    .args(["clear", "service", KEYCHAIN_SERVICE, "account", account])
                    .output()
                    .map_err(|e| format!("secret-tool clear spawn failed: {e}"))?;
                if out.status.success() {
                    Ok(())
                } else {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    if is_delete_not_found(&stderr, out.status.code()) {
                        Ok(())
                    } else {
                        Err(format!(
                            "secret-tool clear failed: {}{}",
                            out.status,
                            stderr_suffix(&stderr)
                        ))
                    }
                }
            }
            #[cfg(not(target_os = "linux"))]
            {
                Ok(())
            }
        }
        KeychainBackendKind::WindowsDpapi => {
            #[cfg(target_os = "windows")]
            {
                let path = dpapi_secret_path(account)?;
                match std::fs::remove_file(&path) {
                    Ok(()) => Ok(()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(e) => Err(format!("dpapi secret delete failed: {e}")),
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                Ok(())
            }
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
    let endpoint = route_key_endpoint(route);
    let mut error: Option<String> = None;
    let set_pref = |key: &str, value: &str, error: &mut Option<String>| {
        if let Err(e) = store.set_pref(key, value) {
            record_persist_error(error, format!("写入偏好 {key} 失败：{e}"));
        }
    };
    let mut outcome = match route.api_key.as_deref().filter(|k| !k.is_empty()) {
        Some(secret) => {
            let previous_secret = load_secret(KEYCHAIN_ACCOUNT_AI_API_KEY).ok().flatten();
            match store_secret(KEYCHAIN_ACCOUNT_AI_API_KEY, secret) {
                Ok(backend) => {
                    // 先写端点元数据并确认成功，失败则回滚密钥槽位，避免新密钥挂在旧端点名下被跨厂商读取
                    if let Err(e) = set_stored_key_endpoint(store, &endpoint) {
                        let rollback_err = match previous_secret {
                            Some(prev) => store_secret(KEYCHAIN_ACCOUNT_AI_API_KEY, &prev)
                                .err()
                                .map(|re| format!("恢复旧密钥失败：{re}")),
                            None => delete_secret(KEYCHAIN_ACCOUNT_AI_API_KEY)
                                .err()
                                .map(|de| format!("清除新密钥失败：{de}")),
                        };
                        if rollback_err.is_some() {
                            let _ = delete_secret(KEYCHAIN_ACCOUNT_AI_API_KEY);
                        }
                        let suffix = rollback_err
                            .map(|r| format!("；{r}"))
                            .unwrap_or_default();
                        record_persist_error(&mut error, format!("{e}{suffix}"));
                        KeychainPersistOutcome {
                            stored_in_keychain: false,
                            backend,
                            error: None,
                        }
                    } else {
                        sanitized.api_key = None;
                        match serde_json::to_string(&sanitized) {
                            Ok(json) => set_pref(PREF_AI_ROUTE, &json, &mut error),
                            Err(e) => {
                                record_persist_error(&mut error, format!("序列化模型路由失败：{e}"))
                            }
                        }
                        set_pref(PREF_AI_KEY_IN_KEYCHAIN, "true", &mut error);
                        KeychainPersistOutcome {
                            stored_in_keychain: true,
                            backend,
                            error: None,
                        }
                    }
                }
                Err(kc_err) => {
                    let backend_kind = active_backend_kind();
                    if backend_kind == KeychainBackendKind::Unavailable {
                        // 系统钥匙串确实不可用（例如无桌面环境的无头会话），安全回退本地 SQLite
                        match serde_json::to_string(route) {
                            Ok(json) => set_pref(PREF_AI_ROUTE, &json, &mut error),
                            Err(e) => {
                                record_persist_error(&mut error, format!("序列化模型路由失败：{e}"))
                            }
                        }
                        set_pref(PREF_AI_KEY_IN_KEYCHAIN, "false", &mut error);
                        KeychainPersistOutcome {
                            stored_in_keychain: false,
                            backend: KeychainBackendKind::Unavailable,
                            error: None,
                        }
                    } else {
                        // 钥匙串存在但写入失败（锁定 / 权限拒绝 / 子进程异常）：不静默降级为明文落盘
                        record_persist_error(
                            &mut error,
                            format!("写入系统钥匙串失败：{kc_err}"),
                        );
                        KeychainPersistOutcome {
                            stored_in_keychain: false,
                            backend: backend_kind,
                            error: None,
                        }
                    }
                }
            }
        }
        None => {
            // 若钥匙串中密钥属于其它端点（如切到 local-llm 或切换厂商），保留旧密钥而不误删；
            // 仅当用户在当前所属端点显式清空密钥时才删除
            let stored = stored_key_endpoint(store);
            let belongs_to_other = stored.as_ref().is_some_and(|s| s != &endpoint);
            if !belongs_to_other {
                if let Err(e) = delete_secret(KEYCHAIN_ACCOUNT_AI_API_KEY) {
                    record_persist_error(&mut error, e);
                }
                if let Err(e) = clear_stored_key_endpoint(store) {
                    record_persist_error(&mut error, e);
                }
            }
            match serde_json::to_string(&sanitized) {
                Ok(json) => set_pref(PREF_AI_ROUTE, &json, &mut error),
                Err(e) => record_persist_error(&mut error, format!("序列化模型路由失败：{e}")),
            }
            set_pref(PREF_AI_KEY_IN_KEYCHAIN, "false", &mut error);
            KeychainPersistOutcome {
                stored_in_keychain: false,
                backend: active_backend_kind(),
                error: None,
            }
        }
    };
    outcome.error = error;
    outcome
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
        // 旧版明文迁移：先写密钥与端点元数据成功后再清掉 SQLite 明文，避免元数据失败时丢密钥
        if store_secret(KEYCHAIN_ACCOUNT_AI_API_KEY, legacy_plain).is_ok() {
            if set_stored_key_endpoint(store, &route_key_endpoint(&route)).is_ok() {
                let mut stripped = route.clone();
                stripped.api_key = None;
                if let Ok(json) = serde_json::to_string(&stripped) {
                    let _ = store.set_pref(PREF_AI_ROUTE, &json);
                }
                let _ = store.set_pref(PREF_AI_KEY_IN_KEYCHAIN, "true");
                return Some((route, true));
            }
            // 端点元数据写入失败：保留明文路由以便下次启动重试迁移，不谎称已安全存储
            return Some((route, false));
        }
        return Some((route, false));
    }

    let endpoint = route_key_endpoint(&route);
    let stored = stored_key_endpoint(store);
    let secret = match &stored {
        Some(ep) if ep == &endpoint => load_secret(KEYCHAIN_ACCOUNT_AI_API_KEY).ok().flatten(),
        None if key_in_kc && !is_local_endpoint(&route.base_url) => {
            // 兼容旧版本没有端点元数据的钥匙串条目：仅对非本地端点回填并补记端点
            let secret = load_secret(KEYCHAIN_ACCOUNT_AI_API_KEY).ok().flatten();
            if secret.is_some() {
                let _ = set_stored_key_endpoint(store, &endpoint);
            }
            secret
        }
        _ => None,
    };
    if let Some(secret) = secret {
        route.api_key = Some(secret);
        return Some((route, true));
    }
    Some((route, false))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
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

        // 切到 local-llm：不误删属于云端端点的密钥
        let local = ModelRoute::local_default();
        let switched_local = persist_route_with_keychain(&store, &local);
        assert!(!switched_local.stored_in_keychain);
        assert_eq!(
            load_secret(KEYCHAIN_ACCOUNT_AI_API_KEY).unwrap().as_deref(),
            Some("sk-ant-secret-999")
        );
        // 重新加载 local 路由时不会把云端密钥附到本地路由
        let (reloaded_local, local_in_kc) = load_route_with_keychain(&store).unwrap();
        assert!(reloaded_local.api_key.is_none());
        assert!(!local_in_kc);

        // 仅在所属端点显式清空 Key 时才同步清除钥匙串条目
        let mut cleared_route = route.clone();
        cleared_route.api_key = None;
        let cleared = persist_route_with_keychain(&store, &cleared_route);
        assert!(!cleared.stored_in_keychain);
        assert_eq!(load_secret(KEYCHAIN_ACCOUNT_AI_API_KEY).unwrap(), None);
    }

    #[test]
    fn macos_security_args_never_contain_secret() {
        let secret = "sk-ant-very-secret-value";
        let args = macos_security_add_args(KEYCHAIN_ACCOUNT_AI_API_KEY);
        assert!(args.iter().all(|a| a != "-w" && !a.contains(secret)));
        assert!(args.iter().any(|a| a == KEYCHAIN_SERVICE));
        assert!(args.iter().any(|a| a == KEYCHAIN_ACCOUNT_AI_API_KEY));
        let payload = macos_security_prompt_payload(secret);
        assert_eq!(payload, format!("{secret}\n{secret}\n"));
        assert!(is_local_endpoint("http://127.0.0.1:11434/v1"));
        assert!(is_local_endpoint("http://localhost:11434/v1/"));
        assert!(is_local_endpoint("  http://192.168.1.10:11434/v1  "));
        assert!(is_local_endpoint("http://[::1]:11434/v1"));
        assert!(!is_local_endpoint("http://localhost-proxy.example.com/v1"));
        assert!(!is_local_endpoint("https://localhost.example.com/v1?x=127.0.0.1"));
        assert!(!is_local_endpoint("https://api.openai.com/v1"));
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

    #[test]
    fn keychain_helpers_detect_missing_entries_and_powershell_order() {
        assert_eq!(
            powershell_candidates(true, true),
            vec!["pwsh", "powershell"]
        );
        assert_eq!(powershell_candidates(true, false), vec!["pwsh"]);
        assert!(powershell_candidates(false, false).is_empty());
        assert!(is_delete_not_found("", Some(44)));
        assert!(is_delete_not_found("The specified item could not be found", None));
        assert!(!is_delete_not_found("permission denied", Some(1)));
    }
}
