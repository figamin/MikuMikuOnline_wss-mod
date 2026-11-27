use crate::net::NetEvent;
use mmo_protocol::{Encrypter, FrameBuffer, Packet, SessionCodec, MMO_PROTOCOL_VERSION};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{BinaryType, CloseEvent, ErrorEvent, MessageEvent, WebSocket};

pub struct WebNetClient {
    ws: WebSocket,
    codec: Rc<RefCell<SessionCodec>>,
    events: Rc<RefCell<VecDeque<NetEvent>>>,
    read_bytes: Rc<RefCell<u64>>,
    write_bytes: Rc<RefCell<u64>>,
    start_ms: f64,
    _closures: Vec<Closure<dyn FnMut(JsValue)>>,
}

impl WebNetClient {
    pub fn connect(
        host: &str,
        ws_port: u16,
        udp_port: u16,
        public_key_der: Vec<u8>,
        private_key_der: Vec<u8>,
    ) -> Self {
        let mut encrypter = Encrypter::new_empty();
        let _ = encrypter.set_public_key_der(&public_key_der);
        let _ = encrypter.set_private_key_der(&private_key_der);
        let fingerprint = encrypter.public_key_fingerprint().unwrap_or_default();

        let codec = Rc::new(RefCell::new(SessionCodec::new(encrypter)));
        let events = Rc::new(RefCell::new(VecDeque::new()));
        let read_bytes = Rc::new(RefCell::new(0u64));
        let write_bytes = Rc::new(RefCell::new(0u64));
        let fb = Rc::new(RefCell::new(FrameBuffer::new()));

        let url = normalize_ws_url(host, ws_port);
        let ws = WebSocket::new(&url).expect("WebSocket::new failed");
        ws.set_binary_type(BinaryType::Arraybuffer);

        let mut closures = Vec::new();

        // onmessage
        {
            let ws_c = ws.clone();
            let codec_c = codec.clone();
            let events_c = events.clone();
            let rb_c = read_bytes.clone();
            let wb_c = write_bytes.clone();
            let fb_c = fb.clone();
            let fp = fingerprint.clone();
            let pub_d = public_key_der.clone();

            let onmsg = Closure::<dyn FnMut(JsValue)>::new(move |val: JsValue| {
                let Ok(e) = val.dyn_into::<MessageEvent>() else { return; };
                let Ok(ab) = e.data().dyn_into::<js_sys::ArrayBuffer>() else { return; };
                let bytes = js_sys::Uint8Array::new(&ab).to_vec();
                *rb_c.borrow_mut() += bytes.len() as u64;
                fb_c.borrow_mut().push(&bytes);

                loop {
                    let frame = fb_c.borrow_mut().next_frame();
                    let Some(frame) = frame else { break; };
                    let pkt = codec_c.borrow_mut().decode_packet(&frame);
                    let Ok(pkt) = pkt else { continue; };

                    let mut replies = Vec::new();
                    match &pkt {
                        Packet::ClientRequestedClientInfo => {
                            replies.push(Packet::ServerReceiveClientInfo {
                                fingerprint: fp.clone(),
                                protocol_version: MMO_PROTOCOL_VERSION,
                                udp_port,
                            });
                            replies.push(Packet::ServerRequestedFullServerInfo);
                        }
                        Packet::ClientRequestedPublicKey => {
                            replies.push(Packet::ServerReceivePublicKey {
                                public_key: pub_d.clone(),
                            });
                        }
                        Packet::ClientReceiveCommonKey {
                            encrypted_common_key,
                            user_id,
                            ..
                        } => {
                            if codec_c
                                .borrow_mut()
                                .encrypter
                                .set_crypted_common_key(encrypted_common_key)
                                .is_ok()
                            {
                                events_c
                                    .borrow_mut()
                                    .push_back(NetEvent::HandshakeUserId(*user_id));
                                replies.push(Packet::ServerStartEncryptedSession);
                            }
                        }
                        Packet::ClientStartEncryptedSession => {
                            codec_c.borrow_mut().enable_encryption();
                        }
                        Packet::ClientReceivePing { sent_time_ms } => {
                            replies.push(Packet::ServerReceivePong {
                                sent_time_ms: *sent_time_ms,
                            });
                        }
                        _ => {}
                    }
                    events_c.borrow_mut().push_back(NetEvent::Packet(pkt));

                    for r in replies {
                        let out = codec_c.borrow_mut().encode_packet(&r);
                        *wb_c.borrow_mut() += out.len() as u64;
                        let _ = ws_c.send_with_u8_array(&out);
                    }
                }
            });
            ws.set_onmessage(Some(onmsg.as_ref().unchecked_ref()));
            closures.push(onmsg);
        }

        // onerror
        {
            let events_c = events.clone();
            let onerr = Closure::<dyn FnMut(JsValue)>::new(move |val: JsValue| {
                let msg = val
                    .dyn_into::<ErrorEvent>()
                    .map(|e| e.message())
                    .unwrap_or_else(|_| "WebSocket error".into());
                events_c
                    .borrow_mut()
                    .push_back(NetEvent::Disconnected(msg));
            });
            ws.set_onerror(Some(onerr.as_ref().unchecked_ref()));
            closures.push(onerr);
        }

        // onclose
        {
            let events_c = events.clone();
            let onclose = Closure::<dyn FnMut(JsValue)>::new(move |val: JsValue| {
                let reason = val
                    .dyn_into::<CloseEvent>()
                    .map(|e| format!("Closed ({})", e.code()))
                    .unwrap_or_else(|_| "Connection closed".into());
                events_c
                    .borrow_mut()
                    .push_back(NetEvent::Disconnected(reason));
            });
            ws.set_onclose(Some(onclose.as_ref().unchecked_ref()));
            closures.push(onclose);
        }

        let start_ms = web_sys::window()
            .and_then(|w| w.performance())
            .map(|p| p.now())
            .unwrap_or(0.0);

        Self {
            ws,
            codec,
            events,
            read_bytes,
            write_bytes,
            start_ms,
            _closures: closures,
        }
    }

