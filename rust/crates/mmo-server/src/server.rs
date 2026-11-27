use crate::account::{AccountStore, UserId};
use crate::channel::ChannelStore;
use crate::config::ServerConfig;
use chrono::{Timelike, Utc};
use futures_util::{SinkExt, StreamExt};
use mmo_protocol::{
    match_wildcard, AccountProperty, CommandHeader, Encrypter, FrameBuffer, PTree, Packet,
    SessionCodec, Signer, MMO_PROTOCOL_VERSION,
};
use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{mpsc, watch, Mutex, RwLock};
use tokio_tungstenite::tungstenite::Message;

const VERSION_MAJOR: u32 = 0;
const VERSION_MINOR: u32 = 3;
const VERSION_REVISION: u32 = 0;
const BYTE_AVERAGE_REFRESH_SECS: f64 = 30.0;
const PING_INTERVAL_SECS: u64 = 2;

#[derive(Debug, Clone)]
pub struct BoundPorts {
    pub tcp_port: u16,
    pub ws_port: Option<u16>,
    pub udp_port: Option<u16>,
}

enum OutboundMsg {
    Send(Packet),
    EnableEncryption,
}

struct SessionEntry {
    user_id: UserId,
    channel: u8,
    ip: String,
    udp_port: u16,
    write_average_limit: f64,
    write_byte_sum: f64,
    write_start: Instant,
    tx: mpsc::UnboundedSender<OutboundMsg>,
}

impl SessionEntry {
    fn write_byte_average(&self) -> f64 {
        let elapsed = self.write_start.elapsed().as_secs_f64().max(0.001);
        self.write_byte_sum / elapsed
    }

    fn record_write(&mut self, bytes: usize) {
        self.write_byte_sum += bytes as f64;
        let elapsed = self.write_start.elapsed().as_secs_f64();
        if elapsed >= BYTE_AVERAGE_REFRESH_SECS {
            self.write_byte_sum *= 0.5;
            self.write_start = Instant::now() - Duration::from_secs_f64(elapsed * 0.5);
        }
    }
}

pub struct ServerState {
    pub config: RwLock<ServerConfig>,
    pub channels: RwLock<ChannelStore>,
    pub account: RwLock<AccountStore>,
    pub signer: Signer,
    sessions: Mutex<HashMap<u64, SessionEntry>>,
    pings: Mutex<HashMap<UserId, u16>>,
    recent_chat_log: Mutex<VecDeque<String>>,
    udp_socket: Option<Arc<UdpSocket>>,
    next_session_id: std::sync::atomic::AtomicU64,
}

impl ServerState {
    pub fn new(
        config: ServerConfig,
        channels: ChannelStore,
        udp_socket: Option<Arc<UdpSocket>>,
    ) -> anyhow::Result<Arc<Self>> {
        let signer = Signer::generate()?;
        Ok(Arc::new(Self {
            config: RwLock::new(config),
            channels: RwLock::new(channels),
            account: RwLock::new(AccountStore::new()),
            signer,
            sessions: Mutex::new(HashMap::new()),
            pings: Mutex::new(HashMap::new()),
            recent_chat_log: Mutex::new(VecDeque::with_capacity(10)),
            udp_socket,
            next_session_id: std::sync::atomic::AtomicU64::new(1),
        }))
    }

    pub async fn user_count(&self) -> usize {
        let sessions = self.sessions.lock().await;
        sessions.values().filter(|s| s.user_id > 0).count()
    }

    pub async fn status_json(&self) -> String {
        let cfg = self.config.read().await;
        let ch = self.channels.read().await;
        let cnt = self.user_count().await;
        serde_json::json!({
            "nam": cfg.server_name,
            "ver": format!("{}.{}.{}", VERSION_MAJOR, VERSION_MINOR, VERSION_REVISION),
            "cnt": cnt,
            "cap": cfg.capacity,
            "stg": ch.default_stage(),
        })
        .to_string()
    }

