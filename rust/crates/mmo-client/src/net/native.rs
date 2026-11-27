use crate::net::NetEvent;
use futures_util::{SinkExt, StreamExt};
use mmo_protocol::{Encrypter, FrameBuffer, Packet, SessionCodec, MMO_PROTOCOL_VERSION};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

pub struct NativeNetClient {
    events: Arc<Mutex<VecDeque<NetEvent>>>,
    out_tx: mpsc::UnboundedSender<Packet>,
    closed: Arc<AtomicBool>,
    read_bytes: Arc<AtomicU64>,
    write_bytes: Arc<AtomicU64>,
    start_time: std::time::Instant,
}

impl NativeNetClient {
    pub fn connect(
        host: &str,
        tcp_port: u16,
        _ws_port: u16,
        udp_port: u16,
        public_key_der: Vec<u8>,
        private_key_der: Vec<u8>,
    ) -> Self {
        let events = Arc::new(Mutex::new(VecDeque::new()));
        let (out_tx, out_rx) = mpsc::unbounded_channel::<Packet>();
        let closed = Arc::new(AtomicBool::new(false));
        let read_bytes = Arc::new(AtomicU64::new(0));
        let write_bytes = Arc::new(AtomicU64::new(0));

        let host_owned = host.trim().to_string();
        let ev_clone = events.clone();
        let closed_clone = closed.clone();
        let rb = read_bytes.clone();
        let wb = write_bytes.clone();

        std::thread::spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                ev_clone
                    .lock()
                    .unwrap()
                    .push_back(NetEvent::Disconnected("Failed to start async runtime".into()));
                return;
            };
            rt.block_on(async move {
                run_client_loop(
                    host_owned,
                    tcp_port,
                    udp_port,
                    public_key_der,
                    private_key_der,
                    ev_clone,
                    out_rx,
                    closed_clone,
                    rb,
                    wb,
                )
                .await;
            });
        });

        Self {
            events,
            out_tx,
            closed,
            read_bytes,
            write_bytes,
            start_time: std::time::Instant::now(),
        }
    }

    pub fn send(&self, pkt: Packet) {
        let _ = self.out_tx.send(pkt);
    }

    pub fn poll_events(&self) -> Vec<NetEvent> {
        let mut q = self.events.lock().unwrap();
        q.drain(..).collect()
    }

    pub fn read_byte_average(&self) -> f64 {
        let secs = self.start_time.elapsed().as_secs_f64().max(1.0);
        self.read_bytes.load(Ordering::Relaxed) as f64 / secs
    }

    pub fn write_byte_average(&self) -> f64 {
        let secs = self.start_time.elapsed().as_secs_f64().max(1.0);
        self.write_bytes.load(Ordering::Relaxed) as f64 / secs
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_client_loop(
    host: String,
    tcp_port: u16,
    udp_port: u16,
    public_key_der: Vec<u8>,
    private_key_der: Vec<u8>,
    events: Arc<Mutex<VecDeque<NetEvent>>>,
    mut out_rx: mpsc::UnboundedReceiver<Packet>,
    closed: Arc<AtomicBool>,
    read_bytes: Arc<AtomicU64>,
    write_bytes: Arc<AtomicU64>,
) {
    let mut encrypter = Encrypter::new_empty();
    let _ = encrypter.set_public_key_der(&public_key_der);
    let _ = encrypter.set_private_key_der(&private_key_der);
    let fingerprint = encrypter.public_key_fingerprint().unwrap_or_default();
    let codec = Arc::new(Mutex::new(SessionCodec::new(encrypter)));

    if host.starts_with("ws://") || host.starts_with("wss://") {
        let ws = match tokio_tungstenite::connect_async(&host).await {
            Ok((ws, _)) => ws,
            Err(e) => {
                events
                    .lock()
                    .unwrap()
                    .push_back(NetEvent::Disconnected(e.to_string()));
                return;
            }
        };
        let (mut ws_w, mut ws_r) = ws.split();
        let mut fb = FrameBuffer::new();
        loop {
            if closed.load(Ordering::Relaxed) {
                break;
            }
            tokio::select! {
                Some(pkt) = out_rx.recv() => {
                    let bytes = codec.lock().unwrap().encode_packet(&pkt);
                    write_bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                    if ws_w.send(Message::Binary(bytes.into())).await.is_err() {
                        events.lock().unwrap().push_back(NetEvent::Disconnected("Send failed".into()));
                        break;
                    }
                }
                msg = ws_r.next() => {
                    match msg {
                        Some(Ok(Message::Binary(data))) => {
                            read_bytes.fetch_add(data.len() as u64, Ordering::Relaxed);
                            fb.push(&data);
                            while let Some(frame) = fb.next_frame() {
                                let replies = handle_frame(&codec, &frame, &fingerprint, &public_key_der, udp_port, &events);
                                for r in replies {
                                    let bytes = codec.lock().unwrap().encode_packet(&r);
                                    write_bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                                    if ws_w.send(Message::Binary(bytes.into())).await.is_err() {
                                        return;
                                    }
                                    if matches!(r, Packet::ServerStartEncryptedSession) {
                                        // wait for ClientStartEncryptedSession to enable encryption
                                    }
                                }
                            }
                        }
                        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                            events.lock().unwrap().push_back(NetEvent::Disconnected("Connection closed".into()));
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }
        return;
    }

    let addr = if host.contains(':') {
        host
    } else {
        format!("{}:{}", host, tcp_port)
    };

    let stream = match TcpStream::connect(&addr).await {
        Ok(s) => s,
        Err(e) => {
            events
                .lock()
                .unwrap()
                .push_back(NetEvent::Disconnected(e.to_string()));
            return;
        }
    };
    let _ = stream.set_nodelay(true);
    let (mut reader, mut writer) = stream.into_split();
    let mut fb = FrameBuffer::new();
    let mut buf = [0u8; 8192];

    loop {
        if closed.load(Ordering::Relaxed) {
            break;
        }
        tokio::select! {
            Some(pkt) = out_rx.recv() => {
                let bytes = codec.lock().unwrap().encode_packet(&pkt);
                write_bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                if writer.write_all(&bytes).await.is_err() {
                    events.lock().unwrap().push_back(NetEvent::Disconnected("Write failed".into()));
                    break;
                }
            }
            res = reader.read(&mut buf) => {
                match res {
                    Ok(0) | Err(_) => {
                        events.lock().unwrap().push_back(NetEvent::Disconnected("Disconnected from server".into()));
                        break;
                    }
                    Ok(n) => {
                        read_bytes.fetch_add(n as u64, Ordering::Relaxed);
                        fb.push(&buf[..n]);
                        while let Some(frame) = fb.next_frame() {
                            let replies = handle_frame(&codec, &frame, &fingerprint, &public_key_der, udp_port, &events);
                            for r in replies {
                                let bytes = codec.lock().unwrap().encode_packet(&r);
                                write_bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                                if writer.write_all(&bytes).await.is_err() {
                                    events.lock().unwrap().push_back(NetEvent::Disconnected("Write failed".into()));
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn handle_frame(
    codec: &Arc<Mutex<SessionCodec>>,
    frame: &[u8],
    fingerprint: &[u8],
    public_key_der: &[u8],
    udp_port: u16,
    events: &Arc<Mutex<VecDeque<NetEvent>>>,
) -> Vec<Packet> {
    let mut replies = Vec::new();
    let pkt = {
        let mut c = codec.lock().unwrap();
        c.decode_packet(frame)
    };
    let Ok(pkt) = pkt else {
        return replies;
    };

    match &pkt {
        Packet::ClientRequestedClientInfo => {
            replies.push(Packet::ServerReceiveClientInfo {
                fingerprint: fingerprint.to_vec(),
                protocol_version: MMO_PROTOCOL_VERSION,
                udp_port,
            });
            replies.push(Packet::ServerRequestedFullServerInfo);
        }
        Packet::ClientRequestedPublicKey => {
            replies.push(Packet::ServerReceivePublicKey {
                public_key: public_key_der.to_vec(),
            });
        }
        Packet::ClientReceiveCommonKey {
            encrypted_common_key,
            user_id,
            ..
        } => {
            let mut c = codec.lock().unwrap();
            if c.encrypter
                .set_crypted_common_key(encrypted_common_key)
                .is_ok()
            {
                events
                    .lock()
                    .unwrap()
                    .push_back(NetEvent::HandshakeUserId(*user_id));
                replies.push(Packet::ServerStartEncryptedSession);
            }
        }
        Packet::ClientStartEncryptedSession => {
            codec.lock().unwrap().enable_encryption();
        }
        Packet::ClientReceivePing { sent_time_ms } => {
            replies.push(Packet::ServerReceivePong {
                sent_time_ms: *sent_time_ms,
            });
        }
        _ => {}
    }

    events.lock().unwrap().push_back(NetEvent::Packet(pkt));
    replies
}
