use crate::plugins::{BalloonState, ChatMessage, PluginAction, PluginManager};
use serde_json::Value;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn handle_receive_json(
    mgr: &mut PluginManager,
    info_json: &str,
    msg_json: &str,
    players: &HashMap<u32, (String, String)>,
) {
    let info: Value = serde_json::from_str(info_json).unwrap_or(Value::Null);
    let msg: Value = serde_json::from_str(msg_json).unwrap_or(Value::Null);

    if let Some(ty) = msg.get("type").and_then(|v| v.as_str()) {
        if ty != "chat" {
            return;
        }
    }

    let uid: u32 = info
        .get("id")
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse().ok())
                .or_else(|| v.as_u64().map(|n| n as u32))
        })
        .unwrap_or(0);

    let (pname, ptrip) = players
        .get(&uid)
        .cloned()
        .unwrap_or_else(|| (format!("User{}", uid), String::new()));
    let trip_str = if ptrip.is_empty() {
        String::new()
    } else {
        format!(" !{}", ptrip)
    };

    let is_private = msg.get("private").is_some_and(|v| !v.is_null());
    if let Some(body) = msg.get("body").and_then(|v| v.as_str()) {
        if !is_private {
            mgr.chat_log.push(ChatMessage {
                text: format!("{}{}: {}", pname, trip_str, body),
                color: [255, 255, 255, 255],
            });
            if uid > 0 {
                mgr.balloons.insert(
                    uid,
                    BalloonState {
                        text: body.to_string(),
                        remaining_sec: 40.0,
                    },
                );
            }
        } else {
            mgr.chat_log.push(ChatMessage {
                text: format!("(PM) {}{}: {}", pname, trip_str, body),
                color: [135, 206, 235, 255],
            });
        }
    }

    if let Some(sys) = msg.get("system").and_then(|v| v.as_str()) {
        mgr.chat_log.push(ChatMessage {
            text: format!("[SERVER] {}", sys),
            color: [255, 250, 205, 255],
        });
    }

    if mgr.chat_log.len() > 500 {
        let excess = mgr.chat_log.len() - 500;
        mgr.chat_log.drain(..excess);
    }
}

pub fn handle_input_enter(
    mgr: &mut PluginManager,
    text: &str,
    my_id: u32,
    players: &HashMap<u32, (String, String)>,
) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }

    // Dice command: /NdM
    if let Some(rest) = trimmed.strip_prefix('/') {
        let lower = rest.to_ascii_lowercase();
        if let Some(d_pos) = lower.find('d') {
            let left = &lower[..d_pos];
            let right_part = lower[d_pos + 1..].split_whitespace().next().unwrap_or("");
            if !left.is_empty()
                && !right_part.is_empty()
                && left.chars().all(|c| c.is_ascii_digit())
                && right_part.chars().all(|c| c.is_ascii_digit())
            {
                let count = left.parse::<usize>().unwrap_or(1).clamp(1, 50);
                let sides = right_part.parse::<u64>().unwrap_or(6).clamp(1, 10000);
                let mut seed = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(3939);
                let mut rolls = String::new();
                for _ in 0..count {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    let r = ((seed >> 32) % sides) + 1;
                    rolls.push_str(&format!("{}, ", r));
                }
                let body = format!(" [Dice/{}D{}]\n {}", count, sides, rolls);
                let json = serde_json::json!({ "body": body }).to_string();
                mgr.pending_actions.push(PluginAction::SendJson(json));
                return;
            }
        }

        let mut parts = rest.splitn(3, ' ');
        let cmd = parts.next().unwrap_or("");
        let arg1 = parts.next().unwrap_or("").trim();
        let arg2 = parts.next().unwrap_or("").trim();

        match cmd {
            "nick" if !arg1.is_empty() => {
                mgr.pending_actions
                    .push(PluginAction::UpdateName(arg1.to_string()));
            }
            "trip" => {
                mgr.pending_actions
                    .push(PluginAction::UpdateTrip(arg1.to_string()));
            }
            "model" if !arg1.is_empty() => {
                mgr.pending_actions
                    .push(PluginAction::UpdateModelName(format!("char:{}", arg1)));
            }
            "escape" => {
                mgr.pending_actions.push(PluginAction::EscapePlayer);
            }
            "reload" => {
                mgr.pending_actions.push(PluginAction::ReloadAssets);
            }
            "system" if !arg1.is_empty() => {
                let full = if arg2.is_empty() {
                    arg1.to_string()
                } else {
                    format!("{} {}", arg1, arg2)
                };
                let json = serde_json::json!({ "type": "system", "system": full }).to_string();
                mgr.pending_actions.push(PluginAction::SendJson(json));
            }
            "private" if !arg1.is_empty() => {
                if let Some((&target_id, _)) = players.iter().find(|(_, (n, _))| n == arg1) {
                    let json = serde_json::json!({
                        "type": "chat",
                        "private": [my_id, target_id],
                        "body": arg2
                    })
                    .to_string();
                    mgr.pending_actions.push(PluginAction::SendJson(json));
                }
            }
            "dance" => {
                if !arg2.is_empty() {
                    mgr.pending_actions.push(PluginAction::PlayMe(arg2.to_string()));
                }
                if !arg1.is_empty() {
                    mgr.pending_actions.push(PluginAction::PlayMotion {
                        name: arg1.to_string(),
                        is_loop: false,
                    });
                }
            }
            "bgm" if !arg1.is_empty() => {
                mgr.pending_actions.push(PluginAction::PlayBgm {
                    name: arg1.to_string(),
                    crossfade: true,
                });
            }
            _ => {}
        }
        return;
    }

    let json = serde_json::json!({ "type": "chat", "body": text }).to_string();
    mgr.pending_actions.push(PluginAction::SendJson(json));
}