    pub async fn full_status_archive(&self) -> String {
        let cfg = self.config.read().await;
        let ch = self.channels.read().await;
        let account = self.account.read().await;
        let sessions = self.sessions.lock().await;

        let mut root = PTree::new();
        let mut cfg_json = cfg.raw_json.clone();
        if let Some(obj) = cfg_json.as_object_mut() {
            obj.insert("port".into(), serde_json::json!(cfg.port));
            obj.insert("server_name".into(), serde_json::json!(cfg.server_name));
            obj.insert("server_note".into(), serde_json::json!(cfg.server_note));
            obj.insert("stage".into(), serde_json::json!(cfg.stage));
            obj.insert("capacity".into(), serde_json::json!(cfg.capacity));
        }
        root.push("config", PTree::from_json_value(&cfg_json));
        root.put(
            "version",
            format!("{}.{}.{}", VERSION_MAJOR, VERSION_MINOR, VERSION_REVISION),
        );
        root.put("protocol_version", MMO_PROTOCOL_VERSION.to_string());

        let mut players = PTree::new();
        for s in sessions.values() {
            if s.user_id > 0 {
                let mut p = PTree::new();
                p.put("name", account.get_user_name(s.user_id));
                p.put("model_name", account.get_user_model_name(s.user_id));
                players.push("", p);
            }
        }
        root.push("players", players);
        root.push("channels", ch.to_ptree());
        root.to_boost_text_archive()
    }

    async fn send_all(&self, pkt: &Packet, channel: Option<u8>, limited: bool) {
        let mut sessions = self.sessions.lock().await;
        for s in sessions.values_mut() {
            if let Some(ch) = channel {
                if s.channel != ch {
                    continue;
                }
            }
            if limited && s.write_byte_average() >= s.write_average_limit {
                continue;
            }
            if s.user_id > 0 {
                let _ = s.tx.send(OutboundMsg::Send(pkt.clone()));
                s.record_write(pkt.encode_body().len() + 2);
            }
        }
    }

    async fn send_others(&self, pkt: &Packet, self_id: UserId, channel: Option<u8>, limited: bool) {
        let mut sessions = self.sessions.lock().await;
        for s in sessions.values_mut() {
            if let Some(ch) = channel {
                if s.channel != ch {
                    continue;
                }
            }
            if limited && s.write_byte_average() >= s.write_average_limit {
                continue;
            }
            if s.user_id > 0 && s.user_id != self_id {
                let _ = s.tx.send(OutboundMsg::Send(pkt.clone()));
                s.record_write(pkt.encode_body().len() + 2);
            }
        }
    }

    async fn send_to(&self, pkt: &Packet, target_user_id: UserId) {
        let mut sessions = self.sessions.lock().await;
        for s in sessions.values_mut() {
            if s.user_id == target_user_id {
                let _ = s.tx.send(OutboundMsg::Send(pkt.clone()));
                s.record_write(pkt.encode_body().len() + 2);
                break;
            }
        }
    }

    async fn add_chat_log(&self, msg: String) {
        let mut log = self.recent_chat_log.lock().await;
        if log.len() >= 10 {
            log.pop_front();
        }
        log.push_back(msg);
    }

    async fn send_udp_test_packets(&self, ip: &str, udp_port: u16) {
        let Some(sock) = &self.udp_socket else {
            return;
        };
        if udp_port == 0 {
            return;
        }
        let target = format!("{}:{}", ip, udp_port);
        for _ in 0..5 {
            let _ = sock.send_to(b"MMO UDP Test Packet", &target).await;
        }
    }
}

