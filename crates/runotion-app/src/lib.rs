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

#[cfg(target_os = "android")]
pub fn start_android() {
    let app = rune::App::new(build_app_spec());
    let handle = app.handle();
    app.init(move || {
        let mut st = initial_state_from_env();
        st.ai.attach_handle(handle.clone());
        st
    })
    .run();
}

#[cfg(target_os = "android")]
rune::android_main!(start_android);

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod app_tests;
