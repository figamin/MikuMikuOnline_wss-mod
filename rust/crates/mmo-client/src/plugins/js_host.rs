use crate::embedded::{MMO_JS, SUGAR_JS};
use crate::plugins::{ExternalCardUi, ExternalUiWidget, PluginAction};
use boa_engine::object::FunctionObjectBuilder;
use boa_engine::{Context, JsArgs, JsResult, JsValue, NativeFunction, Source};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct SharedJsBridge {
    actions: Vec<PluginAction>,
    model_names: Vec<String>,
    music_names: Vec<String>,
    ui_items: Vec<ExternalUiWidget>,
    board_width: f32,
    board_height: f32,
}

pub struct LoadedJsPlugin {
    pub name: String,
    ctx: Context,
    bridge: Rc<RefCell<SharedJsBridge>>,
}

pub struct JsPluginHost {
    pub plugins: Vec<LoadedJsPlugin>,
}

impl JsPluginHost {
    pub fn new() -> Self {
        Self {
            plugins: Vec::new(),
        }
    }

    pub fn load_from_disk(&mut self, dir: &str) {
        self.plugins.clear();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Ok(rd) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in rd.flatten() {
                let p = entry.path();
                if !p.is_dir() {
                    continue;
                }
                let main_js = p.join("main.js");
                if !main_js.is_file() {
                    continue;
                }
                let Ok(src) = std::fs::read_to_string(&main_js) else {
                    continue;
                };
                if let Some((meta_name, is_native)) = parse_metadata(&src) {
                    if is_native {
                        continue;
                    }
                    if let Ok(plug) = create_plugin_runtime(&meta_name, &src) {
                        self.plugins.push(plug);
                    }
                }
            }
        }
        let _ = dir;
    }

    pub fn sync_lists(&mut self, models: &[String], music: &[String]) {
        for p in &mut self.plugins {
            let mut b = p.bridge.borrow_mut();
            b.model_names = models.to_vec();
            b.music_names = music.to_vec();
        }
    }

    pub fn dispatch_receive_json(&mut self, info_json: &str, msg_json: &str) -> Vec<PluginAction> {
        let mut out = Vec::new();
        for p in &mut self.plugins {
            let code = format!(
                "if (typeof Network !== 'undefined' && typeof Network._onReceiveJSON === 'function') {{ Network._onReceiveJSON({}, {}); }}",
                serde_json::to_string(info_json).unwrap_or_else(|_| "\"{}\"".into()),
                serde_json::to_string(msg_json).unwrap_or_else(|_| "\"{}\"".into()),
            );
            let _ = p.ctx.eval(Source::from_bytes(code.as_bytes()));
            out.extend(p.bridge.borrow_mut().actions.drain(..));
        }
        out
    }

    pub fn dispatch_input_enter(&mut self, text: &str) -> Vec<PluginAction> {
        let mut out = Vec::new();
        for p in &mut self.plugins {
            let code = format!(
                "if (typeof InputBox !== 'undefined' && typeof InputBox.onEnter === 'function') {{ InputBox.onEnter({}); }}",
                serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into()),
            );
            let _ = p.ctx.eval(Source::from_bytes(code.as_bytes()));
            out.extend(p.bridge.borrow_mut().actions.drain(..));
        }
        out
    }

    pub fn dispatch_player_event(&mut self, event: &str, user_id: u32, name: &str) -> Vec<PluginAction> {
        let mut out = Vec::new();
        for p in &mut self.plugins {
            let code = format!(
                "if (typeof Player !== 'undefined' && typeof Player.{0} === 'function') {{ Player.{0}({{ id: function(){{return {1};}}, name: function(){{return {2};}}, trip: function(){{return undefined;}}, login: function(){{return true;}}, channel: function(){{return 0;}}, setBalloonContent: function(){{}}, position: function(){{return {{x:0,y:0,z:0}};}} }}); }}",
                event,
                user_id,
                serde_json::to_string(name).unwrap_or_else(|_| "\"\"".into()),
            );
            let _ = p.ctx.eval(Source::from_bytes(code.as_bytes()));
            out.extend(p.bridge.borrow_mut().actions.drain(..));
        }
        out
    }

    pub fn card_uis(&self) -> Vec<ExternalCardUi> {
        self.plugins
            .iter()
            .filter_map(|p| {
                let b = p.bridge.borrow();
                if b.ui_items.is_empty() {
                    None
                } else {
                    Some(ExternalCardUi {
                        title: p.name.clone(),
                        visible: true,
                        width: b.board_width.max(200.0),
                        height: b.board_height.max(120.0),
                        items: b.ui_items.clone(),
                    })
                }
            })
            .collect()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_metadata(src: &str) -> Option<(String, bool)> {
    let start = src.find("/***MetaData***")?;
    let end = src.find("***MetaData***/")?;
    if start >= end {
        return None;
    }
    let json_str = &src[start + "/***MetaData***".len()..end];
    let val: serde_json::Value = serde_json::from_str(json_str).ok()?;
    let name = val.get("name").and_then(|v| v.as_str())?.to_string();
    let is_native = val
        .get("native")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.is_empty());
    Some((name, is_native))
}