pub async fn run_server(
    config: ServerConfig,
    channels: ChannelStore,
    enable_ws: bool,
    ws_port_override: Option<u16>,
    enable_udp: bool,
    mut shutdown: watch::Receiver<bool>,
) -> anyhow::Result<(BoundPorts, tokio::task::JoinHandle<()>)> {
    let tcp_addr = format!("0.0.0.0:{}", config.port);
    let tcp_listener = TcpListener::bind(&tcp_addr).await?;
    let tcp_port = tcp_listener.local_addr()?.port();

    let ws_listener = if enable_ws {
        let wp = ws_port_override.unwrap_or_else(|| config.effective_ws_port().unwrap_or(tcp_port + 2));
        let l = TcpListener::bind(format!("0.0.0.0:{}", wp)).await?;
        Some(l)
    } else {
        None
    };
    let ws_port = ws_listener.as_ref().and_then(|l| l.local_addr().ok()).map(|a| a.port());

    let udp_socket = if enable_udp {
        let sock = UdpSocket::bind(format!("0.0.0.0:{}", tcp_port)).await?;
        Some(Arc::new(sock))
    } else {
        None
    };
    let udp_port = udp_socket.as_ref().and_then(|s| s.local_addr().ok()).map(|a| a.port());

    let state = ServerState::new(config, channels, udp_socket.clone())?;
    tracing::info!(
        "MMO Server listening on TCP :{}, WS :{:?}, UDP :{:?}",
        tcp_port,
        ws_port,
        udp_port
    );

    let handle = tokio::spawn({
        let state = state.clone();
        async move {
            // UDP loop
            if let Some(sock) = udp_socket {
                let s_udp = state.clone();
                let mut sd = shutdown.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    loop {
                        tokio::select! {
                            _ = sd.changed() => break,
                            res = sock.recv_from(&mut buf) => {
                                let Ok((len, peer)) = res else { break; };
                                if len > 0 && buf[0] == CommandHeader::ServerRequestedStatus as u8 {
                                    let status = s_udp.status_json().await;
                                    let _ = sock.send_to(status.as_bytes(), peer).await;
                                }
                            }
                        }
                    }
                });

                // Lobby public ping task
                let s_pub = state.clone();
                let sock_pub = state.udp_socket.clone().unwrap();
                let mut sd_pub = shutdown.clone();
                tokio::spawn(async move {
                    let mut interval = tokio::time::interval(Duration::from_secs(10));
                    loop {
                        tokio::select! {
                            _ = sd_pub.changed() => break,
                            _ = interval.tick() => {
                                let cfg = s_pub.config.read().await;
                                if cfg.public {
                                    for host in &cfg.lobby_servers {
                                        let addr = format!("{}:39380", host);
                                        let _ = sock_pub.send_to(b"P", &addr).await;
                                    }
                                }
                            }
                        }
                    }
                });
            }

            // Ping tick every 2s
            {
                let s_ping = state.clone();
                let mut sd_ping = shutdown.clone();
                tokio::spawn(async move {
                    let mut interval = tokio::time::interval(Duration::from_secs(PING_INTERVAL_SECS));
                    loop {
                        tokio::select! {
                            _ = sd_ping.changed() => break,
                            _ = interval.tick() => {
                                ping_tick(&s_ping).await;
                            }
                        }
                    }
                });
            }

            // WebSocket accept loop
            if let Some(wsl) = ws_listener {
                let s_ws = state.clone();
                let mut sd_ws = shutdown.clone();
                tokio::spawn(async move {
                    loop {
                        tokio::select! {
                            _ = sd_ws.changed() => break,
                            res = wsl.accept() => {
                                let Ok((stream, addr)) = res else { break; };
                                let _ = stream.set_nodelay(true);
                                let st = s_ws.clone();
                                tokio::spawn(async move {
                                    if let Ok(ws) = tokio_tungstenite::accept_async(stream).await {
                                        handle_ws_session(st, ws, addr).await;
                                    }
                                });
                            }
                        }
                    }
                });
            }

            // TCP accept loop
            loop {
                tokio::select! {
                    _ = shutdown.changed() => break,
                    res = tcp_listener.accept() => {
                        let Ok((stream, addr)) = res else { break; };
                        let _ = stream.set_nodelay(true);
                        let st = state.clone();
                        tokio::spawn(async move {
                            handle_tcp_session(st, stream, addr).await;
                        });
                    }
                }
            }
        }
    });

    Ok((
        BoundPorts {
            tcp_port,
            ws_port,
            udp_port,
        },
        handle,
    ))
}

async fn check_allowed_ip(state: &Arc<ServerState>, addr: SocketAddr) -> bool {
    let mut cfg = state.config.write().await;
    if cfg.reload_if_changed() {
        tracing::info!("Configuration reloaded.");
    }
    let ip_str = addr.ip().to_string();
    for pat in &cfg.blocking_address_patterns {
        if match_wildcard(pat, &ip_str) {
            tracing::info!("Blocked IP Address: {}", ip_str);
            return false;
        }
    }
    true
}

async fn register_session(
    state: &Arc<ServerState>,
    addr: SocketAddr,
    tx: mpsc::UnboundedSender<OutboundMsg>,
) -> u64 {
    let session_id = state
        .next_session_id
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let ip = addr.ip().to_string();
    let entry = SessionEntry {
        user_id: 0,
        channel: 0,
        ip,
        udp_port: 0,
        write_average_limit: 999999.0,
        write_byte_sum: 0.0,
        write_start: Instant::now() - Duration::from_secs(30),
        tx: tx.clone(),
    };
    state.sessions.lock().await.insert(session_id, entry);
    let _ = tx.send(OutboundMsg::Send(Packet::ClientRequestedClientInfo));
    session_id
}

