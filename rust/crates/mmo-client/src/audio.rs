use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct AudioManager {
    music_paths: BTreeMap<String, PathBuf>,
    se_paths: BTreeMap<String, PathBuf>,
    current_bgm: Option<String>,
    fadeout_timer: f32,
    is_fading_out: bool,
    #[cfg(not(target_arch = "wasm32"))]
    native: Option<NativeAudio>,
}

#[cfg(not(target_arch = "wasm32"))]
struct NativeAudio {
    _stream: rodio::OutputStream,
    handle: rodio::OutputStreamHandle,
    bgm_sink: Option<rodio::Sink>,
}

impl AudioManager {
    pub fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let native = rodio::OutputStream::try_default()
            .ok()
            .map(|(_stream, handle)| NativeAudio {
                _stream,
                handle,
                bgm_sink: None,
            });
        let mut mgr = Self {
            music_paths: BTreeMap::new(),
            se_paths: BTreeMap::new(),
            current_bgm: None,
            fadeout_timer: 0.0,
            is_fading_out: false,
            #[cfg(not(target_arch = "wasm32"))]
            native,
        };
        mgr.init();
        mgr
    }

    pub fn init(&mut self) {
        self.music_paths.clear();
        self.se_paths.clear();
        #[cfg(not(target_arch = "wasm32"))]
        {
            scan_audio_dir("./music", &mut self.music_paths);
            scan_audio_dir("./se", &mut self.se_paths);
        }
    }

    pub fn music_names(&self) -> Vec<String> {
        self.music_paths.keys().cloned().collect()
    }

    pub fn play_bgm(&mut self, name: &str, _crossfade: bool) {
        self.current_bgm = Some(name.to_string());
        self.is_fading_out = false;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = self.music_paths.get(name) else {
                return;
            };
            let Some(nat) = &mut self.native else {
                return;
            };
            if let Some(old) = nat.bgm_sink.take() {
                old.stop();
            }
            if let Ok(file) = std::fs::File::open(path) {
                if let Ok(source) = rodio::Decoder::new(std::io::BufReader::new(file)) {
                    if let Ok(sink) = rodio::Sink::try_new(&nat.handle) {
                        use rodio::Source;
                        sink.append(source.repeat_infinite());
                        sink.set_volume(0.8);
                        nat.bgm_sink = Some(sink);
                    }
                }
            }
        }
    }

    pub fn play_me(&mut self, name: &str) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = self.music_paths.get(name) else {
                return;
            };
            let Some(nat) = &mut self.native else {
                return;
            };
            if let Some(old) = nat.bgm_sink.take() {
                old.stop();
            }
            if let Ok(file) = std::fs::File::open(path) {
                if let Ok(source) = rodio::Decoder::new(std::io::BufReader::new(file)) {
                    if let Ok(sink) = rodio::Sink::try_new(&nat.handle) {
                        sink.append(source);
                        nat.bgm_sink = Some(sink);
                    }
                }
            }
        }
        let _ = name;
    }

    pub fn play_se(&mut self, name: &str) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = self.se_paths.get(name) else {
                return;
            };
            let Some(nat) = &self.native else {
                return;
            };
            if let Ok(file) = std::fs::File::open(path) {
                if let Ok(source) = rodio::Decoder::new(std::io::BufReader::new(file)) {
                    if let Ok(sink) = rodio::Sink::try_new(&nat.handle) {
                        sink.append(source);
                        sink.detach();
                    }
                }
            }
        }
        let _ = name;
    }

    pub fn stop(&mut self, fadeout: bool) {
        if fadeout {
            self.is_fading_out = true;
            self.fadeout_timer = 1.5;
        } else {
            self.is_fading_out = false;
            self.current_bgm = None;
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(nat) = &mut self.native {
                if let Some(sink) = nat.bgm_sink.take() {
                    sink.stop();
                }
            }
        }
    }

    pub fn update(&mut self, dt_sec: f32) {
        if self.is_fading_out {
            self.fadeout_timer -= dt_sec;
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(nat) = &mut self.native {
                if let Some(sink) = &nat.bgm_sink {
                    sink.set_volume((self.fadeout_timer / 1.5).clamp(0.0, 1.0) * 0.8);
                }
            }
            if self.fadeout_timer <= 0.0 {
                self.stop(false);
            }
        }
    }
}

impl Default for AudioManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn scan_audio_dir(dir: &str, out: &mut BTreeMap<String, PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_file() {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if matches!(ext.as_str(), "wav" | "wave" | "ogg" | "mp3") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    out.insert(stem.to_string(), p);
                }
            }
        }
    }
}
