#![forbid(unsafe_code)]

use rune::App;
use runotion_app::{build_app_spec, init_state};

fn main() {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    let _ = rune::set_app_icon(include_bytes!("../assets/AppIcon-1024.png").as_slice());

    let app = App::new(build_app_spec());
    let handle = app.handle();
    app.init(move || init_state(handle.clone())).run();
}
