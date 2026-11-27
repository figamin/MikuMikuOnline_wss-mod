use crate::account::AccountState;
use crate::audio::AudioManager;
use crate::config::{ClientConfig, LangTable};
use crate::embedded::{LOADING_PNG, LOGO_PNG};
use crate::net::{CommandManager, NetStatus};
use crate::plugins::{PluginAction, PluginManager};
use crate::world::WorldState;
use egui::{Color32, Pos2, Rect, RichText, TextureHandle, Vec2};
use mmo_protocol::{AccountProperty, Packet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneId {
    Init,
    Title,
    Connect,
    ChannelChange,
    MainLoop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayMenu {
    None,
    Option,
    Dashboard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionTab {
    Status,
    Display,
    Video,
    Input,
}

pub struct UiTextures {
    pub logo: Option<TextureHandle>,
    pub loading_frames: Vec<TextureHandle>,
}

impl UiTextures {
    pub fn ensure_loaded(&mut self, ctx: &egui::Context) {
        if self.logo.is_none() {
            if let Ok(img) = image::load_from_memory(LOGO_PNG) {
                let rgba = img.to_rgba8();
                let color_img = egui::ColorImage::from_rgba_unmultiplied(
                    [rgba.width() as usize, rgba.height() as usize],
                    rgba.as_raw(),
                );
                self.logo = Some(ctx.load_texture("mmologo", color_img, egui::TextureOptions::LINEAR));
            }
        }
        if self.loading_frames.is_empty() {
            if let Ok(img) = image::load_from_memory(LOADING_PNG) {
                let rgba = img.to_rgba8();
                let fw = rgba.width();
                let fh = (rgba.height() / 5).max(1);
                for i in 0..5 {
                    let sub = image::imageops::crop_imm(&rgba, 0, i * fh, fw, fh).to_image();
                    let ci = egui::ColorImage::from_rgba_unmultiplied(
                        [fw as usize, fh as usize],
                        sub.as_raw(),
                    );
                    self.loading_frames.push(ctx.load_texture(
                        format!("loading_{}", i),
                        ci,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
        }
    }
}

pub struct AppUiState {
    pub scene: SceneId,
    pub overlay: OverlayMenu,
    pub option_tab: OptionTab,
    pub init_step: usize,
    pub init_ticks: u32,
    pub about_open: bool,
    pub connect_elapsed_sec: f32,
    pub connect_timed_out: bool,
    pub target_channel: u8,
    pub target_init_pos: Option<[f32; 3]>,
    pub show_player_list: bool,
    pub status_toast: Option<(String, f32)>,
    pub textures: UiTextures,
    pub offline_mode: bool,
}

impl Default for AppUiState {
    fn default() -> Self {
        Self {
            scene: SceneId::Init,
            overlay: OverlayMenu::None,
            option_tab: OptionTab::Status,
            init_step: 0,
            init_ticks: 0,
            about_open: false,
            connect_elapsed_sec: 0.0,
            connect_timed_out: false,
            target_channel: 0,
            target_init_pos: None,
            show_player_list: false,
            status_toast: None,
            textures: UiTextures {
                logo: None,
                loading_frames: Vec::new(),
            },
            offline_mode: false,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn step_and_draw_ui(
    ctx: &egui::Context,
    dt_sec: f32,
    ui_state: &mut AppUiState,
    cfg: &mut ClientConfig,
    lang: &LangTable,
    account: &mut AccountState,
    cmd_mgr: &mut CommandManager,
    world: &mut WorldState,
    audio: &mut AudioManager,
    plugins: &mut PluginManager,
    request_screenshot: &mut bool,
) {
    ui_state.textures.ensure_loaded(ctx);
    if let Some((_, ttl)) = &mut ui_state.status_toast {
        *ttl -= dt_sec;
        if *ttl <= 0.0 {
            ui_state.status_toast = None;
        }
    }

    match ui_state.scene {
        SceneId::Init => draw_init_scene(ctx, ui_state, world, audio, plugins),
        SceneId::Title => draw_title_scene(ctx, ui_state, cfg, account, cmd_mgr, world),
        SceneId::Connect => draw_connect_scene(ctx, dt_sec, ui_state, cfg, lang, account, cmd_mgr),
        SceneId::ChannelChange => {
            perform_channel_change(ui_state, account, cmd_mgr, world);
        }
        SceneId::MainLoop => {
            draw_mainloop_hud(
                ctx,
                ui_state,
                cfg,
                lang,
                account,
                cmd_mgr,
                world,
                audio,
                plugins,
                request_screenshot,
            );
        }
    }

    if let Some((msg, _)) = &ui_state.status_toast {
        egui::Area::new(egui::Id::new("toast"))
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -48.0])
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(RichText::new(msg).color(Color32::from_rgb(157, 212, 187)));
                });
            });
    }
}

fn draw_init_scene(
    ctx: &egui::Context,
    ui_state: &mut AppUiState,
    world: &mut WorldState,
    audio: &mut AudioManager,
    plugins: &mut PluginManager,
) {
    ui_state.init_ticks += 1;
    match ui_state.init_step {
        0 => ui_state.init_step = 1,
        1 => {
            world.scan_models();
            ui_state.init_step = 2;
        }
        2 => {
            audio.init();
            ui_state.init_step = 3;
        }
        3 => {
            plugins.sync_catalog_to_js(&world.catalog, &audio.music_names());
            ui_state.init_step = 4;
        }
        4 => {
            ui_state.init_step = 5;
        }
        _ => {
            if ui_state.init_ticks > 20 {
                ui_state.scene = SceneId::Title;
            }
        }
    }

    let step_labels = [
        "Starting...",
        "Loading models...",
        "Initializing audio...",
        "Loading account...",
        "Loading plugins...",
        "Building title screen...",
    ];

    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(Color32::BLACK))
        .show(ctx, |ui| {
            let rect = ui.max_rect();
            let bar_w = rect.width() * 0.5;
            let bar_h = 14.0;
            let bar_x = rect.center().x - bar_w * 0.5;
            let bar_y = rect.center().y + 20.0;

            if !ui_state.textures.loading_frames.is_empty() && ui_state.init_step < 5 {
                let idx = ((ui_state.init_ticks / 12) as usize) % ui_state.textures.loading_frames.len();
                let tex = &ui_state.textures.loading_frames[idx];
                let sz = tex.size_vec2();
                let pos = Pos2::new(rect.center().x - sz.x * 0.5, rect.center().y - sz.y * 0.5 - 40.0);
                ui.put(Rect::from_min_size(pos, sz), egui::Image::new(tex));
            }

            let painter = ui.painter();
            let bar_rect = Rect::from_min_size(Pos2::new(bar_x, bar_y), Vec2::new(bar_w, bar_h));
            painter.rect_stroke(bar_rect.expand(1.0), 0.0, (1.0, Color32::WHITE), egui::StrokeKind::Outside);
            let prog = (ui_state.init_step as f32 / 5.0).clamp(0.0, 1.0);
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(bar_x, bar_y), Vec2::new(bar_w * prog, bar_h)),
                0.0,
                Color32::from_rgb(157, 212, 187),
            );

            for i in 0..ui_state.init_step.min(5) {
                let y = bar_y - 18.0 * ((ui_state.init_step - i + 1) as f32);
                painter.text(
                    Pos2::new(bar_x, y),
                    egui::Align2::LEFT_TOP,
                    step_labels[i],
                    egui::FontId::proportional(14.0),
                    Color32::GRAY,
                );
            }
            let cur_lbl = step_labels[ui_state.init_step.min(5)];
            painter.text(
                Pos2::new(bar_x, bar_y - 18.0),
                egui::Align2::LEFT_TOP,
                cur_lbl,
                egui::FontId::proportional(14.0),
                Color32::WHITE,
            );
        });
}

fn draw_title_scene(
    ctx: &egui::Context,
    ui_state: &mut AppUiState,
    cfg: &ClientConfig,
    account: &mut AccountState,
    cmd_mgr: &mut CommandManager,
    world: &mut WorldState,
) {
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(Color32::from_rgb(12, 12, 12)))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                if ui.button("About").clicked() {
                    ui_state.about_open = true;
                }
            });

            ui.vertical_centered(|ui| {
                ui.add_space(28.0);
                if let Some(logo) = &ui_state.textures.logo {
                    let sz = logo.size_vec2();
                    let max_w = (ui.available_width() * 0.6).min(sz.x);
                    let scale = max_w / sz.x.max(1.0);
                    ui.add(egui::Image::new(logo).fit_to_exact_size(sz * scale));
                } else {
                    ui.heading(RichText::new("MikuMikuOnline").size(36.0).color(Color32::WHITE));
                }

                ui.add_space(36.0);
                ui.horizontal(|ui| {
                    let total_w = 340.0;
                    ui.add_space((ui.available_width() - total_w).max(0.0) * 0.5);
                    ui.label(RichText::new("Server:").color(Color32::WHITE));
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut account.host)
                            .desired_width(220.0),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        start_connect(ui_state, cfg, account, cmd_mgr);
                    }
                });

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let total_w = 270.0;
                    ui.add_space((ui.available_width() - total_w).max(0.0) * 0.5);
                    if ui
                        .add_sized([110.0, 32.0], egui::Button::new("Login"))
                        .clicked()
                    {
                        start_connect(ui_state, cfg, account, cmd_mgr);
                    }
                    ui.add_space(12.0);
                    if ui
                        .add_sized([148.0, 32.0], egui::Button::new("Local Sandbox"))
                        .clicked()
                    {
                        ui_state.offline_mode = true;
                        cmd_mgr.reset_offline_sandbox("stage:ケロリン町");
                        ui_state.target_channel = 0;
                        ui_state.target_init_pos = None;
                        ui_state.scene = SceneId::ChannelChange;
                        // Ensure local player exists in players map for radar/nametag
                        world.players.insert(
                            1,
                            crate::world::PlayerRecord {
                                id: 1,
                                name: account.name.clone(),
                                trip: String::new(),
                                model_name: account.model_name.clone(),
                                login: true,
                                channel: 0,
                                revision: 1,
                                ping: 0,
                                pos: world.local.pos,
                                roty: world.local.roty,
                            },
                        );
                    }
                });

                ui.add_space(12.0);
                ui.label(
                    RichText::new("Tip: Drag & drop .pmx / .pmd / .vmd files into the window anytime!")
                        .small()
                        .color(Color32::GRAY),
                );
            });
        });

    if ui_state.about_open {
        egui::Window::new("About MMO 39chan Fork")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("MMO 39chan Fork 0.4.3 — Cross-Platform Rust Port");
                ui.label("Original MikuMikuOnline by ange;art, wss-mod by washishi, 39chan Fork by figamin.");
                ui.label("Targets: Windows, macOS, Linux (wgpu) + WebAssembly (WebGPU / WebGL2).");
                ui.add_space(8.0);
                if ui.button("Close").clicked() {
                    ui_state.about_open = false;
                }
            });
    }
}

