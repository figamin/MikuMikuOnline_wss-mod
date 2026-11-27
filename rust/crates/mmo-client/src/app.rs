use crate::account::AccountState;
use crate::audio::AudioManager;
use crate::config::{ClientConfig, LangTable};
use crate::embedded::FONT_UMEPLUS;
use crate::net::CommandManager;
use crate::plugins::{PluginAction, PluginManager};
use crate::renderer::MmoRenderer;
use crate::ui::{step_and_draw_ui, AppUiState, SceneId};
use crate::world::{InputState, RemotePlayer, WorldState};
use egui::{FontData, FontDefinitions, FontFamily};
use mmo_protocol::{AccountProperty, Packet};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

#[cfg(not(target_arch = "wasm32"))]
type InstantType = std::time::Instant;
#[cfg(target_arch = "wasm32")]
type InstantType = f64;

fn now_ts() -> InstantType {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::Instant::now()
    }
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|w| w.performance())
            .map(|p| p.now())
            .unwrap_or(0.0)
    }
}

fn elapsed_secs(prev: &InstantType, cur: &InstantType) -> f32 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        cur.duration_since(*prev).as_secs_f32()
    }
    #[cfg(target_arch = "wasm32")]
    {
        ((*cur - *prev) / 1000.0).max(0.001) as f32
    }
}

pub struct GameState {
    pub window: Arc<Window>,
    pub renderer: MmoRenderer,
    pub egui_ctx: egui::Context,
    pub egui_state: egui_winit::State,
    pub cfg: ClientConfig,
    pub lang: LangTable,
    pub account: AccountState,
    pub cmd_mgr: CommandManager,
    pub world: WorldState,
    pub audio: AudioManager,
    pub plugins: PluginManager,
    pub ui_state: AppUiState,
    pub input: InputState,
    pub last_frame: InstantType,
    pub mouse_left_down: bool,
    pub mouse_right_down: bool,
    pub last_cursor: Option<(f32, f32)>,
    pub screenshot_counter: u32,
}

