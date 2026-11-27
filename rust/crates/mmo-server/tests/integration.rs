use futures_util::{SinkExt, StreamExt};
use mmo_protocol::{
    encode_account_init_data, AccountProperty, CommandHeader, Encrypter, FrameBuffer, PTree,
    Packet, PlayerPosition, SessionCodec, MMO_PROTOCOL_VERSION,
};
use mmo_server::{run_server, ChannelStore, ServerConfig};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;

static TEST_KEYPAIR_1: OnceLock<(Vec<u8>, Vec<u8>)> = OnceLock::new();
static TEST_KEYPAIR_2: OnceLock<(Vec<u8>, Vec<u8>)> = OnceLock::new();

fn keypair(slot: usize) -> (Vec<u8>, Vec<u8>) {
    let lock = if slot == 0 {
        &TEST_KEYPAIR_1
    } else {
        &TEST_KEYPAIR_2
    };
    lock.get_or_init(|| {
        let e = Encrypter::generate().unwrap();
        (e.public_key_der().unwrap(), e.private_key_der().unwrap())
    })
    .clone()
}

fn new_test_codec(slot: usize) -> SessionCodec {
    let (pub_der, priv_der) = keypair(slot);
    let mut e = Encrypter::new_empty();
    e.set_public_key_der(&pub_der).unwrap();
    e.set_private_key_der(&priv_der).unwrap();
    SessionCodec::new(e)
}

enum ClientTransport {
    Tcp {
        stream: TcpStream,
        fb: FrameBuffer,
    },
    Ws {
        ws: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>,
        fb: FrameBuffer,
    },
}

impl ClientTransport {
    async fn send(&mut self, bytes: &[u8]) {
        match self {
            Self::Tcp { stream, .. } => {
                stream.write_all(bytes).await.unwrap();
            }
            Self::Ws { ws, .. } => {
                ws.send(Message::Binary(bytes.to_vec().into())).await.unwrap();
            }
        }
    }

    async fn recv_packet(&mut self, codec: &mut SessionCodec) -> Packet {
        loop {
            let fb = match self {
                Self::Tcp { fb, .. } | Self::Ws { fb, .. } => fb,
            };
            if let Some(frame) = fb.next_frame() {
                return codec.decode_packet(&frame).unwrap();
            }
            match self {
                Self::Tcp { stream, fb } => {
                    let mut buf = [0u8; 4096];
                    let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buf))
                        .await
                        .expect("tcp recv timeout")
                        .unwrap();
                    assert!(n > 0, "tcp closed unexpectedly");
                    fb.push(&buf[..n]);
                }
                Self::Ws { ws, fb } => {
                    let msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
                        .await
                        .expect("ws recv timeout")
                        .unwrap()
                        .unwrap();
                    if let Message::Binary(data) = msg {
                        fb.push(&data);
                    }
                }
            }
        }
    }
}

async fn perform_handshake(
    transport: &mut ClientTransport,
    codec: &mut SessionCodec,
    name: &str,
) -> (u32, PTree) {
    let pub_der = codec.encrypter.public_key_der().unwrap();
    let fp = codec.encrypter.public_key_fingerprint().unwrap();
    let mut user_id = 0u32;
    let mut full_info: Option<PTree> = None;

    loop {
        let pkt = transport.recv_packet(codec).await;
        match pkt {
            Packet::ClientRequestedClientInfo => {
                let b1 = codec.encode_packet(&Packet::ServerReceiveClientInfo {
                    fingerprint: fp.clone(),
                    protocol_version: MMO_PROTOCOL_VERSION,
                    udp_port: 0,
                });
                transport.send(&b1).await;
                let b2 = codec.encode_packet(&Packet::ServerRequestedFullServerInfo);
                transport.send(&b2).await;
            }
            Packet::ClientRequestedPublicKey => {
                let b = codec.encode_packet(&Packet::ServerReceivePublicKey {
                    public_key: pub_der.clone(),
                });
                transport.send(&b).await;
            }
            Packet::ClientReceiveCommonKey {
                encrypted_common_key,
                user_id: uid,
                ..
            } => {
                user_id = uid;
                codec
                    .encrypter
                    .set_crypted_common_key(&encrypted_common_key)
                    .unwrap();
                let b = codec.encode_packet(&Packet::ServerStartEncryptedSession);
                transport.send(&b).await;
            }
            Packet::ClientReceiveFullServerInfo { archive_text } => {
                full_info = Some(PTree::from_boost_text_archive(&archive_text).unwrap());
            }
            Packet::ClientStartEncryptedSession => {
                codec.enable_encryption();
                let init = encode_account_init_data(name, "char:初音ミク", "secret", 0);
                let b = codec.encode_packet(&Packet::ServerReceiveAccountInitializeData { data: init });
                transport.send(&b).await;
            }
            Packet::ClientReceiveAccountRevisionUpdateNotify { .. } => {
                if let Some(info) = full_info.take() {
                    return (user_id, info);
                }
            }
            Packet::ClientReceivePing { sent_time_ms } => {
                let b = codec.encode_packet(&Packet::ServerReceivePong { sent_time_ms });
                transport.send(&b).await;
            }
            _ => {}
        }
    }
}

