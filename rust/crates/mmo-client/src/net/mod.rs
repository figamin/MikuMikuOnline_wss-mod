#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(target_arch = "wasm32")]
mod web;

use mmo_protocol::{PTree, Packet};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetStatus {
    Standby,
    Connecting,
    Ready,
    Error,
    ErrorCrowded,
    ErrorNoStage,
    ErrorVersion,
}

#[derive(Debug, Clone)]
pub struct WarpPoint {
    pub position: [f32; 3],
    pub channel: u8,
    pub name: String,
    pub destination: Option<[f32; 3]>,
}

#[derive(Debug, Clone)]
pub struct ChannelInfo {
    pub id: u8,
    pub name: String,
    pub stage: String,
    pub warp_points: Vec<WarpPoint>,
}

#[derive(Debug, Clone)]
pub enum NetEvent {
    Packet(Packet),
    HandshakeUserId(u32),
    Disconnected(String),
}

pub struct NetClient {
    #[cfg(not(target_arch = "wasm32"))]
    inner: native::NativeNetClient,
    #[cfg(target_arch = "wasm32")]
    inner: web::WebNetClient,
}

impl NetClient {
    #[allow(unused_variables)]
    pub fn connect(
        host: &str,
        tcp_port: u16,
        ws_port: u16,
        udp_port: u16,
        public_key_der: Vec<u8>,
        private_key_der: Vec<u8>,
    ) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let inner = native::NativeNetClient::connect(
            host,
            tcp_port,
            ws_port,
            udp_port,
            public_key_der,
            private_key_der,
        );
        #[cfg(target_arch = "wasm32")]
        let inner = web::WebNetClient::connect(
            host,
            ws_port,
            udp_port,
            public_key_der,
            private_key_der,
        );
        Self { inner }
    }

    pub fn send(&self, pkt: Packet) {
        self.inner.send(pkt);
    }

    pub fn poll_events(&self) -> Vec<NetEvent> {
        self.inner.poll_events()
    }

    pub fn read_byte_average(&self) -> f64 {
        self.inner.read_byte_average()
    }

    pub fn write_byte_average(&self) -> f64 {
        self.inner.write_byte_average()
    }

    pub fn close(&self) {
        self.inner.close();
    }
}

pub struct CommandManager {
    pub client: Option<NetClient>,
    pub status: NetStatus,
    pub user_id: u32,
    pub channels: BTreeMap<u8, ChannelInfo>,
    pub error_message: String,
}

impl Default for CommandManager {
    fn default() -> Self {
        Self {
            client: None,
            status: NetStatus::Standby,
            user_id: 0,
            channels: BTreeMap::new(),
            error_message: String::new(),
        }
    }
}

impl CommandManager {
    pub fn reset_offline_sandbox(&mut self, stage: &str) {
        self.client = None;
        self.status = NetStatus::Ready;
        self.user_id = 1;
        self.channels.clear();
        self.channels.insert(
            0,
            ChannelInfo {
                id: 0,
                name: "Local Sandbox".into(),
                stage: stage.to_string(),
                warp_points: Vec::new(),
            },
        );
    }

    pub fn connect(
        &mut self,
        host: &str,
        tcp_port: u16,
        ws_port: u16,
        udp_port: u16,
        pub_der: Vec<u8>,
        priv_der: Vec<u8>,
    ) {
        self.disconnect();
        self.status = NetStatus::Connecting;
        self.user_id = 0;
        self.channels.clear();
        self.error_message.clear();
        self.client = Some(NetClient::connect(
            host, tcp_port, ws_port, udp_port, pub_der, priv_der,
        ));
    }

    pub fn disconnect(&mut self) {
        if let Some(c) = self.client.take() {
            c.close();
        }
        self.status = NetStatus::Standby;
    }

    pub fn send(&self, pkt: Packet) {
        if let Some(c) = &self.client {
            c.send(pkt);
        }
    }

    pub fn send_json(&self, json: &str) {
        if !json.is_empty() {
            self.send(Packet::ServerReceiveJSON {
                json: json.to_string(),
            });
        }
    }

    pub fn read_byte_average(&self) -> f64 {
        self.client.as_ref().map_or(0.0, |c| c.read_byte_average())
    }

