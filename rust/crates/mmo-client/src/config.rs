use crate::embedded::{LANG_EN_JSON, LANG_JP_JSON};
use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::Cursor;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientConfig {
    #[serde(default)]
    pub fullscreen: bool,
    #[serde(default = "default_w")]
    pub screen_width: u32,
    #[serde(default = "default_h")]
    pub screen_height: u32,
    #[serde(default)]
    pub window_mode: i32,
    #[serde(default)]
    pub antialias: bool,
    #[serde(default)]
    pub antialias_samples: i32,
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_ws_port")]
    pub ws_port: u16,
    #[serde(default = "default_udp_port")]
    pub udp_port: u16,
    #[serde(default = "default_lang")]
    pub language: String,
    #[serde(default = "default_edge")]
    pub edge_size: f32,
    #[serde(default)]
    pub lobby_servers: Vec<String>,
    #[serde(default = "default_exec_time")]
    pub max_script_execution_time: u64,
    #[serde(default = "default_storage_size")]
    pub max_local_storage_size: usize,

    // Options from user/options.xml
    #[serde(default = "default_one")]
    pub show_nametag: i32,
    #[serde(default = "default_one")]
    pub show_modelname: i32,
    #[serde(default)]
    pub modelload_mode: i32,
    #[serde(default)]
    pub gamepad_type: i32,
    #[serde(default)]
    pub gamepad_enable: i32,
    #[serde(default = "default_one")]
    pub gamepad_jump: i32,
    #[serde(default)]
    pub gamepad_speed: i32,
    #[serde(default)]
    pub gamepad_warp: i32,
    #[serde(default)]
    pub gamepad_sshot: i32,
    #[serde(default)]
    pub camera_direction: i32,
    #[serde(default)]
    pub walk_change_type: i32,
}

fn default_w() -> u32 { 1280 }
fn default_h() -> u32 { 720 }
fn default_host() -> String { "127.0.0.1".into() }
fn default_port() -> u16 { 39390 }
fn default_ws_port() -> u16 { 39392 }
fn default_udp_port() -> u16 { 39391 }
fn default_lang() -> String { "en".into() }
fn default_edge() -> f32 { 1.0 }
fn default_exec_time() -> u64 { 5000 }
fn default_storage_size() -> usize { 512000 }
fn default_one() -> i32 { 1 }

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            fullscreen: false,
            screen_width: 1280,
            screen_height: 720,
            window_mode: 0,
            antialias: false,
            antialias_samples: 0,
            host: "127.0.0.1".into(),
            port: 39390,
            ws_port: 39392,
            udp_port: 39391,
            language: "en".into(),
            edge_size: 1.0,
            lobby_servers: vec!["m2op.net".into()],
            max_script_execution_time: 5000,
            max_local_storage_size: 512000,
            show_nametag: 1,
            show_modelname: 1,
            modelload_mode: 0,
            gamepad_type: 0,
            gamepad_enable: 0,
            gamepad_jump: 1,
            gamepad_speed: 0,
            gamepad_warp: 0,
            gamepad_sshot: 0,
            camera_direction: 0,
            walk_change_type: 0,
        }
    }
}

impl ClientConfig {
    pub fn load() -> Self {
        let mut cfg = Self::default();

        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Ok(text) = std::fs::read_to_string("./config.json") {
                if let Ok(parsed) = serde_json::from_str::<ClientConfig>(&text) {
                    cfg = parsed;
                    if cfg.antialias && cfg.antialias_samples == 0 {
                        cfg.antialias_samples = 4;
                    }
                    if cfg.fullscreen {
                        cfg.window_mode = 1;
                    }
                }
            }
            if let Ok(xml) = std::fs::read_to_string("./user/options.xml") {
                cfg.apply_options_xml(&xml);
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            if let Some(storage) = web_local_storage() {
                if let Ok(Some(json)) = storage.get_item("mmo_options_json") {
                    if let Ok(parsed) = serde_json::from_str::<ClientConfig>(&json) {
                        cfg = parsed;
                    }
                }
            }
        }

        cfg.screen_width = cfg.screen_width.max(800);
        cfg.screen_height = cfg.screen_height.max(600);
        cfg
    }

    pub fn save(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = std::fs::create_dir_all("./user");
            let xml = self.to_options_xml();
            let _ = std::fs::write("./user/options.xml", xml);
        }