#[tokio::test]
async fn tcp_ws_udp_end_to_end() {
    let mut cfg = ServerConfig::default();
    cfg.port = 0;
    cfg.server_name = "TestMMO".to_string();
    let channels = ChannelStore::default();
    let (sd_tx, sd_rx) = watch::channel(false);

    let (ports, handle) = run_server(cfg, channels, true, Some(0), true, sd_rx)
        .await
        .unwrap();
    let ws_port = ports.ws_port.unwrap();
    let udp_port = ports.udp_port.unwrap();

    // 1. Query UDP status JSON
    let udp_client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    udp_client
        .send_to(&[CommandHeader::ServerRequestedStatus as u8], format!("127.0.0.1:{}", udp_port))
        .await
        .unwrap();
    let mut udp_buf = [0u8; 2048];
    let (n, _) = tokio::time::timeout(Duration::from_secs(3), udp_client.recv_from(&mut udp_buf))
        .await
        .unwrap()
        .unwrap();
    let status_json: serde_json::Value = serde_json::from_slice(&udp_buf[..n]).unwrap();
    assert_eq!(status_json["nam"], "TestMMO");
    assert_eq!(status_json["cnt"], 0);

    // 2. Connect Client 1 via raw TCP
    let tcp_stream = TcpStream::connect(format!("127.0.0.1:{}", ports.tcp_port))
        .await
        .unwrap();
    let mut c1_transport = ClientTransport::Tcp {
        stream: tcp_stream,
        fb: FrameBuffer::new(),
    };
    let mut c1_codec = new_test_codec(0);
    let (uid1, info1) = perform_handshake(&mut c1_transport, &mut c1_codec, "Alice").await;
    assert_eq!(uid1, 1);
    assert_eq!(info1.get_str("config.server_name"), Some("TestMMO"));

    // 3. Connect Client 2 via WebSocket
    let (ws_stream, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{}", ws_port))
            .await
            .unwrap();
    let mut c2_transport = ClientTransport::Ws {
        ws: ws_stream,
        fb: FrameBuffer::new(),
    };
    let mut c2_codec = new_test_codec(1);
    let (uid2, _info2) = perform_handshake(&mut c2_transport, &mut c2_codec, "Bob").await;
    assert_eq!(uid2, 2);

    // 4. Client 1 sends encrypted chat JSON -> Client 2 receives it over WebSocket
    let chat_msg = serde_json::json!({"type": "chat", "body": "Hello from TCP!"}).to_string();
    let chat_wire = c1_codec.encode_packet(&Packet::ServerReceiveJSON { json: chat_msg });
    c1_transport.send(&chat_wire).await;

    let mut got_chat = false;
    for _ in 0..10 {
        let pkt = c2_transport.recv_packet(&mut c2_codec).await;
        match pkt {
            Packet::ClientReceiveJSON { info_json, msg_json } => {
                let info: serde_json::Value = serde_json::from_str(&info_json).unwrap();
                let msg: serde_json::Value = serde_json::from_str(&msg_json).unwrap();
                assert_eq!(info["id"], "1");
                assert_eq!(msg["body"], "Hello from TCP!");
                got_chat = true;
                break;
            }
            Packet::ClientReceivePing { sent_time_ms } => {
                let b = c2_codec.encode_packet(&Packet::ServerReceivePong { sent_time_ms });
                c2_transport.send(&b).await;
            }
            _ => {}
        }
    }
    assert!(got_chat, "WS client did not receive chat from TCP client");

    // 5. Client 2 sends player position over WebSocket -> Client 1 receives it over TCP
    let pos = PlayerPosition {
        x: 120,
        y: 30,
        z: -45,
        theta: 245,
        vy: 0,
    };
    let pos_wire = c2_codec.encode_packet(&Packet::ServerUpdatePlayerPosition(pos));
    c2_transport.send(&pos_wire).await;

    let mut got_pos = false;
    for _ in 0..10 {
        let pkt = c1_transport.recv_packet(&mut c1_codec).await;
        match pkt {
            Packet::ClientUpdatePlayerPosition { user_id, pos: got } => {
                assert_eq!(user_id, 2);
                assert_eq!(got, pos);
                got_pos = true;
                break;
            }
            Packet::ClientReceivePing { sent_time_ms } => {
                let b = c1_codec.encode_packet(&Packet::ServerReceivePong { sent_time_ms });
                c1_transport.send(&b).await;
            }
            _ => {}
        }
    }
    assert!(got_pos, "TCP client did not receive position from WS client");

    // 6. Client 1 updates nickname and requests revision patch
    let nick_wire = c1_codec.encode_packet(&Packet::ServerUpdateAccountProperty {
        property: AccountProperty::Name,
        value: b"Alice39".to_vec(),
    });
    c1_transport.send(&nick_wire).await;

    let mut got_rev = false;
    for _ in 0..10 {
        let pkt = c2_transport.recv_packet(&mut c2_codec).await;
        if let Packet::ClientReceiveAccountRevisionUpdateNotify { user_id, revision } = pkt {
            if user_id == 1 && revision >= 2 {
                let req = c2_codec.encode_packet(&Packet::ServerRequestedAccountRevisionPatch {
                    user_id: 1,
                    client_revision: 0,
                });
                c2_transport.send(&req).await;
                got_rev = true;
                break;
            }
        }
    }
    assert!(got_rev);

    let mut got_patch = false;
    for _ in 0..10 {
        let pkt = c2_transport.recv_packet(&mut c2_codec).await;
        if let Packet::ClientReceiveAccountRevisionPatch { patch } = pkt {
            assert!(!patch.is_empty());
            got_patch = true;
            break;
        }
    }
    assert!(got_patch);

    let _ = sd_tx.send(true);
    let _ = handle.await;
}
