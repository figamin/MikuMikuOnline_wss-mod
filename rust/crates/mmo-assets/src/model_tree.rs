use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub enum MotionSpec {
    Single(String),
    Chain {
        /// `"el"` (end-loop) or `"ch"` (chain once)
        mode: String,
        files: Vec<String>,
    },
}

#[derive(Debug, Clone)]
pub struct ModelEntry {
    pub name: String,
    pub model_path: PathBuf,
    pub dir_path: PathBuf,
    pub info: Value,
    pub height: f32,
    pub shadow_size: f32,
    pub map_scale: f32,
    pub min_height: f32,
    pub start_points: Vec<[f32; 3]>,
    pub motions: HashMap<String, MotionSpec>,
    pub motion_allocation: HashMap<String, String>,
}

#[derive(Debug, Clone, Default)]
pub struct ModelCatalog {
    pub entries: BTreeMap<String, ModelEntry>,
    pub model_names: Vec<String>,
}

impl ModelCatalog {
    pub fn scan(models_dir: &Path, default_info_json: &str) -> Self {
        let default_val: Value =
            serde_json::from_str(default_info_json).unwrap_or(Value::Object(Default::default()));
        let mut catalog = Self::default();
        if models_dir.is_dir() {
            scan_dir(models_dir, &default_val, &mut catalog);
        }
        catalog.model_names = catalog.entries.keys().cloned().collect();
        catalog
    }

    /// Resolve hierarchical colon-separated model name matching `ResourceManager::NameToFullPath`.
    pub fn resolve<'a>(&'a self, name: &str) -> Option<&'a ModelEntry> {
        if let Some(exact) = self.entries.get(name) {
            return Some(exact);
        }
        // Prefix search: e.g., "stage:ケロリン町" matches "stage:ケロリン町:..."
        let prefix = format!("{}:", name);
        if let Some((_, e)) = self.entries.iter().find(|(k, _)| k.starts_with(&prefix)) {
            return Some(e);
        }
        // Walk up parent segments separated by ':'
        let mut cur = name;
        while let Some(pos) = cur.rfind(':') {
            cur = &cur[..pos];
            let pfx = format!("{}:", cur);
            if let Some(exact) = self.entries.get(cur) {
                return Some(exact);
            }
            if let Some((_, e)) = self.entries.iter().find(|(k, _)| k.starts_with(&pfx)) {
                return Some(e);
            }
        }
        None
    }
}

fn scan_dir(dir: &Path, default_val: &Value, catalog: &mut ModelCatalog) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let info_path = p.join("info.json");
        if info_path.is_file() {
            let mut model_path: Option<PathBuf> = None;
            if let Ok(files) = std::fs::read_dir(&p) {
                for f in files.flatten() {
                    let fp = f.path();
                    let ext = fp
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|s| s.to_ascii_lowercase())
                        .unwrap_or_default();
                    if matches!(ext.as_str(), "pmx" | "pmd" | "x" | "mv1") {
                        let take = match (&model_path, ext.as_str()) {
                            (None, _) => true,
                            (Some(prev), "pmx")
                                if prev.extension().and_then(|e| e.to_str()) == Some("pmd") =>
                            {
                                true
                            }
                            _ => false,
                        };
                        if take {
                            model_path = Some(fp);
                        }
                    }
                }
            }

            if let Some(mp) = model_path {
                if let Ok(text) = std::fs::read_to_string(&info_path) {
                    if let Ok(mut info) = serde_json::from_str::<Value>(&text) {
                        merge_json(&mut info, default_val);
                        if let Some(name) = info
                            .get("name")
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                        {
                            if !name.is_empty() {
                                let entry = build_model_entry(name.clone(), mp, p, info);
                                catalog.entries.insert(name, entry);
                            }
                        }
                    }
                }
            }
        } else {
            scan_dir(&p, default_val, catalog);
        }
    }
}

fn build_model_entry(name: String, model_path: PathBuf, dir_path: PathBuf, info: Value) -> ModelEntry {
    let height = info
        .pointer("/character/height")
        .and_then(|v| v.as_f64())
        .unwrap_or(1.58) as f32;
    let shadow_size = info
        .pointer("/character/shadow_size")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.35) as f32;
    let map_scale = info
        .get("scale")
        .and_then(|v| v.as_f64())
        .unwrap_or(20.0) as f32;
    let min_height = info
        .get("min_height")
        .and_then(|v| v.as_f64())
        .unwrap_or(-200.0) as f32;

    let mut start_points = Vec::new();
    if let Some(arr) = info.pointer("/stage/start_points").and_then(|v| v.as_array()) {
        for pt in arr {
            let x = pt.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let y = pt.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let z = pt.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            start_points.push([x, y, z]);
        }
    }
    if start_points.is_empty() {
        start_points.push([0.0, 0.0, 0.0]);
    }

    let mut motions = HashMap::new();
    if let Some(obj) = info.pointer("/character/motions").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                motions.insert(k.clone(), MotionSpec::Single(s.to_string()));
            } else if let Some(mobj) = v.as_object() {
                let mode = mobj
                    .get("type")
                    .and_then(|t| t.as_str())
                    .unwrap_or("ch")
                    .to_string();
                let mut files = Vec::new();
                let mut idx = 0usize;
                while let Some(f) = mobj.get(&idx.to_string()).and_then(|s| s.as_str()) {
                    if f.is_empty() {
                        break;
                    }
                    files.push(f.to_string());
                    idx += 1;
                }
                if !files.is_empty() {
                    motions.insert(k.clone(), MotionSpec::Chain { mode, files });
                }
            }
        }
    }

    let mut motion_allocation = HashMap::new();
    if let Some(obj) = info
        .pointer("/character/motion_allocation")
        .and_then(|v| v.as_object())
    {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                motion_allocation.insert(k.clone(), s.to_string());
            }
        }
    }

    ModelEntry {
        name,
        model_path,
        dir_path,
        info,
        height,
        shadow_size,
        map_scale,
        min_height,
        start_points,
        motions,
        motion_allocation,
    }
}

fn merge_json(dst: &mut Value, src: &Value) {
    let (Some(d), Some(s)) = (dst.as_object_mut(), src.as_object()) else {
        return;
    };
    for (k, v) in s {
        match d.get_mut(k) {
            Some(existing) if existing.is_object() && v.is_object() => merge_json(existing, v),
            None => {
                d.insert(k.clone(), v.clone());
            }
            _ => {}
        }
    }
}