#[cfg(not(target_arch = "wasm32"))]
fn create_plugin_runtime(name: &str, script_src: &str) -> Result<LoadedJsPlugin, String> {
    let mut ctx = Context::default();
    let bridge = Rc::new(RefCell::new(SharedJsBridge {
        board_width: 240.0,
        board_height: 140.0,
        ..Default::default()
    }));

    // Register host bridge functions via a single `__mmo_call(op, arg)` native hook
    let bridge_c = bridge.clone();
    let native_fn = unsafe {
        NativeFunction::from_closure(move |_this, args, ctx| -> JsResult<JsValue> {
            let op = args.get_or_undefined(0).to_string(ctx)?.to_std_string_escaped();
            let a1 = args.get_or_undefined(1).to_string(ctx)?.to_std_string_escaped();
            let mut b = bridge_c.borrow_mut();
            match op.as_str() {
                "print" => tracing::info!("[Plugin JS] {}", a1),
                "sendJSON" => b.actions.push(PluginAction::SendJson(a1)),
                "updateName" => b.actions.push(PluginAction::UpdateName(a1)),
                "updateTrip" => b.actions.push(PluginAction::UpdateTrip(a1)),
                "updateModelName" => b.actions.push(PluginAction::UpdateModelName(a1)),
                "escape" => b.actions.push(PluginAction::EscapePlayer),
                "playMotion" => b.actions.push(PluginAction::PlayMotion { name: a1, is_loop: false }),
                "stopMotion" => b.actions.push(PluginAction::StopMotion),
                "playBGM" => b.actions.push(PluginAction::PlayBgm { name: a1, crossfade: true }),
                "stopBGM" => b.actions.push(PluginAction::StopBgm { fadeout: true }),
                "addLabel" => b.ui_items.push(ExternalUiWidget::Label { text: a1 }),
                "addButton" => {
                    let id = b.ui_items.len();
                    b.ui_items.push(ExternalUiWidget::Button { id, text: a1 });
                }
                _ => {}
            }
            Ok(JsValue::undefined())
        })
    };

    let func_obj = FunctionObjectBuilder::new(ctx.realm(), native_fn)
        .name("__mmo_call")
        .length(2)
        .build();
    let _ = ctx.global_object().set(
        boa_engine::js_string!("__mmo_call"),
        func_obj,
        false,
        &mut ctx,
    );

    let shim = r#"
        var global = globalThis;
        var Script = {
            print: function(t) { __mmo_call("print", String(t)); },
            info: function() { return "{}"; },
            setTimeout: function() { return 0; },
            setInterval: function() { return 0; },
            clearTimeout: function() {},
            clearInterval: function() {}
        };
        var Network = { _sendJSONAll: function(j) { __mmo_call("sendJSON", j); } };
        var Player = {
            all: function() { return []; },
            getFromId: function() { return null; },
            escape: function() { __mmo_call("escape", ""); },
            playMotion: function(n) { __mmo_call("playMotion", n); },
            stopMotion: function() { __mmo_call("stopMotion", ""); }
        };
        var Model = { all: function() { return []; }, rebuild: function() {} };
        var Account = {
            id: function() { return 0; },
            updateName: function(n) { __mmo_call("updateName", n); },
            updateTrip: function(t) { __mmo_call("updateTrip", t); },
            updateModelName: function(m) { __mmo_call("updateModelName", m); }
        };
        var Music = {
            all: function() { return []; },
            play: function(n) { __mmo_call("playBGM", n); },
            stop: function() { __mmo_call("stopBGM", ""); },
            playME: function(n) { __mmo_call("playBGM", n); },
            rebuild: function() {}
        };
        var InputBox = {};
        var Screen = { width: function() { return 1280; }, height: function() { return 720; } };
        var UI = {
            DOCKING_TOP: 1, DOCKING_LEFT: 2, DOCKING_RIGHT: 4, DOCKING_BOTTOM: 8,
            _Board: function() { this.addChild = function() {}; },
            _Button: function() { __mmo_call("addButton", this.text || "Button"); },
            _Label: function() { __mmo_call("addLabel", this.text || ""); },
            _List: function() {
                this.items = [];
                this.clearItems = function() { this.items = []; };
                this.addItem = function(it) { this.items.push(it); if (it && it.text) __mmo_call("addLabel", it.text); };
            },
            _Group: function() { this.addChild = function() {}; },
            _Custom: function() {}
        };
        var Card = { board: new UI._Board(), localStorage: {} };
    "#;

    let _ = ctx.eval(Source::from_bytes(shim.as_bytes()));
    let _ = ctx.eval(Source::from_bytes(SUGAR_JS.as_bytes()));
    let _ = ctx.eval(Source::from_bytes(MMO_JS.as_bytes()));
    if let Err(e) = ctx.eval(Source::from_bytes(script_src.as_bytes())) {
        return Err(e.to_string());
    }

    Ok(LoadedJsPlugin {
        name: name.to_string(),
        ctx,
        bridge,
    })
}