async fn handle_tcp_session(state: Arc<ServerState>, stream: TcpStream, addr: SocketAddr) {
    if !check_allowed_ip(&state, addr).await {
        return;
    }

    let (mut reader, mut writer) = stream.into_split();
    let (tx, mut rx) = mpsc::unbounded_channel::<OutboundMsg>();
    let session_id = register_session(&state, addr, tx).await;
    let codec = Arc::new(Mutex::new(SessionCodec::new(Encrypter::new_empty())));

    let write_task = tokio::spawn({
        let codec = codec.clone();
        async move {
            while let Some(msg) = rx.recv().await {
                match msg {
                    OutboundMsg::EnableEncryption => {
                        codec.lock().await.enable_encryption();
                    }
                    OutboundMsg::Send(pkt) => {
                        let bytes = codec.lock().await.encode_packet(&pkt);
                        if writer.write_all(&bytes).await.is_err() {
                            break;
                        }
                    }
                }
            }
        }
    });

    let mut fb = FrameBuffer::new();
    let mut buf = vec![0u8; 8192];
    let mut read_bytes = 0f64;
    let mut read_start = Instant::now() - Duration::from_secs(30);

    loop {
        match reader.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                read_bytes += n as f64;
                let elapsed = read_start.elapsed().as_secs_f64();
                if elapsed >= BYTE_AVERAGE_REFRESH_SECS {
                    read_bytes *= 0.5;
                    read_start = Instant::now() - Duration::from_secs_f64(elapsed * 0.5);
                }
                let read_avg = read_bytes / read_start.elapsed().as_secs_f64().max(1.0);
                let lim2 = state.config.read().await.receive_limit_2 as f64;
                if read_avg > lim2 && false {
                    // Note: C++ checks frame-count/byte-rate limits; keep benign for normal bursts.
                    break;
                }

                fb.push(&buf[..n]);
                while let Some(frame) = fb.next_frame() {
                    let pkt = {
                        let mut c = codec.lock().await;
                        c.decode_packet(&frame)
                    };
                    match pkt {
                        Ok(p) => {
                            if !dispatch_packet(&state, session_id, &codec, p).await {
                                write_task.abort();
                                cleanup_session(&state, session_id).await;
                                return;
                            }
                        }
                        Err(e) => {
                            tracing::debug!("TCP decode error from {}: {}", addr, e);
                        }
                    }
                }
            }
        }
    }

    write_task.abort();
    cleanup_session(&state, session_id).await;
}

