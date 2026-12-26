#![forbid(unsafe_code)]

use rune::App;
use runotion_app::build_app_spec;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
use std::sync::Arc;

fn main() {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    let _ = rune::set_app_icon(include_bytes!("../assets/AppIcon-1024.png").as_slice());

    let app = App::new(build_app_spec());
    let handle = app.handle();
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    let mcp_holder: Arc<std::sync::Mutex<Option<runotion_app::mcp_server::McpServer>>> =
        Arc::new(std::sync::Mutex::new(None));
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    let mcp_holder_init = Arc::clone(&mcp_holder);

    app.init(move || {
        let mut st = runotion_app::initial_state_from_env();
        // 注入 AppHandle：AI 与后台同步转入后台线程，事件逐条回灌 UI
        st.ai.attach_handle(handle.clone());

        // 桌面端自动开放本地 MCP HTTP/JSON-RPC 端口（默认 http://127.0.0.1:8789/mcp）
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let refresh_handle = handle.clone();
            let on_write: runotion_app::mcp_server::OnWriteCallback = Arc::new(move || {
                refresh_handle.update(|s: &mut runotion_app::state::AppState, _tx| {
                    s.refresh_from_store();
                });
            });
            if let Some(server) = runotion_app::mcp_server::spawn_default_from_env(
                Arc::clone(&st.store),
                Some(on_write),
            ) {
                st.mcp_endpoint = Some(server.endpoint.clone());
                if let Ok(mut guard) = mcp_holder_init.lock() {
                    *guard = Some(server);
                }
            }
        }
        st
    })
    .run();
}
