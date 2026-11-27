pub mod account;
pub mod app;
pub mod audio;
pub mod config;
pub mod embedded;
pub mod net;
pub mod plugins;
pub mod renderer;
pub mod ui;
pub mod world;

use app::MmoApp;
use winit::event_loop::EventLoop;

pub fn run_native() -> anyhow::Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        tracing_subscriber::fmt()
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
            )
            .init();
    }

    let event_loop = EventLoop::new()?;
    let mut app = MmoApp::default();
    event_loop.run_app(&mut app)?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static WEB_DROPPED_FILES: std::cell::RefCell<Vec<(String, Vec<u8>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(target_arch = "wasm32")]
pub fn drain_web_dropped_files() -> Vec<(String, Vec<u8>)> {
    WEB_DROPPED_FILES.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn push_dropped_file(name: String, bytes: Vec<u8>) {
    WEB_DROPPED_FILES.with(|q| q.borrow_mut().push((name, bytes)));
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn run_web() {
    console_error_panic_hook::set_once();
    let _ = console_log::init_with_level(log::Level::Info);

    let event_loop = EventLoop::new().expect("EventLoop");
    use winit::platform::web::EventLoopExtWebSys;
    let app = MmoApp::default();
    event_loop.spawn_app(app);
}