    pub fn write_byte_average(&self) -> f64 {
        self.client.as_ref().map_or(0.0, |c| c.write_byte_average())
    }

    pub fn poll_packets(&mut self) -> Vec<Packet> {
        let Some(c) = &self.client else {
            return Vec::new();
        };
        let events = c.poll_events();
        let mut packets = Vec::with_capacity(events.len());
        let skip_excess_pos = events.len() > 40;
        for ev in events {
            match ev {
                NetEvent::HandshakeUserId(uid) => {
                    self.user_id = uid;
                }
                NetEvent::Disconnected(reason) => {
                    self.status = NetStatus::Error;
                    self.error_message = reason;
                }
                NetEvent::Packet(pkt) => {
                    if skip_excess_pos && matches!(pkt, Packet::ClientUpdatePlayerPosition { .. }) {
                        continue;
                    }
                    match &pkt {
                        Packet::ClientReceiveServerCrowdedError => {
                            self.status = NetStatus::ErrorCrowded;
                        }
                        Packet::ClientReceiveUnsupportVersionError { .. } => {
                            self.status = NetStatus::ErrorVersion;
                        }
                        Packet::FatalConnectionError | Packet::UserFatalConnectionError { .. } => {
                            self.status = NetStatus::Error;
                        }
                        Packet::ClientReceiveFullServerInfo { archive_text } => {
                            if let Ok(pt) = PTree::from_boost_text_archive(archive_text) {
                                self.parse_channels(&pt);
                                self.status = NetStatus::Ready;
                            }
                        }
                        _ => {}
                    }
                    packets.push(pkt);
                }
            }
        }
        packets
    }

    fn parse_channels(&mut self, pt: &PTree) {
        self.channels.clear();
        if let Some(ch_tree) = pt.get_child("channels") {
            for (key, val) in &ch_tree.children {
                let id: u8 = key.get(2..).and_then(|s| s.parse().ok()).unwrap_or(0);
                let name = val.get_str("name").unwrap_or("Channel").to_string();
                let stage = val.get_str("stage").unwrap_or("stage:ケロリン町").to_string();
                let mut warp_points = Vec::new();
                if let Some(wps) = val.get_child("warp_points") {
                    for (_, wp) in &wps.children {
                        let ch = wp
                            .get_str("channel")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0);
                        let px = wp.get_str("position.x").and_then(|s| s.parse().ok()).unwrap_or(0.0);
                        let py = wp.get_str("position.y").and_then(|s| s.parse().ok()).unwrap_or(0.0);
                        let pz = wp.get_str("position.z").and_then(|s| s.parse().ok()).unwrap_or(0.0);
                        let destination = wp.get_child("destination").filter(|d| !d.children.is_empty()).map(|_| {
                            [
                                wp.get_str("destination.x").and_then(|s| s.parse().ok()).unwrap_or(0.0),
                                wp.get_str("destination.y").and_then(|s| s.parse().ok()).unwrap_or(0.0),
                                wp.get_str("destination.z").and_then(|s| s.parse().ok()).unwrap_or(0.0),
                            ]
                        });
                        warp_points.push(WarpPoint {
                            position: [px, py, pz],
                            channel: ch,
                            name: String::new(),
                            destination,
                        });
                    }
                }
                self.channels.insert(
                    id,
                    ChannelInfo {
                        id,
                        name,
                        stage,
                        warp_points,
                    },
                );
            }
        }
        if self.channels.is_empty() {
            self.channels.insert(
                0,
                ChannelInfo {
                    id: 0,
                    name: "Main Channel".into(),
                    stage: "stage:ケロリン町".into(),
                    warp_points: Vec::new(),
                },
            );
        }
        // Populate warp point channel names
        let names: BTreeMap<u8, String> = self
            .channels
            .iter()
            .map(|(&k, v)| (k, v.name.clone()))
            .collect();
        for ch in self.channels.values_mut() {
            ch.warp_points.retain(|wp| names.contains_key(&wp.channel));
            for wp in &mut ch.warp_points {
                if let Some(n) = names.get(&wp.channel) {
                    wp.name = n.clone();
                }
            }
        }
    }
}
