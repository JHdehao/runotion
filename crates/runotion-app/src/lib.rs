//! Runotion 全端 Rune 客户端库（桌面与 iOS / Android 同源）

pub mod ai_bridge;
pub mod i18n;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub mod mcp_server;
pub mod state;
pub mod theme;
pub mod view;
pub mod viewport;

use crate::state::AppState;
use rune::AppSpec;

mod bootstrap;
pub use bootstrap::{default_db_path, initial_state_from_env, resolve_standard_data_dir};

pub fn build_app_spec() -> AppSpec<AppState> {
    AppSpec::new(
        "Runotion",
        (1280.0, 860.0),
        initial_state_from_env,
        view::root_view,
    )
}

/// 桌面端进程级 MCP 服务持有者：重复初始化时先 shutdown 旧实例，避免固定端口冲突
#[cfg(not(any(target_os = "ios", target_os = "android")))]
static MCP_HOLDER: std::sync::Mutex<Option<mcp_server::McpServer>> =
    std::sync::Mutex::new(None);

/// 统一的应用状态初始化入口（桌面 main 与 Android start_android 共用）：
/// 注入 `AppHandle` 让 AI/同步/导出任务转入后台线程，桌面端额外拉起本地 MCP 服务。
/// `AppSpec` 的 `fn() -> S` 初始化器无法取得 `AppHandle`，因此正式入口必须在 `app.init` 中调用本函数。
pub fn init_state(handle: rune::AppHandle<AppState>) -> AppState {
    let mut st = initial_state_from_env();
    st.ai.attach_handle(handle.clone());

    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        let refresh_handle = handle.clone();
        let pending = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let pending_cb = std::sync::Arc::clone(&pending);
        let on_write: mcp_server::OnWriteCallback = std::sync::Arc::new(move || {
            // 合并突发 MCP 写入：已有待处理的 UI 刷新时不重复排队
            if pending_cb.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            let refresh_handle = refresh_handle.clone();
            let pending_reset = std::sync::Arc::clone(&pending_cb);
            refresh_handle.update(move |s: &mut AppState, _tx| {
                pending_reset.store(false, std::sync::atomic::Ordering::SeqCst);
                s.refresh_after_external_write();
            });
        });
        let mut guard = match MCP_HOLDER.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(existing) = guard.take() {
            existing.shutdown();
        }
        if let Some(server) = mcp_server::spawn_default_from_env(
            std::sync::Arc::clone(&st.store),
            Some(on_write),
        ) {
            st.mcp_endpoint = Some(server.endpoint.clone());
            *guard = Some(server);
        }
    }

    st
}

#[cfg(target_os = "android")]
pub fn start_android() {
    let app = rune::App::new(build_app_spec());
    let handle = app.handle();
    app.init(move || init_state(handle.clone())).run();
}

#[cfg(target_os = "android")]
rune::android_main!(start_android);

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod app_tests;
