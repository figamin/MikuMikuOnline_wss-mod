use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    #[serde(default = "default_port")]
    pub port: u16,
    /// WebSocket port for browser clients. If omitted, defaults to `port + 2` (39392). Set to 0 to disable.
    #[serde(default)]
    pub ws_port: Option<u16>,
    #[serde(default = "default_server_name")]
    pub server_name: String,
    #[serde(default)]
    pub server_note: String,
    #[serde(default = "default_stage")]
    pub stage: String,
    #[serde(default = "default_capacity")]
    pub capacity: usize,
    #[serde(default)]
    pub public: bool,
    #[serde(default = "default_receive_limit_1")]
    pub receive_limit_1: u64,
    #[serde(default = "default_receive_limit_2")]
    pub receive_limit_2: u64,
    #[serde(default)]
    pub blocking_address_patterns: Vec<String>,
    #[serde(default)]
    pub lobby_servers: Vec<String>,
    #[serde(skip)]
    pub config_path: PathBuf,
    #[serde(skip)]
    pub last_modified: Option<SystemTime>,
    #[serde(skip)]
    pub raw_json: serde_json::Value,
}

fn default_port() -> u16 {
    39390
}
fn default_server_name() -> String {
    "MMO Server".to_string()
}
fn default_stage() -> String {
    "stage:ケロリン町".to_string()
}
fn default_capacity() -> usize {
    20
}
fn default_receive_limit_1() -> u64 {
    60
}
fn default_receive_limit_2() -> u64 {
    100
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            port: default_port(),
            ws_port: None,
            server_name: default_server_name(),
            server_note: String::new(),
            stage: default_stage(),
            capacity: default_capacity(),
            public: false,
            receive_limit_1: default_receive_limit_1(),
            receive_limit_2: default_receive_limit_2(),
            blocking_address_patterns: Vec::new(),
            lobby_servers: Vec::new(),
            config_path: PathBuf::from("./config.json"),
            last_modified: None,
            raw_json: serde_json::json!({
                "port": default_port(),
                "server_name": default_server_name(),
                "server_note": "",
                "stage": default_stage(),
                "capacity": default_capacity(),
                "public": false,
                "receive_limit_1": default_receive_limit_1(),
                "receive_limit_2": default_receive_limit_2(),
            }),
        }
    }
}

impl ServerConfig {
    pub fn load_from(path: &Path) -> Self {
        let mut cfg = Self::default();
        cfg.config_path = path.to_path_buf();
        cfg.reload_force();
        cfg
    }

    pub fn effective_ws_port(&self) -> Option<u16> {
        match self.ws_port {
            Some(0) => None,
            Some(p) => Some(p),
            None => Some(self.port.saturating_add(2)),
        }
    }

    pub fn reload_if_changed(&mut self) -> bool {
        let Ok(meta) = fs::metadata(&self.config_path) else {
            return false;
        };
        let Ok(mtime) = meta.modified() else {
            return false;
        };
        if self.last_modified.map_or(true, |prev| mtime > prev) {
            self.reload_force();
            return true;
        }
        false
    }

    pub fn reload_force(&mut self) {
        if let Ok(text) = fs::read_to_string(&self.config_path) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Ok(parsed) = serde_json::from_value::<ServerConfig>(val.clone()) {
                    let path = self.config_path.clone();
                    *self = parsed;
                    self.config_path = path;
                    self.raw_json = val;
                }
            }
        }
        if let Ok(meta) = fs::metadata(&self.config_path) {
            self.last_modified = meta.modified().ok();
        }
    }
}