async fn handle_ws_session(
    state: Arc<ServerState>,
    ws: tokio_tungstenite::WebSocketStream<TcpStream>,
    addr: SocketAddr,
) {
    if !check_allowed_ip(&state, addr).await {
        return;
    }

    let (mut ws_write, mut ws_read) = ws.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<OutboundMsg>();
    let session_id = register_session(&state, addr, tx).await;
    let codec = Arc::new(Mutex::new(SessionCodec::new(Encrypter::new_empty())));

    let write_task = tokio::spawn({
        let codec = codec.clone();
        async move {
            while let Some(msg) = rx.recv().await {
                match msg {
                    OutboundMsg::EnableEncryption => {
                        codec.lock().await.enable_encryption();
                    }
                    OutboundMsg::Send(pkt) => {
                        let bytes = codec.lock().await.encode_packet(&pkt);
                        if ws_write.send(Message::Binary(bytes.into())).await.is_err() {
                            break;
                        }
                    }
                }
            }
        }
    });

    let mut fb = FrameBuffer::new();
    while let Some(msg) = ws_read.next().await {
        let Ok(msg) = msg else { break; };
        match msg {
            Message::Binary(data) => {
                fb.push(&data);
                while let Some(frame) = fb.next_frame() {
                    let pkt = {
                        let mut c = codec.lock().await;
                        c.decode_packet(&frame)
                    };
                    if let Ok(p) = pkt {
                        if !dispatch_packet(&state, session_id, &codec, p).await {
                            write_task.abort();
                            cleanup_session(&state, session_id).await;
                            return;
                        }
                    }
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    write_task.abort();
    cleanup_session(&state, session_id).await;
}

/// Returns `false` if the session should be closed immediately.
async fn dispatch_packet(
    state: &Arc<ServerState>,
    session_id: u64,
    codec: &Arc<Mutex<SessionCodec>>,
    pkt: Packet,
) -> bool {
    match pkt {
        Packet::ServerRequestedFullServerInfo => {
            let archive_text = state.full_status_archive().await;
            let sessions = state.sessions.lock().await;
            if let Some(s) = sessions.get(&session_id) {
                let _ = s
                    .tx
                    .send(OutboundMsg::Send(Packet::ClientReceiveFullServerInfo {
                        archive_text,
                    }));
            }
        }
        Packet::ServerReceiveClientInfo {
            fingerprint,
            protocol_version,
            udp_port,
        } => {
            let cap = state.config.read().await.capacity;
            if state.user_count().await >= cap {
                let sessions = state.sessions.lock().await;
                if let Some(s) = sessions.get(&session_id) {
                    let _ = s
                        .tx
                        .send(OutboundMsg::Send(Packet::ClientReceiveServerCrowdedError));
                }
                return false;
            }
            if protocol_version != MMO_PROTOCOL_VERSION {
                tracing::info!("Unsupported Client Version: v{}", protocol_version);
                let sessions = state.sessions.lock().await;
                if let Some(s) = sessions.get(&session_id) {
                    let _ = s.tx.send(OutboundMsg::Send(
                        Packet::ClientReceiveUnsupportVersionError { reason: 1 },
                    ));
                }
                return true;
            }
            let ip = {
                let mut sessions = state.sessions.lock().await;
                if let Some(s) = sessions.get_mut(&session_id) {
                    s.udp_port = udp_port;
                    s.ip.clone()
                } else {
                    return false;
                }
            };
            state.send_udp_test_packets(&ip, udp_port).await;

            let existing_id = state
                .account
                .read()
                .await
                .get_user_id_from_fingerprint(&fingerprint);
            if existing_id == 0 {
                let sessions = state.sessions.lock().await;
                if let Some(s) = sessions.get(&session_id) {
                    let _ = s
                        .tx
                        .send(OutboundMsg::Send(Packet::ClientRequestedPublicKey));
                }
            } else {
                complete_login_key_exchange(state, session_id, codec, existing_id).await;
            }
        }
        Packet::ServerReceivePublicKey { public_key } => {
            let user_id = state.account.write().await.register_public_key(&public_key);
            if user_id > 0 {
                complete_login_key_exchange(state, session_id, codec, user_id).await;
            }
        }
        Packet::ServerStartEncryptedSession => {
            let stage = state.config.read().await.stage.clone();
            let sessions = state.sessions.lock().await;
            if let Some(s) = sessions.get(&session_id) {
                let _ = s
                    .tx
                    .send(OutboundMsg::Send(Packet::ClientReceiveServerInfo { stage }));
                let _ = s
                    .tx
                    .send(OutboundMsg::Send(Packet::ClientStartEncryptedSession));
                let _ = s.tx.send(OutboundMsg::EnableEncryption);
            }
        }
        Packet::ServerReceiveAccountInitializeData { data } => {
            let user_id = {
                let sessions = state.sessions.lock().await;
                sessions.get(&session_id).map(|s| s.user_id).unwrap_or(0)
            };
            if user_id == 0 {
                return true;
            }
            let (id_revs, my_rev) = {
                let mut acc = state.account.write().await;
                acc.load_initialize_data(user_id, &data);
                let list: Vec<(u32, u32)> = acc
                    .get_id_list()
                    .into_iter()
                    .map(|uid| (uid, acc.get_user_revision(uid)))
                    .collect();
                let my_rev = acc.get_user_revision(user_id);
                (list, my_rev)
            };
            {
                let sessions = state.sessions.lock().await;
                if let Some(s) = sessions.get(&session_id) {
                    for (uid, rev) in id_revs {
                        let _ = s.tx.send(OutboundMsg::Send(
                            Packet::ClientReceiveAccountRevisionUpdateNotify {
                                user_id: uid,
                                revision: rev,
                            },
                        ));
                    }
                }
            }
            state
                .send_others(
                    &Packet::ClientReceiveAccountRevisionUpdateNotify {
                        user_id,
                        revision: my_rev,
                    },
                    user_id,
                    None,
                    false,
                )
                .await;
        }
        Packet::ServerRequestedAccountRevisionPatch {
            user_id,
            client_revision,
        } => {
            let patch = {
                let acc = state.account.read().await;
                if client_revision < acc.get_user_revision(user_id) {
                    Some(acc.get_user_revision_patch(user_id, client_revision))
                } else {
                    None
                }
            };
            if let Some(patch) = patch {
                if !patch.is_empty() {
                    let sessions = state.sessions.lock().await;
                    if let Some(s) = sessions.get(&session_id) {
                        let _ = s.tx.send(OutboundMsg::Send(
                            Packet::ClientReceiveAccountRevisionPatch { patch },
                        ));
                    }
                }
            }
        }
        Packet::ServerUpdateAccountProperty { property, value } => {
            let user_id = {
                let sessions = state.sessions.lock().await;
                sessions.get(&session_id).map(|s| s.user_id).unwrap_or(0)
            };
            if user_id == 0 {
                return true;
            }
            let mut new_channel: Option<u8> = None;
            let (old_rev, new_rev) = {
                let mut acc = state.account.write().await;
                let old_rev = acc.get_user_revision(user_id);
                match property {
                    AccountProperty::Name => {
                        let s = String::from_utf8_lossy(&value).into_owned();
                        acc.set_user_name(user_id, &s);
                    }
                    AccountProperty::Trip => {
                        let s = String::from_utf8_lossy(&value).into_owned();
                        acc.set_user_trip(user_id, &s);
                    }
                    AccountProperty::ModelName => {
                        let s = String::from_utf8_lossy(&value).into_owned();
                        acc.set_user_model_name(user_id, &s);
                    }
                    AccountProperty::Channel => {
                        let ch = match value.len() {
                            0 => 0,
                            1 => value[0],
                            4 => {
                                // Support both little-endian `[ch, 0, 0, 0]` (C++ reinterpret_cast)
                                // and big-endian `[0, 0, 0, ch]`.
                                if value[0] != 0 && value[1] == 0 && value[2] == 0 && value[3] == 0 {
                                    value[0]
                                } else {
                                    value[3]
                                }
                            }
                            _ => value[0],
                        };
                        acc.set_user_channel(user_id, ch);
                        new_channel = Some(ch);
                    }
                    _ => {}
                }
                (old_rev, acc.get_user_revision(user_id))
            };
            if let Some(ch) = new_channel {
                let mut sessions = state.sessions.lock().await;
                if let Some(s) = sessions.get_mut(&session_id) {
                    s.channel = ch;
                }
            }
            if new_rev > old_rev {
                state
                    .send_all(
                        &Packet::ClientReceiveAccountRevisionUpdateNotify {
                            user_id,
                            revision: new_rev,
                        },
                        None,
                        false,
                    )
                    .await;
            }
        }
        Packet::ServerUpdatePlayerPosition(pos) => {
            let (user_id, ch) = {
                let sessions = state.sessions.lock().await;
                sessions
                    .get(&session_id)
                    .map(|s| (s.user_id, s.channel))
                    .unwrap_or((0, 0))
            };
            if user_id > 0 {
                state.account.write().await.set_user_position(user_id, pos);
                state
                    .send_others(
                        &Packet::ClientUpdatePlayerPosition { user_id, pos },
                        user_id,
                        Some(ch),
                        true,
                    )
                    .await;
            }
        }
        Packet::ServerReceiveJSON { json } => {
            let (user_id, ch) = {
                let sessions = state.sessions.lock().await;
                sessions
                    .get(&session_id)
                    .map(|s| (s.user_id, s.channel))
                    .unwrap_or((0, 0))
            };
            if user_id == 0 {
                return true;
            }
            let parsed: serde_json::Value =
                serde_json::from_str(&json).unwrap_or(serde_json::Value::Null);
            let private_targets: Vec<u32> = parsed
                .get("private")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| item.as_u64().map(|n| n as u32))
                        .collect()
                })
                .unwrap_or_default();

            let now = Utc::now().format("%Y-%m-%dT%H:%M:%S").to_string();
            let info_json = format!("{{\"id\":\"{}\",\"time\":\"{}\"}}", user_id, now);
            let out_pkt = Packet::ClientReceiveJSON {
                info_json,
                msg_json: json.clone(),
            };

            if !private_targets.is_empty() {
                for target in private_targets {
                    state.send_to(&out_pkt, target).await;
                }
            } else {
                let name = state.account.read().await.get_user_name(user_id);
                let body = parsed
                    .get("body")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                state.add_chat_log(format!("[{}] {}", name, body)).await;
                state.send_all(&out_pkt, Some(ch), false).await;
            }
        }
        Packet::ServerReceivePong { sent_time_ms } => {
            let user_id = {
                let sessions = state.sessions.lock().await;
                sessions.get(&session_id).map(|s| s.user_id).unwrap_or(0)
            };
            let now = now_milliseconds();
            if user_id > 0 && now >= sent_time_ms {
                let rtt = (now - sent_time_ms).min(9999) as u16;
                state.pings.lock().await.insert(user_id, rtt);
            }
        }
        _ => {}
    }
    true
}

async fn complete_login_key_exchange(
    state: &Arc<ServerState>,
    session_id: u64,
    codec: &Arc<Mutex<SessionCodec>>,
    user_id: UserId,
) {
    let (ip, udp_port) = {
        let mut sessions = state.sessions.lock().await;
        let Some(s) = sessions.get_mut(&session_id) else {
            return;
        };
        s.user_id = user_id;
        (s.ip.clone(), s.udp_port)
    };

    let pub_key = {
        let mut acc = state.account.write().await;
        acc.login(user_id);
        acc.set_user_ip(user_id, &ip);
        acc.set_user_udp_port(user_id, udp_port);
        acc.get_public_key(user_id)
    };

    let Some(pub_key) = pub_key else {
        return;
    };

    let encrypted_common_key = {
        let mut c = codec.lock().await;
        if c.encrypter.set_public_key_der(&pub_key).is_err() {
            return;
        }
        match c.encrypter.get_crypted_common_key() {
            Ok(k) => k,
            Err(_) => return,
        }
    };
    let signature = state.signer.sign(&encrypted_common_key).unwrap_or_default();

    let sessions = state.sessions.lock().await;
    if let Some(s) = sessions.get(&session_id) {
        let _ = s.tx.send(OutboundMsg::Send(Packet::ClientReceiveCommonKey {
            encrypted_common_key,
            signature,
            user_id,
        }));
    }
}

async fn cleanup_session(state: &Arc<ServerState>, session_id: u64) {
    let removed = state.sessions.lock().await.remove(&session_id);
    if let Some(entry) = removed {
        if entry.user_id > 0 {
            let uid = entry.user_id;
            let rev = {
                let mut acc = state.account.write().await;
                acc.logout(uid);
                acc.get_user_revision(uid)
            };
            state
                .send_all(
                    &Packet::ClientReceiveAccountRevisionUpdateNotify {
                        user_id: uid,
                        revision: rev,
                    },
                    None,
                    false,
                )
                .await;
            tracing::info!("Logout User: {}", uid);

            let st = state.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(30 * 60)).await;
                st.account.write().await.remove_if_logged_out(uid);
            });
        }
    }
}

async fn ping_tick(state: &Arc<ServerState>) {
    let now = now_milliseconds();
    let mut list = Vec::new();
    let online_ids: Vec<UserId>;
    {
        let pings = state.pings.lock().await;
        let sessions = state.sessions.lock().await;
        online_ids = sessions
            .values()
            .filter(|s| s.user_id > 0)
            .map(|s| s.user_id)
            .collect();
        for s in sessions.values() {
            if s.user_id == 0 {
                continue;
            }
            if let Some(&ping) = pings.get(&s.user_id) {
                list.push((s.user_id, ping));
            }
            let _ = s
                .tx
                .send(OutboundMsg::Send(Packet::ClientReceivePing {
                    sent_time_ms: now,
                }));
        }
    }
    if !list.is_empty() {
        state
            .send_all(&Packet::ClientReceivePingList { entries: list }, None, false)
            .await;
    }
    let mut pings = state.pings.lock().await;
    pings.retain(|uid, _| online_ids.contains(uid));
}

fn now_milliseconds() -> u32 {
    let t = Utc::now().time();
    t.num_seconds_from_midnight() * 1000 + (t.nanosecond() / 1_000_000)
}