    pub fn send(&self, pkt: Packet) {
        let out = self.codec.borrow_mut().encode_packet(&pkt);
        *self.write_bytes.borrow_mut() += out.len() as u64;
        let _ = self.ws.send_with_u8_array(&out);
    }

    pub fn poll_events(&self) -> Vec<NetEvent> {
        self.events.borrow_mut().drain(..).collect()
    }

    pub fn read_byte_average(&self) -> f64 {
        let now = web_sys::window()
            .and_then(|w| w.performance())
            .map(|p| p.now())
            .unwrap_or(self.start_ms + 1000.0);
        let secs = ((now - self.start_ms) / 1000.0).max(1.0);
        *self.read_bytes.borrow() as f64 / secs
    }

    pub fn write_byte_average(&self) -> f64 {
        let now = web_sys::window()
            .and_then(|w| w.performance())
            .map(|p| p.now())
            .unwrap_or(self.start_ms + 1000.0);
        let secs = ((now - self.start_ms) / 1000.0).max(1.0);
        *self.write_bytes.borrow() as f64 / secs
    }

    pub fn close(&self) {
        let _ = self.ws.close();
    }
}

fn normalize_ws_url(host: &str, ws_port: u16) -> String {
    let trimmed = host.trim();
    if trimmed.starts_with("ws://") || trimmed.starts_with("wss://") {
        return trimmed.to_string();
    }
    let is_https = web_sys::window()
        .and_then(|w| w.location().protocol().ok())
        .is_some_and(|p| p == "https:");
    let scheme = if is_https { "wss" } else { "ws" };
    if trimmed.contains(':') {
        format!("{}://{}", scheme, trimmed)
    } else {
        format!("{}://{}:{}", scheme, trimmed, ws_port)
    }
}