fn start_connect(
    ui_state: &mut AppUiState,
    cfg: &ClientConfig,
    account: &mut AccountState,
    cmd_mgr: &mut CommandManager,
) {
    ui_state.offline_mode = false;
    account.save();
    ui_state.connect_elapsed_sec = 0.0;
    ui_state.connect_timed_out = false;
    cmd_mgr.connect(
        &account.host,
        cfg.port,
        cfg.ws_port,
        account.udp_port,
        account.public_key_der.clone(),
        account.private_key_der.clone(),
    );
    ui_state.scene = SceneId::Connect;
}

fn draw_connect_scene(
    ctx: &egui::Context,
    dt_sec: f32,
    ui_state: &mut AppUiState,
    _cfg: &ClientConfig,
    lang: &LangTable,
    _account: &AccountState,
    cmd_mgr: &mut CommandManager,
) {
    ui_state.connect_elapsed_sec += dt_sec;
    if cmd_mgr.status == NetStatus::Connecting && ui_state.connect_elapsed_sec >= 20.0 {
        ui_state.connect_timed_out = true;
    }

    let (msg, prog) = if ui_state.connect_timed_out {
        ("Error: Server did not respond".to_string(), 0.0)
    } else {
        match cmd_mgr.status {
            NetStatus::Error => ("Error: Connection failed".to_string(), 0.0),
            NetStatus::ErrorCrowded => ("Error: Server full".to_string(), 0.0),
            NetStatus::ErrorVersion => ("Error: Version mismatch".to_string(), 0.0),
            NetStatus::ErrorNoStage => ("Error: Stage data missing".to_string(), 0.0),
            NetStatus::Ready => {
                ui_state.target_channel = 0;
                ui_state.target_init_pos = None;
                ui_state.scene = SceneId::ChannelChange;
                ("Finalizing...".to_string(), 1.0)
            }
            _ => {
                if cmd_mgr.user_id > 0 {
                    ("Receiving stage data...".to_string(), 0.75)
                } else {
                    (lang.tr("connect.connecting"), 0.35)
                }
            }
        }
    };

    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(Color32::BLACK))
        .show(ctx, |ui| {
            let rect = ui.max_rect();
            let bar_w = 400.0;
            let bar_h = 20.0;
            let x = rect.right() - bar_w - 50.0;
            let y = rect.bottom() - bar_h - 60.0;
            let painter = ui.painter();

            painter.text(
                Pos2::new(x, y - 28.0),
                egui::Align2::LEFT_TOP,
                &msg,
                egui::FontId::proportional(16.0),
                Color32::WHITE,
            );
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(x, y), Vec2::new(bar_w, bar_h)),
                0.0,
                Color32::from_rgb(80, 80, 80),
            );
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(x, y), Vec2::new(bar_w * prog, bar_h)),
                0.0,
                Color32::from_rgb(157, 212, 187),
            );

            ui.put(
                Rect::from_min_size(Pos2::new(x, y + bar_h + 12.0), Vec2::new(100.0, 30.0)),
                egui::Button::new(lang.tr("connect.cancel")),
            )
            .clicked()
            .then(|| {
                cmd_mgr.disconnect();
                ui_state.scene = SceneId::Title;
            });
        });
}