        #[cfg(target_arch = "wasm32")]
        {
            if let Some(storage) = web_local_storage() {
                if let Ok(json) = serde_json::to_string(self) {
                    let _ = storage.set_item("mmo_options_json", &json);
                }
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn apply_options_xml(&mut self, xml: &str) {
        let kv = parse_flat_xml(xml);
        if let Some(v) = kv.get("show_nametag").and_then(|s| s.parse().ok()) { self.show_nametag = v; }
        if let Some(v) = kv.get("show_modelname").and_then(|s| s.parse().ok()) { self.show_modelname = v; }
        if let Some(v) = kv.get("modelload_mode").and_then(|s| s.parse().ok()) { self.modelload_mode = v; }
        if let Some(v) = kv.get("gamepad_type").and_then(|s| s.parse().ok()) { self.gamepad_type = v; }
        if let Some(v) = kv.get("gamepad_enable").and_then(|s| s.parse().ok()) { self.gamepad_enable = v; }
        if let Some(v) = kv.get("gamepad_jump").and_then(|s| s.parse().ok()) { self.gamepad_jump = v; }
        if let Some(v) = kv.get("gamepad_speed").and_then(|s| s.parse().ok()) { self.gamepad_speed = v; }
        if let Some(v) = kv.get("gamepad_warp").and_then(|s| s.parse().ok()) { self.gamepad_warp = v; }
        if let Some(v) = kv.get("gamepad_sshot").and_then(|s| s.parse().ok()) { self.gamepad_sshot = v; }
        if let Some(v) = kv.get("camera_direction").and_then(|s| s.parse().ok()) { self.camera_direction = v; }
        if let Some(v) = kv.get("walk_change_type").and_then(|s| s.parse().ok()) { self.walk_change_type = v; }
        if let Some(v) = kv.get("screen_width").and_then(|s| s.parse::<u32>().ok()) { self.screen_width = v.max(800); }
        if let Some(v) = kv.get("screen_height").and_then(|s| s.parse::<u32>().ok()) { self.screen_height = v.max(600); }
        if let Some(v) = kv.get("window_mode").and_then(|s| s.parse().ok()) {
            self.window_mode = v;
            self.fullscreen = v == 1;
        }
        if let Some(v) = kv.get("antialias_samples").and_then(|s| s.parse().ok()) {
            self.antialias_samples = v;
            self.antialias = v > 0;
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn to_options_xml(&self) -> String {
        write_flat_xml(&[
            ("show_nametag", &self.show_nametag.to_string()),
            ("show_modelname", &self.show_modelname.to_string()),
            ("modelload_mode", &self.modelload_mode.to_string()),
            ("gamepad_type", &self.gamepad_type.to_string()),
            ("gamepad_enable", &self.gamepad_enable.to_string()),
            ("gamepad_jump", &self.gamepad_jump.to_string()),
            ("gamepad_speed", &self.gamepad_speed.to_string()),
            ("gamepad_warp", &self.gamepad_warp.to_string()),
            ("gamepad_sshot", &self.gamepad_sshot.to_string()),
            ("camera_direction", &self.camera_direction.to_string()),
            ("walk_change_type", &self.walk_change_type.to_string()),
            ("screen_width", &self.screen_width.to_string()),
            ("screen_height", &self.screen_height.to_string()),
            ("window_mode", &self.window_mode.to_string()),
            ("antialias_samples", &self.antialias_samples.to_string()),
        ])
    }
}

pub struct LangTable {
    root: Value,
}

impl LangTable {
    pub fn load(lang: &str) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let disk_path = format!("./system/languages/{}.json", lang);
            if let Ok(text) = std::fs::read_to_string(&disk_path) {
                if let Ok(v) = serde_json::from_str::<Value>(&text) {
                    return Self { root: v };
                }
            }
        }
        let fallback = if lang == "jp" { LANG_JP_JSON } else { LANG_EN_JSON };
        let root = serde_json::from_str(fallback).unwrap_or(Value::Null);
        Self { root }
    }

    pub fn tr(&self, dot_path: &str) -> String {
        let mut cur = &self.root;
        for part in dot_path.split('.') {
            cur = match cur.get(part) {
                Some(v) => v,
                None => return format!("[{}]", dot_path),
            };
        }
        cur.as_str()
            .map(str::to_string)
            .unwrap_or_else(|| format!("[{}]", dot_path))
    }
}

pub fn parse_flat_xml(xml: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut reader = Reader::from_str(xml);
    let mut current_tag: Option<String> = None;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                current_tag = Some(String::from_utf8_lossy(e.name().as_ref()).into_owned());
            }
            Ok(Event::Text(t)) => {
                if let Some(tag) = &current_tag {
                    if let Ok(txt) = t.unescape() {
                        let s = txt.trim();
                        if !s.is_empty() {
                            map.insert(tag.clone(), s.to_string());
                        }
                    }
                }
            }
            Ok(Event::End(_)) => {
                current_tag = None;
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    map
}

pub fn write_flat_xml(entries: &[(&str, &str)]) -> String {
    let mut writer = Writer::new_with_indent(Cursor::new(Vec::new()), b' ', 4);
    for &(k, v) in entries {
        let _ = writer.write_event(Event::Start(BytesStart::new(k)));
        let _ = writer.write_event(Event::Text(BytesText::new(v)));
        let _ = writer.write_event(Event::End(BytesEnd::new(k)));
    }
    String::from_utf8(writer.into_inner().into_inner()).unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
pub fn web_local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}