impl GameState {
    pub async fn init(window: Arc<Window>) -> anyhow::Result<Self> {
        let cfg = ClientConfig::load();
        let lang = LangTable::load(&cfg.language);
        let account = AccountState::load();
        let size = window.inner_size();
        let renderer = MmoRenderer::new(window.clone(), size.width, size.height).await?;

        let egui_ctx = egui::Context::default();
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert(
            "umeplus".to_owned(),
            Arc::new(FontData::from_static(FONT_UMEPLUS)),
        );
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "umeplus".to_owned());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "umeplus".to_owned());
        egui_ctx.set_fonts(fonts);

        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );

        Ok(Self {
            window,
            renderer,
            egui_ctx,
            egui_state,
            cfg,
            lang,
            account,
            cmd_mgr: CommandManager::default(),
            world: WorldState::new(),
            audio: AudioManager::new(),
            plugins: PluginManager::new(),
            ui_state: AppUiState::default(),
            input: InputState::default(),
            last_frame: now_ts(),
            mouse_left_down: false,
            mouse_right_down: false,
            last_cursor: None,
            screenshot_counter: 0,
        })
    }

    pub fn step_and_render(&mut self) {
        let cur = now_ts();
        let dt_sec = elapsed_secs(&self.last_frame, &cur).clamp(0.001, 0.05);
        self.last_frame = cur;

        // Drain browser drag-and-drop files
        #[cfg(target_arch = "wasm32")]
        for (fname, bytes) in crate::drain_web_dropped_files() {
            if let Some(mname) = self.world.load_dropped_model_bytes(&fname, &bytes) {
                self.account.model_name = mname.clone();
                self.cmd_mgr.send(Packet::ServerUpdateAccountProperty {
                    property: AccountProperty::ModelName,
                    value: mname.into_bytes(),
                });
                self.ui_state.status_toast = Some((format!("Loaded {}", fname), 3.0));
            }
        }

        // Poll network commands
        let packets = self.cmd_mgr.poll_packets();
        for pkt in packets {
            match pkt {
                Packet::ClientStartEncryptedSession => {
                    let init_data = self.account.serialized_init_data();
                    if !init_data.is_empty() {
                        self.cmd_mgr
                            .send(Packet::ServerReceiveAccountInitializeData { data: init_data });
                    }
                }
                Packet::ClientReceiveAccountRevisionUpdateNotify { user_id, revision } => {
                    let cur_rev = self
                        .world
                        .players
                        .get(&user_id)
                        .map(|p| p.revision)
                        .unwrap_or(0);
                    if revision > cur_rev {
                        self.cmd_mgr
                            .send(Packet::ServerRequestedAccountRevisionPatch {
                                user_id,
                                client_revision: cur_rev,
                            });
                    }
                }
                Packet::ClientReceiveAccountRevisionPatch { patch } => {
                    self.world
                        .apply_revision_patch(&patch, self.cmd_mgr.user_id, &mut self.plugins);
                }
                Packet::ClientUpdatePlayerPosition { user_id, pos } => {
                    let target = glam::Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32);
                    let rem = self.world.remotes.entry(user_id).or_insert_with(|| {
                        RemotePlayer::new(user_id, target, 1.58)
                    });
                    rem.target_pos = target;
                    rem.target_theta = pos.theta;
                    rem.target_vy = pos.vy;
                }
                Packet::ClientReceivePingList { entries } => {
                    for p in self.world.players.values_mut() {
                        p.ping = -1;
                    }
                    for (uid, ping) in entries {
                        if let Some(p) = self.world.players.get_mut(&uid) {
                            p.ping = ping as i32;
                        }
                    }
                }
                Packet::ClientReceiveJSON {
                    info_json,
                    msg_json,
                } => {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&msg_json) {
                        if val.get("type").and_then(|v| v.as_str()) == Some("motion") {
                            if let (Ok(info), Some(mname)) = (
                                serde_json::from_str::<serde_json::Value>(&info_json),
                                val.get("data").and_then(|v| v.as_str()),
                            ) {
                                let uid: u32 = info
                                    .get("id")
                                    .and_then(|v| v.as_str().and_then(|s| s.parse().ok()))
                                    .unwrap_or(0);
                                if uid != self.cmd_mgr.user_id {
                                    if let Some(rem) = self.world.remotes.get_mut(&uid) {
                                        rem.motion_player.play(mname, false, 200, false);
                                    }
                                }
                            }
                            continue;
                        }
                    }
                    let pmap = self.world.player_name_trip_map();
                    self.plugins.on_receive_json(&info_json, &msg_json, &pmap);
                }
                _ => {}
            }
        }

        // Execute pending plugin actions
        let actions: Vec<PluginAction> = self.plugins.pending_actions.drain(..).collect();
        for act in actions {
            match act {
                PluginAction::SendJson(j) => {
                    if self.ui_state.offline_mode {
                        let pmap = self.world.player_name_trip_map();
                        let info = format!("{{\"id\":\"{}\"}}", self.cmd_mgr.user_id);
                        self.plugins.on_receive_json(&info, &j, &pmap);
                    } else {
                        self.cmd_mgr.send_json(&j);
                    }
                }
                PluginAction::UpdateName(n) => {
                    self.account.name = n.clone();
                    self.account.save();
                    if let Some(me) = self.world.players.get_mut(&self.cmd_mgr.user_id) {
                        me.name = n.clone();
                    }
                    self.cmd_mgr.send(Packet::ServerUpdateAccountProperty {
                        property: AccountProperty::Name,
                        value: n.into_bytes(),
                    });
                }
                PluginAction::UpdateTrip(t) => {
                    self.account.trip_passwd = t.clone();
                    self.account.save();
                    self.cmd_mgr.send(Packet::ServerUpdateAccountProperty {
                        property: AccountProperty::Trip,
                        value: t.into_bytes(),
                    });
                }
                PluginAction::UpdateModelName(m) => {
                    self.account.model_name = m.clone();
                    self.account.save();
                    self.world.set_local_character_model(&m);
                    self.cmd_mgr.send(Packet::ServerUpdateAccountProperty {
                        property: AccountProperty::ModelName,
                        value: m.into_bytes(),
                    });
                }
                PluginAction::EscapePlayer => {
                    self.world
                        .local
                        .rescue_position(&self.world.start_points, &self.world.collider);
                }
                PluginAction::ReloadAssets => {
                    self.world.scan_models();
                    self.audio.init();
                    self.plugins
                        .sync_catalog_to_js(&self.world.catalog, &self.audio.music_names());
                }
                PluginAction::PlayMotion { name, is_loop } => {
                    self.world.local.play_motion(&name, is_loop);
                }
                PluginAction::StopMotion => {
                    self.world.local.motion_player.stop();
                }
                PluginAction::PlayBgm { name, crossfade } => {
                    self.audio.play_bgm(&name, crossfade);
                }
                PluginAction::PlayMe(name) => {
                    self.audio.play_me(&name);
                }
                PluginAction::StopBgm { fadeout } => {
                    self.audio.stop(fadeout);
                }
                PluginAction::ShowBalloon { user_id, text } => {
                    self.plugins.balloons.insert(
                        user_id,
                        crate::plugins::BalloonState {
                            text,
                            remaining_sec: 40.0,
                        },
                    );
                }
            }
        }

        // Update 3D world when active
        let render_world = self.ui_state.scene == SceneId::MainLoop;
        if render_world {
            let mut active_input = self.input.clone();
            if self.egui_ctx.wants_keyboard_input() {
                active_input = InputState::default();
            }
            self.world.update(
                dt_sec,
                &active_input,
                &self.cfg,
                &mut self.cmd_mgr,
                &mut self.plugins,
            );
            self.input.numpad_motion = None;
        }
        self.audio.update(dt_sec);

        // Build UI
        let raw_input = self.egui_state.take_egui_input(&self.window);
        let mut request_screenshot = false;
        let full_output = self.egui_ctx.run(raw_input, |ctx| {
            step_and_draw_ui(
                ctx,
                dt_sec,
                &mut self.ui_state,
                &mut self.cfg,
                &self.lang,
                &mut self.account,
                &mut self.cmd_mgr,
                &mut self.world,
                &mut self.audio,
                &mut self.plugins,
                &mut request_screenshot,
            );
        });
        self.egui_state
            .handle_platform_output(&self.window, full_output.platform_output.clone());

        let ss_path = if request_screenshot {
            let _ = std::fs::create_dir_all("./screenshot");
            let mut n = self.screenshot_counter;
            let p = loop {
                let candidate = format!("./screenshot/ss{:03}.png", n);
                if !std::path::Path::new(&candidate).exists() {
                    break candidate;
                }
                n += 1;
            };
            self.screenshot_counter = n + 1;
            self.ui_state.status_toast = Some((format!("Screenshot saved: {}", p), 3.0));
            Some(p)
        } else {
            None
        };

        let my_ch = self
            .world
            .players
            .get(&self.cmd_mgr.user_id)
            .map(|p| p.channel)
            .unwrap_or(self.ui_state.target_channel);
        let warp_positions: Vec<[f32; 3]> = self
            .cmd_mgr
            .channels
            .get(&my_ch)
            .map(|c| c.warp_points.iter().map(|w| w.position).collect())
            .unwrap_or_default();

        let _ = self.renderer.render_frame(
            render_world,
            &self.world,
            &warp_positions,
            self.cmd_mgr.user_id,
            my_ch,
            self.cfg.edge_size,
            &self.egui_ctx,
            full_output,
            ss_path.as_deref(),
        );
    }
}