fn perform_channel_change(
    ui_state: &mut AppUiState,
    account: &AccountState,
    cmd_mgr: &mut CommandManager,
    world: &mut WorldState,
) {
    cmd_mgr.send(Packet::ServerUpdateAccountProperty {
        property: AccountProperty::Name,
        value: account.name.as_bytes().to_vec(),
    });
    cmd_mgr.send(Packet::ServerUpdateAccountProperty {
        property: AccountProperty::Channel,
        value: vec![ui_state.target_channel],
    });
    if let Some(ch) = cmd_mgr.channels.get(&ui_state.target_channel) {
        world.load_stage_for_channel(ch, ui_state.target_init_pos);
    }
    world.set_local_character_model(&account.model_name);
    ui_state.scene = SceneId::MainLoop;
}

#[allow(clippy::too_many_arguments)]
fn draw_mainloop_hud(
    ctx: &egui::Context,
    ui_state: &mut AppUiState,
    cfg: &mut ClientConfig,
    lang: &LangTable,
    account: &mut AccountState,
    cmd_mgr: &mut CommandManager,
    world: &mut WorldState,
    audio: &mut AudioManager,
    plugins: &mut PluginManager,
    request_screenshot: &mut bool,
) {
    let screen = ctx.screen_rect();
    let sw = screen.width();
    let sh = screen.height();

    // Hotkeys
    if ctx.input(|i| i.key_pressed(egui::Key::F1)) && !ctx.wants_keyboard_input() {
        ui_state.overlay = if ui_state.overlay == OverlayMenu::Option {
            OverlayMenu::None
        } else {
            OverlayMenu::Option
        };
    }
    if ctx.input(|i| i.key_pressed(egui::Key::F2)) && !ctx.wants_keyboard_input() {
        ui_state.overlay = if ui_state.overlay == OverlayMenu::Dashboard {
            OverlayMenu::None
        } else {
            OverlayMenu::Dashboard
        };
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui_state.overlay = OverlayMenu::None;
    }
    ui_state.show_player_list = ctx.input(|i| i.key_down(egui::Key::Tab)) && !ctx.wants_keyboard_input();
    if ctx.input(|i| i.key_pressed(egui::Key::P)) && !ctx.wants_keyboard_input() {
        *request_screenshot = true;
    }

    // Warp check (M key)
    let my_ch = world
        .players
        .get(&cmd_mgr.user_id)
        .map(|p| p.channel)
        .unwrap_or(ui_state.target_channel);
    if let Some(ch_info) = cmd_mgr.channels.get(&my_ch).cloned() {
        for wp in &ch_info.warp_points {
            let wp_pos = glam::Vec3::from_array(wp.position);
            let dist = wp_pos.distance(world.local.pos);
            let label_world = wp_pos + glam::Vec3::new(0.0, 30.0, 0.0);
            if let Some([sx, sy]) = world.camera.world_to_screen(label_world, sw, sh) {
                let txt = if dist < 50.0 {
                    format!("{}\nPress M to warp!", wp.name)
                } else {
                    wp.name.clone()
                };
                egui::Area::new(egui::Id::new(("warp", wp.channel, wp.position[0] as i32)))
                    .fixed_pos([sx - 60.0, sy])
                    .interactable(false)
                    .show(ctx, |ui| {
                        egui::Frame::NONE
                            .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 150))
                            .inner_margin(4.0)
                            .show(ui, |ui| {
                                ui.label(RichText::new(txt).color(Color32::WHITE).size(12.0));
                            });
                    });
            }
            if dist < 50.0 && ctx.input(|i| i.key_pressed(egui::Key::M)) && !ctx.wants_keyboard_input() {
                if my_ch == wp.channel {
                    if let Some(dest) = wp.destination {
                        world.local.reset_position(&world.start_points, &world.collider, Some(glam::Vec3::from_array(dest)));
                    }
                } else {
                    ui_state.target_channel = wp.channel;
                    ui_state.target_init_pos = wp.destination;
                    ui_state.scene = SceneId::ChannelChange;
                }
            }
        }
    }

    // Floating nametags & speech balloons
    if cfg.show_nametag == 1 {
        let my_id = cmd_mgr.user_id;
        for (&uid, rec) in &world.players {
            if !rec.login || rec.channel != my_ch {
                continue;
            }
            let world_head = if uid == my_id {
                world.local.pos + glam::Vec3::new(0.0, 22.0, 0.0)
            } else {
                rec.pos + glam::Vec3::new(0.0, 22.0, 0.0)
            };
            if let Some([sx, sy]) = world.camera.world_to_screen(world_head, sw, sh) {
                let mut y_off = sy - 20.0;
                if let Some(balloon) = plugins.balloons.get(&uid) {
                    egui::Area::new(egui::Id::new(("balloon", uid)))
                        .fixed_pos([sx - 75.0, y_off - 42.0])
                        .interactable(false)
                        .show(ctx, |ui| {
                            egui::Frame::NONE
                                .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 230))
                                .corner_radius(6.0)
                                .inner_margin(6.0)
                                .show(ui, |ui| {
                                    ui.set_max_width(180.0);
                                    ui.label(RichText::new(&balloon.text).color(Color32::BLACK).size(13.0));
                                });
                        });
                    y_off -= 30.0;
                }
                let tag = if rec.name.is_empty() { "Mikudayo" } else { &rec.name };
                egui::Area::new(egui::Id::new(("nametag", uid)))
                    .fixed_pos([sx - 40.0, y_off])
                    .interactable(false)
                    .show(ctx, |ui| {
                        egui::Frame::NONE
                            .fill(Color32::from_rgba_unmultiplied(20, 20, 25, 175))
                            .corner_radius(4.0)
                            .inner_margin(3.0)
                            .show(ui, |ui| {
                                ui.label(RichText::new(tag).color(Color32::WHITE).size(12.0));
                            });
                    });
            }
        }
    }

    // Chat window (top-left)
    if plugins.show_chat {
        egui::Window::new("Chat")
            .default_pos([12.0, 12.0])
            .default_size([380.0, 210.0])
            .frame(egui::Frame::window(&ctx.style()).fill(Color32::from_rgba_unmultiplied(18, 22, 28, 170)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for entry in &plugins.chat_log {
                            let c = Color32::from_rgba_unmultiplied(
                                entry.color[0],
                                entry.color[1],
                                entry.color[2],
                                entry.color[3],
                            );
                            ui.label(RichText::new(&entry.text).color(c).size(13.5));
                        }
                    });
            });
    }

    // InputBox (bottom-center)
    if plugins.show_inputbox {
        egui::Area::new(egui::Id::new("inputbox"))
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -12.0])
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(22, 26, 32, 210))
                    .corner_radius(6.0)
                    .inner_margin(6.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut plugins.input_text)
                                    .hint_text("Type message or /nick /trip /model /bgm /1d6 /escape ...")
                                    .desired_width(420.0),
                            );
                            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if enter || ui.button("Send").clicked() {
                                let txt = std::mem::take(&mut plugins.input_text);
                                let pmap = world.player_name_trip_map();
                                plugins.on_enter_input(&txt, cmd_mgr.user_id, &pmap);
                                resp.request_focus();
                            }
                        });
                    });
            });
    }

    // ModelList (bottom-right)
    if plugins.show_model_list {
        egui::Window::new("Models")
            .default_pos([sw - 256.0, sh - 200.0])
            .default_size([240.0, 140.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut models: Vec<String> = world
                        .catalog
                        .model_names
                        .iter()
                        .filter(|n| n.starts_with("char:"))
                        .cloned()
                        .collect();
                    if models.is_empty() {
                        models.push("char:Fallback".into());
                    }
                    for (i, m) in models.iter().enumerate() {
                        let disp = m.strip_prefix("char:").unwrap_or(m);
                        let bg = if i % 2 == 0 {
                            Color32::from_rgba_unmultiplied(238, 175, 238, 160)
                        } else {
                            Color32::from_rgba_unmultiplied(255, 255, 255, 180)
                        };
                        let btn = egui::Button::new(RichText::new(disp).color(Color32::BLACK)).fill(bg);
                        if ui.add_sized([ui.available_width(), 20.0], btn).clicked() {
                            plugins.pending_actions.push(PluginAction::StopMotion);
                            plugins
                                .pending_actions
                                .push(PluginAction::UpdateModelName(m.clone()));
                        }
                    }
                });
            });
    }

    // BgmList (bottom-left)
    if plugins.show_bgm_list {
        egui::Window::new("BGM")
            .default_pos([12.0, sh - 180.0])
            .default_size([240.0, 130.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for track in audio.music_names() {
                        if ui.selectable_label(false, &track).clicked() {
                            plugins.pending_actions.push(PluginAction::PlayBgm {
                                name: track,
                                crossfade: true,
                            });
                        }
                    }
                    if ui.button("Stop Music").clicked() {
                        plugins
                            .pending_actions
                            .push(PluginAction::StopBgm { fadeout: true });
                    }
                });
            });
    }

    // Radar / MiniMap (top-right)
    if plugins.show_radar {
        egui::Window::new("Radar")
            .default_pos([sw - 172.0, 12.0])
            .default_size([160.0, 178.0])
            .resizable(true)
            .show(ctx, |ui| {
                let avail = ui.available_size();
                let map_h = (avail.y - 22.0).max(80.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(avail.x, map_h), egui::Sense::hover());
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, 4.0, Color32::from_rgba_unmultiplied(20, 26, 32, 210));
                painter.rect_stroke(rect, 4.0, (2.0, Color32::from_rgb(133, 211, 192)), egui::StrokeKind::Inside);

                let center = rect.center();
                let mtheta = world.local.roty;
                let scale_inv = 1.0 / world.map_scale.max(0.1) / 3.0;

                for (&uid, rec) in &world.players {
                    if uid == cmd_mgr.user_id || !rec.login || rec.channel != my_ch {
                        continue;
                    }
                    let d = rec.pos - world.local.pos;
                    let planar = (d.x * d.x + d.z * d.z).sqrt();
                    let theta = (-d.x).atan2(-d.z);
                    let ang = mtheta + std::f32::consts::PI - theta;
                    let px = (center.x + ang.sin() * planar * scale_inv).clamp(rect.left() + 4.0, rect.right() - 4.0);
                    let py = (center.y + ang.cos() * planar * scale_inv).clamp(rect.top() + 4.0, rect.bottom() - 4.0);
                    painter.circle_filled(Pos2::new(px, py), 3.0, Color32::from_rgb(23, 162, 175));
                }

                if let Some(ch_info) = cmd_mgr.channels.get(&my_ch) {
                    for wp in &ch_info.warp_points {
                        let d = glam::Vec3::from_array(wp.position) - world.local.pos;
                        let planar = (d.x * d.x + d.z * d.z).sqrt();
                        let theta = (-d.x).atan2(-d.z);
                        let ang = mtheta + std::f32::consts::PI - theta;
                        let px = (center.x + ang.sin() * planar * scale_inv).clamp(rect.left() + 4.0, rect.right() - 4.0);
                        let py = (center.y + ang.cos() * planar * scale_inv).clamp(rect.top() + 4.0, rect.bottom() - 4.0);
                        painter.circle_filled(Pos2::new(px, py), 3.5, Color32::WHITE);
                    }
                }

                // Self dot
                painter.circle_filled(center, 3.0, Color32::from_rgb(206, 52, 95));

                let online_cnt = world.players.values().filter(|p| p.login).count().max(1);
                let (status_txt, status_col) = if cmd_mgr.status == NetStatus::Error {
                    ("Offline".to_string(), Color32::from_rgb(255, 163, 167))
                } else {
                    (
                        format!("{} players online", online_cnt),
                        Color32::from_rgb(133, 211, 192),
                    )
                };
                egui::Frame::NONE
                    .fill(status_col)
                    .inner_margin(2.0)
                    .show(ui, |ui| {
                        ui.set_min_width(avail.x - 4.0);
                        ui.label(RichText::new(status_txt).color(Color32::from_rgb(34, 34, 34)).size(12.0));
                    });
            });
    }

    // External JS plugin cards
    for card in plugins.js_host.card_uis() {
        if card.visible {
            egui::Window::new(&card.title)
                .default_size([card.width, card.height])
                .show(ctx, |ui| {
                    for w in &card.items {
                        match w {
                            crate::plugins::ExternalUiWidget::Label { text } => {
                                ui.label(text);
                            }
                            crate::plugins::ExternalUiWidget::Button { text, .. } => {
                                let _ = ui.button(text);
                            }
                        }
                    }
                });
        }
    }

    // Tab Player List
    if ui_state.show_player_list {
        egui::Window::new("Players")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(360.0);
                let mut plist: Vec<_> = world.players.values().filter(|p| p.login).collect();
                plist.sort_by(|a, b| a.name.cmp(&b.name));
                ui.horizontal(|ui| {
                    ui.heading(format!("Players ({})", plist.len()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label("Ping");
                    });
                });
                ui.separator();
                for p in plist {
                    let is_me = p.id == cmd_mgr.user_id;
                    let ping_txt = if p.ping < 0 {
                        "-".into()
                    } else {
                        format!("{} ms", p.ping)
                    };
                    let ping_col = if p.ping < 0 {
                        Color32::GRAY
                    } else if p.ping < 80 {
                        Color32::from_rgb(60, 200, 100)
                    } else if p.ping < 150 {
                        Color32::from_rgb(220, 170, 40)
                    } else {
                        Color32::from_rgb(220, 60, 60)
                    };
                    ui.horizontal(|ui| {
                        let name = if p.name.is_empty() { "(no name)" } else { &p.name };
                        let r = RichText::new(name).color(if is_me {
                            Color32::from_rgb(133, 211, 192)
                        } else {
                            Color32::WHITE
                        });
                        ui.label(r);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(ping_txt).color(ping_col));
                        });
                    });
                }
            });
    }

    // F1 Options overlay
    if ui_state.overlay == OverlayMenu::Option {
        egui::Window::new("Options (F1)")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_size([560.0, 360.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut ui_state.option_tab, OptionTab::Status, lang.tr("option.status.name"));
                    ui.selectable_value(&mut ui_state.option_tab, OptionTab::Display, lang.tr("option.display.name"));
                    ui.selectable_value(&mut ui_state.option_tab, OptionTab::Video, "Video");
                    ui.selectable_value(&mut ui_state.option_tab, OptionTab::Input, lang.tr("option.input.name"));
                });
                ui.separator();

                match ui_state.option_tab {
                    OptionTab::Status => {
                        let ch_name = cmd_mgr
                            .channels
                            .get(&my_ch)
                            .map(|c| c.name.as_str())
                            .unwrap_or("-");
                        let stg_name = cmd_mgr
                            .channels
                            .get(&my_ch)
                            .map(|c| c.stage.as_str())
                            .unwrap_or("-");
                        egui::Grid::new("status_grid").num_columns(2).show(ui, |ui| {
                            ui.label(lang.tr("option.status.nickname")); ui.label(&account.name); ui.end_row();
                            ui.label(lang.tr("option.status.modelname")); ui.label(&account.model_name); ui.end_row();
                            ui.label(lang.tr("option.status.user_id")); ui.label(cmd_mgr.user_id.to_string()); ui.end_row();
                            ui.label(lang.tr("option.status.channel")); ui.label(format!("{} ({})", ch_name, my_ch)); ui.end_row();
                            ui.label(lang.tr("option.status.stage")); ui.label(stg_name); ui.end_row();
                            ui.label(lang.tr("option.status.position"));
                            ui.label(format!("X: {:.1}  Y: {:.1}  Z: {:.1}", world.local.pos.x, world.local.pos.y, world.local.pos.z));
                            ui.end_row();
                            ui.label(lang.tr("option.status.receive_average"));
                            ui.label(format!("{:.1} byte/s", cmd_mgr.read_byte_average()));
                            ui.end_row();
                            ui.label(lang.tr("option.status.send_average"));
                            ui.label(format!("{:.1} byte/s", cmd_mgr.write_byte_average()));
                            ui.end_row();
                        });
                    }
                    OptionTab::Display => {
                        ui.horizontal(|ui| {
                            ui.label(lang.tr("option.display.show_nametag"));
                            ui.radio_value(&mut cfg.show_nametag, 1, "ON");
                            ui.radio_value(&mut cfg.show_nametag, 0, "OFF");
                        });
                        ui.horizontal(|ui| {
                            ui.label(lang.tr("option.display.show_modelname"));
                            ui.radio_value(&mut cfg.show_modelname, 1, "ON");
                            ui.radio_value(&mut cfg.show_modelname, 0, "OFF");
                        });
                        cfg.save();
                    }
                    OptionTab::Video => {
                        ui.horizontal(|ui| {
                            ui.label("Window Mode:");
                            ui.radio_value(&mut cfg.window_mode, 0, "Windowed");
                            ui.radio_value(&mut cfg.window_mode, 1, "Fullscreen");
                        });
                        ui.horizontal(|ui| {
                            ui.label("Antialias Samples:");
                            ui.radio_value(&mut cfg.antialias_samples, 0, "Off");
                            ui.radio_value(&mut cfg.antialias_samples, 4, "4x");
                        });
                        cfg.save();
                    }
                    OptionTab::Input => {
                        ui.horizontal(|ui| {
                            ui.label(lang.tr("option.input.camera_direction"));
                            ui.radio_value(&mut cfg.camera_direction, 0, "Always behind");
                            ui.radio_value(&mut cfg.camera_direction, 1, "Independent");
                        });
                        ui.horizontal(|ui| {
                            ui.label("Walk / Run Shift:");
                            ui.radio_value(&mut cfg.walk_change_type, 0, "Hold");
                            ui.radio_value(&mut cfg.walk_change_type, 1, "Toggle");
                        });
                        cfg.save();
                    }
                }

                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    if ui.button("Exit Server").clicked() {
                        cmd_mgr.disconnect();
                        ui_state.overlay = OverlayMenu::None;
                        ui_state.scene = SceneId::Title;
                    }
                    if ui.button("Close").clicked() {
                        ui_state.overlay = OverlayMenu::None;
                    }
                });
            });
    }

    // F2 Dashboard overlay
    if ui_state.overlay == OverlayMenu::Dashboard {
        egui::Window::new("Dashboard (F2)")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 24.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.toggle_value(&mut plugins.show_chat, "Chat");
                    ui.toggle_value(&mut plugins.show_inputbox, "InputBox");
                    ui.toggle_value(&mut plugins.show_model_list, "Models");
                    ui.toggle_value(&mut plugins.show_bgm_list, "BGM");
                    ui.toggle_value(&mut plugins.show_radar, "Radar");
                    if ui.button("Close").clicked() {
                        ui_state.overlay = OverlayMenu::None;
                    }
                });
            });
    }

    // Disconnected overlay
    if !ui_state.offline_mode && cmd_mgr.status == NetStatus::Error {
        egui::Area::new(egui::Id::new("disconnected_overlay"))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 190))
                    .corner_radius(8.0)
                    .inner_margin(20.0)
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.heading(RichText::new("Disconnected from the server.").color(Color32::WHITE));
                            ui.add_space(8.0);
                            if ui.button("Return to Title").clicked() {
                                cmd_mgr.disconnect();
                                ui_state.scene = SceneId::Title;
                            }
                        });
                    });
            });
    }
}
