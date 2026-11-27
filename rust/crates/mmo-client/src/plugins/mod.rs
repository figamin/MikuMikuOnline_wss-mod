pub mod builtins;
pub mod js_host;

use mmo_assets::ModelCatalog;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub text: String,
    pub color: [u8; 4],
}

#[derive(Debug, Clone)]
pub struct BalloonState {
    pub text: String,
    pub remaining_sec: f32,
}

/// Actions requested by plugins (built-in or JS) to be executed by the main game loop.
#[derive(Debug, Clone)]
pub enum PluginAction {
    SendJson(String),
    UpdateName(String),
    UpdateTrip(String),
    UpdateModelName(String),
    EscapePlayer,
    ReloadAssets,
    PlayMotion { name: String, is_loop: bool },
    StopMotion,
    PlayBgm { name: String, crossfade: bool },
    PlayMe(String),
    StopBgm { fadeout: bool },
    ShowBalloon { user_id: u32, text: String },
}

#[derive(Debug, Clone)]
pub struct ExternalCardUi {
    pub title: String,
    pub visible: bool,
    pub width: f32,
    pub height: f32,
    pub items: Vec<ExternalUiWidget>,
}

#[derive(Debug, Clone)]
pub enum ExternalUiWidget {
    Label { text: String },
    Button { id: usize, text: String },
}

pub struct PluginManager {
    pub chat_log: Vec<ChatMessage>,
    pub input_text: String,
    pub show_chat: bool,
    pub show_model_list: bool,
    pub show_bgm_list: bool,
    pub show_radar: bool,
    pub show_inputbox: bool,
    pub balloons: HashMap<u32, BalloonState>,
    pub pending_actions: Vec<PluginAction>,
    pub js_host: js_host::JsPluginHost,
}

impl PluginManager {
    pub fn new() -> Self {
        let mut mgr = Self {
            chat_log: Vec::new(),
            input_text: String::new(),
            show_chat: true,
            show_model_list: true,
            show_bgm_list: true,
            show_radar: true,
            show_inputbox: true,
            balloons: HashMap::new(),
            pending_actions: Vec::new(),
            js_host: js_host::JsPluginHost::new(),
        };
        mgr.load_external_plugins();
        mgr
    }

    pub fn load_external_plugins(&mut self) {
        self.js_host.load_from_disk("./plugins");
    }

    pub fn update(&mut self, dt_sec: f32) {
        self.balloons.retain(|_, b| {
            b.remaining_sec -= dt_sec;
            b.remaining_sec > 0.0
        });
    }

    pub fn on_receive_json(
        &mut self,
        info_json: &str,
        msg_json: &str,
        players: &HashMap<u32, (String, String)>,
    ) {
        builtins::handle_receive_json(self, info_json, msg_json, players);
        let actions = self.js_host.dispatch_receive_json(info_json, msg_json);
        self.pending_actions.extend(actions);
    }

    pub fn on_login(&mut self, user_id: u32, name: &str) {
        self.chat_log.push(ChatMessage {
            text: format!("{} joined!", name),
            color: [255, 204, 102, 255],
        });
        let actions = self.js_host.dispatch_player_event("onLogin", user_id, name);
        self.pending_actions.extend(actions);
    }

    pub fn on_logout(&mut self, user_id: u32, name: &str) {
        self.chat_log.push(ChatMessage {
            text: format!("{} left.", name),
            color: [204, 255, 102, 255],
        });
        let actions = self.js_host.dispatch_player_event("onLogout", user_id, name);
        self.pending_actions.extend(actions);
    }

    pub fn on_enter_input(
        &mut self,
        text: &str,
        my_id: u32,
        players: &HashMap<u32, (String, String)>,
    ) {
        builtins::handle_input_enter(self, text, my_id, players);
        let actions = self.js_host.dispatch_input_enter(text);
        self.pending_actions.extend(actions);
    }

    pub fn sync_catalog_to_js(&mut self, catalog: &ModelCatalog, music: &[String]) {
        self.js_host.sync_lists(&catalog.model_names, music);
    }
}

impl Default for PluginManager {
    fn default() -> Self {
        Self::new()
    }
}
