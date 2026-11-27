use mmo_protocol::PTree;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Vec3Json {
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default)]
    pub z: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WarpPointConfig {
    pub position: Vec3Json,
    #[serde(default)]
    pub channel: u8,
    #[serde(default)]
    pub destination: Option<Vec3Json>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelConfig {
    #[serde(default = "default_channel_name")]
    pub name: String,
    #[serde(default = "default_channel_stage")]
    pub stage: String,
    #[serde(default = "default_channel_capacity")]
    pub capacity: usize,
    #[serde(default)]
    pub warp_points: Vec<WarpPointConfig>,
}

fn default_channel_name() -> String {
    "メインチャンネル".to_string()
}
fn default_channel_stage() -> String {
    "stage:ケロリン町".to_string()
}
fn default_channel_capacity() -> usize {
    20
}

impl Default for ChannelConfig {
    fn default() -> Self {
        Self {
            name: default_channel_name(),
            stage: default_channel_stage(),
            capacity: default_channel_capacity(),
            warp_points: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChannelStore {
    pub raw_json: BTreeMap<String, serde_json::Value>,
    pub channels: BTreeMap<String, ChannelConfig>,
}

impl Default for ChannelStore {
    fn default() -> Self {
        let mut raw_json = BTreeMap::new();
        let mut channels = BTreeMap::new();
        let def = ChannelConfig::default();
        raw_json.insert(
            "ch000".to_string(),
            serde_json::to_value(&def).unwrap_or_default(),
        );
        channels.insert("ch000".to_string(), def);
        Self { raw_json, channels }
    }
}

impl ChannelStore {
    pub fn load_from_dir(dir: &Path) -> Self {
        let mut store = Self::default();
        let default_path = dir.join("default.config.json");
        if let Ok(text) = fs::read_to_string(&default_path) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Ok(ch) = serde_json::from_value::<ChannelConfig>(val.clone()) {
                    store.raw_json.insert("ch000".to_string(), val);
                    store.channels.insert("ch000".to_string(), ch);
                }
            }
        }

        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let cfg_path = path.join("config.json");
                    if let Ok(text) = fs::read_to_string(&cfg_path) {
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                            if let Ok(ch) = serde_json::from_value::<ChannelConfig>(val.clone()) {
                                if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                                    store.raw_json.insert(name.to_string(), val);
                                    store.channels.insert(name.to_string(), ch);
                                }
                            }
                        }
                    }
                }
            }
        }
        store
    }

    pub fn default_stage(&self) -> &str {
        self.channels
            .get("ch000")
            .map(|c| c.stage.as_str())
            .unwrap_or("stage:ケロリン町")
    }

    pub fn to_ptree(&self) -> PTree {
        let mut root = PTree::new();
        for (name, val) in &self.raw_json {
            root.push(name.clone(), PTree::from_json_value(val));
        }
        root
    }
}