pub struct MmoApp {
    pub state: Rc<RefCell<Option<GameState>>>,
    pub initializing: Rc<RefCell<bool>>,
}

impl Default for MmoApp {
    fn default() -> Self {
        Self {
            state: Rc::new(RefCell::new(None)),
            initializing: Rc::new(RefCell::new(false)),
        }
    }
}

impl ApplicationHandler for MmoApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.borrow().is_some() || *self.initializing.borrow() {
            return;
        }
        *self.initializing.borrow_mut() = true;

        #[allow(unused_mut)]
        let mut attrs = Window::default_attributes()
            .with_title("MMO 39chan Fork 0.4.3 (Rust)")
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0));

        #[cfg(target_arch = "wasm32")]
        {
            use winit::platform::web::WindowAttributesExtWebSys;
            let canvas = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id("mmo-canvas"))
                .and_then(|el| wasm_bindgen::JsCast::dyn_into::<web_sys::HtmlCanvasElement>(el).ok());
            if let Some(c) = canvas {
                attrs = attrs.with_canvas(Some(c));
            }
        }

        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));

        #[cfg(not(target_arch = "wasm32"))]
        {
            let gs = pollster::block_on(GameState::init(window)).expect("init GameState");
            *self.state.borrow_mut() = Some(gs);
            *self.initializing.borrow_mut() = false;
        }

        #[cfg(target_arch = "wasm32")]
        {
            let state_rc = self.state.clone();
            let init_rc = self.initializing.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match GameState::init(window).await {
                    Ok(gs) => {
                        *state_rc.borrow_mut() = Some(gs);
                    }
                    Err(e) => {
                        tracing::error!("Failed to init WebGPU/WebGL2 client: {}", e);
                    }
                }
                *init_rc.borrow_mut() = false;
            });
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let mut borrow = self.state.borrow_mut();
        let Some(gs) = borrow.as_mut() else {
            return;
        };

        let egui_consumed = gs.egui_state.on_window_event(&gs.window, &event).consumed;

        match event {
            WindowEvent::CloseRequested => {
                gs.cfg.save();
                gs.account.save();
                gs.cmd_mgr.disconnect();
                event_loop.exit();
            }
            WindowEvent::Resized(new_size) => {
                gs.renderer.resize(new_size.width, new_size.height);
            }
            WindowEvent::DroppedFile(path) => {
                #[cfg(not(target_arch = "wasm32"))]
                if let Ok(bytes) = std::fs::read(&path) {
                    let fname = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("dropped.pmx");
                    if let Some(mname) = gs.world.load_dropped_model_bytes(fname, &bytes) {
                        gs.account.model_name = mname.clone();
                        gs.cmd_mgr.send(Packet::ServerUpdateAccountProperty {
                            property: AccountProperty::ModelName,
                            value: mname.into_bytes(),
                        });
                        gs.ui_state.status_toast = Some((format!("Loaded {}", fname), 3.0));
                    }
                }
                let _ = path;
            }
            WindowEvent::MouseInput { state, button, .. } if !egui_consumed => {
                let down = state == ElementState::Pressed;
                match button {
                    MouseButton::Left => {
                        gs.mouse_left_down = down;
                        gs.world.local.camera_linked_roty = down;
                        if down {
                            gs.world.camera.manual_control = true;
                        }
                    }
                    MouseButton::Right => {
                        gs.mouse_right_down = down;
                        if down {
                            gs.world.camera.manual_control = true;
                        }
                    }
                    _ => {}
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let cur = (position.x as f32, position.y as f32);
                if !egui_consumed && (gs.mouse_left_down || gs.mouse_right_down) {
                    if let Some(prev) = gs.last_cursor {
                        let dx = cur.0 - prev.0;
                        let dy = cur.1 - prev.1;
                        let speed = if gs.world.local.acc.y != 0.0 { 0.003 } else { 0.005 };
                        gs.world.camera.theta += dx * speed;
                        gs.world.camera.phi = (gs.world.camera.phi + dy * speed).clamp(
                            (-39.9f32).to_radians(),
                            219.0f32.to_radians(),
                        );
                    }
                }
                gs.last_cursor = Some(cur);
            }
            WindowEvent::MouseWheel { delta, .. } if !egui_consumed => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y / 40.0) as f32,
                };
                if lines > 0.0 {
                    if gs.world.camera.radius > 2.0 {
                        gs.world.camera.radius = (gs.world.camera.radius - 0.5).max(2.0);
                    } else if gs.world.camera.fov_deg > 10.0 {
                        gs.world.camera.fov_deg = (gs.world.camera.fov_deg - 1.0).max(10.0);
                    }
                } else if lines < 0.0 {
                    if gs.world.camera.fov_deg < 60.0 {
                        gs.world.camera.fov_deg = (gs.world.camera.fov_deg + 1.0).min(60.0);
                    } else if gs.world.camera.radius < 40.0 {
                        gs.world.camera.radius = (gs.world.camera.radius + 0.5).min(40.0);
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let down = event.state == ElementState::Pressed;
                if let PhysicalKey::Code(code) = event.physical_key {
                    match code {
                        KeyCode::KeyW => gs.input.forward = down,
                        KeyCode::KeyS => gs.input.backward = down,
                        KeyCode::KeyA => gs.input.turn_left = down,
                        KeyCode::KeyD => gs.input.turn_right = down,
                        KeyCode::Space => gs.input.jump = down,
                        KeyCode::ShiftLeft | KeyCode::ShiftRight => {
                            gs.input.walk_held = down;
                            if down && !event.repeat {
                                gs.input.walk_toggled = !gs.input.walk_toggled;
                            }
                        }
                        KeyCode::Numpad0 if down => gs.input.numpad_motion = Some("0".into()),
                        KeyCode::Numpad1 if down => gs.input.numpad_motion = Some("1".into()),
                        KeyCode::Numpad2 if down => gs.input.numpad_motion = Some("2".into()),
                        KeyCode::Numpad3 if down => gs.input.numpad_motion = Some("3".into()),
                        KeyCode::Numpad4 if down => gs.input.numpad_motion = Some("4".into()),
                        KeyCode::Numpad5 if down => gs.input.numpad_motion = Some("5".into()),
                        KeyCode::Numpad6 if down => gs.input.numpad_motion = Some("6".into()),
                        KeyCode::Numpad7 if down => gs.input.numpad_motion = Some("7".into()),
                        KeyCode::Numpad8 if down => gs.input.numpad_motion = Some("8".into()),
                        KeyCode::Numpad9 if down => gs.input.numpad_motion = Some("9".into()),
                        _ => {}
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                gs.step_and_render();
                gs.window.request_redraw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(gs) = self.state.borrow().as_ref() {
            gs.window.request_redraw();
        }
    }
}
