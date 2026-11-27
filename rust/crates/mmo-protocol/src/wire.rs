use crate::header::{
    AccountProperty, CommandHeader, PlayerPosition, NETWORK_UTILS_DELIMITER, NETWORK_UTILS_ESCAPE,
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum WireError {
    #[error("unexpected end of buffer")]
    UnexpectedEof,
    #[error("invalid string length: {0}")]
    InvalidLength(i32),
    #[error("invalid utf-8 string: {0}")]
    InvalidUtf8(#[from] std::string::FromUtf8Error),
    #[error("unknown command header: 0x{0:02x}")]
    UnknownHeader(u8),
    #[error("invalid account property: {0}")]
    InvalidProperty(u32),
}

pub struct WireWriter {
    buf: Vec<u8>,
}

impl WireWriter {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn with_capacity(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
        }
    }

    pub fn write_u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    pub fn write_i8(&mut self, v: i8) {
        self.buf.push(v as u8);
    }

    pub fn write_u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn write_i16(&mut self, v: i16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn write_u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn write_i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn write_bytes(&mut self, data: &[u8]) {
        let len = data.len() as i32;
        self.write_i32(len);
        self.buf.extend_from_slice(data);
    }

    pub fn write_str(&mut self, s: &str) {
        self.write_bytes(s.as_bytes());
    }

    pub fn write_raw(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.buf
    }
}

impl Default for WireWriter {
    fn default() -> Self {
        Self::new()
    }
}

pub struct WireReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> WireReader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub fn remaining_slice(&self) -> &'a [u8] {
        &self.buf[self.pos..]
    }

    pub fn read_u8(&mut self) -> Result<u8, WireError> {
        if self.remaining() < 1 {
            return Err(WireError::UnexpectedEof);
        }
        let v = self.buf[self.pos];
        self.pos += 1;
        Ok(v)
    }

    pub fn read_i8(&mut self) -> Result<i8, WireError> {
        Ok(self.read_u8()? as i8)
    }

    pub fn read_u16(&mut self) -> Result<u16, WireError> {
        if self.remaining() < 2 {
            return Err(WireError::UnexpectedEof);
        }
        let v = u16::from_be_bytes([self.buf[self.pos], self.buf[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }

    pub fn read_i16(&mut self) -> Result<i16, WireError> {
        Ok(self.read_u16()? as i16)
    }

    pub fn read_u32(&mut self) -> Result<u32, WireError> {
        if self.remaining() < 4 {
            return Err(WireError::UnexpectedEof);
        }
        let v = u32::from_be_bytes([
            self.buf[self.pos],
            self.buf[self.pos + 1],
            self.buf[self.pos + 2],
            self.buf[self.pos + 3],
        ]);
        self.pos += 4;
        Ok(v)
    }

    pub fn read_i32(&mut self) -> Result<i32, WireError> {
        Ok(self.read_u32()? as i32)
    }

    pub fn read_bytes(&mut self) -> Result<&'a [u8], WireError> {
        let len = self.read_i32()?;
        if len < 0 {
            return Err(WireError::InvalidLength(len));
        }
        let len = len as usize;
        if self.remaining() < len {
            return Err(WireError::UnexpectedEof);
        }
        let slice = &self.buf[self.pos..self.pos + len];
        self.pos += len;
        Ok(slice)
    }

    pub fn read_string(&mut self) -> Result<String, WireError> {
        let bytes = self.read_bytes()?;
        Ok(String::from_utf8(bytes.to_vec())?)
    }

    /// Lossy UTF-8 string read (useful when legacy Windows clients send Shift-JIS or mixed bytes).
    pub fn read_string_lossy(&mut self) -> Result<String, WireError> {
        let bytes = self.read_bytes()?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
}

/// HDLC byte stuffing encoding (`common/network/Utils.cpp`).
pub fn byte_stuff_encode(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() + input.len() / 8 + 4);
    for &b in input {
        if b == NETWORK_UTILS_DELIMITER || b == NETWORK_UTILS_ESCAPE {
            out.push(NETWORK_UTILS_ESCAPE);
            out.push(b ^ 0x20);
        } else {
            out.push(b);
        }
    }
    out
}

/// HDLC byte stuffing decoding (`common/network/Utils.cpp`).
pub fn byte_stuff_decode(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut escape = false;
    for &b in input {
        if escape {
            out.push(b ^ 0x20);
            escape = false;
        } else if b == NETWORK_UTILS_ESCAPE {
            escape = true;
        } else {
            out.push(b);
        }
    }
    out
}

/// Stuff bytes and append trailing `0x7e` frame delimiter.
pub fn frame_encode(input: &[u8]) -> Vec<u8> {
    let mut out = byte_stuff_encode(input);
    out.push(NETWORK_UTILS_DELIMITER);
    out
}

/// Wildcard matcher (`*` and `?`) matching `Utils::MatchWithWildcard`.
pub fn match_wildcard(pattern: &str, text: &str) -> bool {
    let p = pattern.as_bytes();
    let t = text.as_bytes();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star_pi = Some(pi);
            pi += 1;
            star_ti = ti;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

/// Typed protocol packets mirroring `common/network/Command.hpp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Packet {
    FatalConnectionError,
    UserFatalConnectionError {
        user_id: u32,
    },
    ServerStartEncryptedSession,
    ClientStartEncryptedSession,
    ClientRequestedClientInfo,
    ServerReceiveClientInfo {
        fingerprint: Vec<u8>,
        protocol_version: u16,
        udp_port: u16,
    },
    ClientRequestedPublicKey,
    ServerReceivePublicKey {
        public_key: Vec<u8>,
    },
    ClientReceiveCommonKey {
        encrypted_common_key: Vec<u8>,
        signature: Vec<u8>,
        user_id: u32,
    },
    ClientReceiveServerCrowdedError,
    ClientReceiveUnsupportVersionError {
        reason: u32,
    },
    ClientReceiveWriteAverageLimitUpdate {
        limit: u16,
    },
    ClientReceiveServerInfo {
        stage: String,
    },
    ServerRequestedFullServerInfo,
    ClientReceiveFullServerInfo {
        archive_text: String,
    },
    ServerRequestedPlainFullServerInfo,
    ClientReceivePlainFullServerInfo {
        archive_text: String,
    },
    ServerReceiveAccountInitializeData {
        data: Vec<u8>,
    },
    ClientReceiveAccountRevisionUpdateNotify {
        user_id: u32,
        revision: u32,
    },
    ServerRequestedAccountRevisionPatch {
        user_id: u32,
        client_revision: u32,
    },
    ClientReceiveAccountRevisionPatch {
        patch: Vec<u8>,
    },
    ServerUpdateAccountProperty {
        property: AccountProperty,
        value: Vec<u8>,
    },
    ServerUpdatePlayerPosition(PlayerPosition),
    ClientUpdatePlayerPosition {
        user_id: u32,
        pos: PlayerPosition,
    },
    ServerReceiveJSON {
        json: String,
    },
    ClientReceiveJSON {
        info_json: String,
        msg_json: String,
    },
    ClientReceivePing {
        sent_time_ms: u32,
    },
    ServerReceivePong {
        sent_time_ms: u32,
    },
    ClientReceivePingList {
        entries: Vec<(u32, u16)>,
    },
    ServerRequestedStatus,
    Unknown {
        header: CommandHeader,
        body: Vec<u8>,
    },
}

impl Packet {
    pub fn header(&self) -> CommandHeader {
        match self {
            Self::FatalConnectionError => CommandHeader::FatalConnectionError,
            Self::UserFatalConnectionError { .. } => CommandHeader::UserFatalConnectionError,
            Self::ServerStartEncryptedSession => CommandHeader::ServerStartEncryptedSession,
            Self::ClientStartEncryptedSession => CommandHeader::ClientStartEncryptedSession,
            Self::ClientRequestedClientInfo => CommandHeader::ClientRequestedClientInfo,
            Self::ServerReceiveClientInfo { .. } => CommandHeader::ServerReceiveClientInfo,
            Self::ClientRequestedPublicKey => CommandHeader::ClientRequestedPublicKey,
            Self::ServerReceivePublicKey { .. } => CommandHeader::ServerReceivePublicKey,
            Self::ClientReceiveCommonKey { .. } => CommandHeader::ClientReceiveCommonKey,
            Self::ClientReceiveServerCrowdedError => CommandHeader::ClientReceiveServerCrowdedError,
            Self::ClientReceiveUnsupportVersionError { .. } => {
                CommandHeader::ClientReceiveUnsupportVersionError
            }
            Self::ClientReceiveWriteAverageLimitUpdate { .. } => {
                CommandHeader::ClientReceiveWriteAverageLimitUpdate
            }
            Self::ClientReceiveServerInfo { .. } => CommandHeader::ClientReceiveServerInfo,
            Self::ServerRequestedFullServerInfo => CommandHeader::ServerRequestedFullServerInfo,
            Self::ClientReceiveFullServerInfo { .. } => CommandHeader::ClientReceiveFullServerInfo,
            Self::ServerRequestedPlainFullServerInfo => {
                CommandHeader::ServerRequestedPlainFullServerInfo
            }
            Self::ClientReceivePlainFullServerInfo { .. } => {
                CommandHeader::ClientReceivePlainFullServerInfo
            }
            Self::ServerReceiveAccountInitializeData { .. } => {
                CommandHeader::ServerReceiveAccountInitializeData
            }
            Self::ClientReceiveAccountRevisionUpdateNotify { .. } => {
                CommandHeader::ClientReceiveAccountRevisionUpdateNotify
            }
            Self::ServerRequestedAccountRevisionPatch { .. } => {
                CommandHeader::ServerRequestedAccountRevisionPatch
            }
            Self::ClientReceiveAccountRevisionPatch { .. } => {
                CommandHeader::ClientReceiveAccountRevisionPatch
            }
            Self::ServerUpdateAccountProperty { .. } => {
                CommandHeader::ServerUpdateAccountProperty
            }
            Self::ServerUpdatePlayerPosition(_) => CommandHeader::ServerUpdatePlayerPosition,
            Self::ClientUpdatePlayerPosition { .. } => CommandHeader::ClientUpdatePlayerPosition,
            Self::ServerReceiveJSON { .. } => CommandHeader::ServerReceiveJSON,
            Self::ClientReceiveJSON { .. } => CommandHeader::ClientReceiveJSON,
            Self::ClientReceivePing { .. } => CommandHeader::ClientReceivePing,
            Self::ServerReceivePong { .. } => CommandHeader::ServerReceivePong,
            Self::ClientReceivePingList { .. } => CommandHeader::ClientReceivePingList,
            Self::ServerRequestedStatus => CommandHeader::ServerRequestedStatus,
            Self::Unknown { header, .. } => *header,
        }
    }

    pub fn encode_body(&self) -> Vec<u8> {
        let mut w = WireWriter::new();
        match self {
            Self::FatalConnectionError
            | Self::ServerStartEncryptedSession
            | Self::ClientStartEncryptedSession
            | Self::ClientRequestedClientInfo
            | Self::ClientRequestedPublicKey
            | Self::ClientReceiveServerCrowdedError
            | Self::ServerRequestedFullServerInfo
            | Self::ServerRequestedPlainFullServerInfo
            | Self::ServerRequestedStatus => {}
            Self::UserFatalConnectionError { user_id } => w.write_u32(*user_id),
            Self::ServerReceiveClientInfo {
                fingerprint,
                protocol_version,
                udp_port,
            } => {
                w.write_bytes(fingerprint);
                w.write_u16(*protocol_version);
                w.write_u16(*udp_port);
            }
            Self::ServerReceivePublicKey { public_key } => w.write_bytes(public_key),
            Self::ClientReceiveCommonKey {
                encrypted_common_key,
                signature,
                user_id,
            } => {
                w.write_bytes(encrypted_common_key);
                w.write_bytes(signature);
                w.write_u32(*user_id);
            }
            Self::ClientReceiveUnsupportVersionError { reason } => w.write_u32(*reason),
            Self::ClientReceiveWriteAverageLimitUpdate { limit } => w.write_u16(*limit),
            Self::ClientReceiveServerInfo { stage } => w.write_str(stage),
            Self::ClientReceiveFullServerInfo { archive_text }
            | Self::ClientReceivePlainFullServerInfo { archive_text } => w.write_str(archive_text),
            Self::ServerReceiveAccountInitializeData { data } => w.write_bytes(data),
            Self::ClientReceiveAccountRevisionUpdateNotify { user_id, revision } => {
                w.write_u32(*user_id);
                w.write_u32(*revision);
            }
            Self::ServerRequestedAccountRevisionPatch {
                user_id,
                client_revision,
            } => {
                w.write_u32(*user_id);
                w.write_u32(*client_revision);
            }
            Self::ClientReceiveAccountRevisionPatch { patch } => w.write_bytes(patch),
            Self::ServerUpdateAccountProperty { property, value } => {
                // C++ CommandTemplate2 serializes enum AccountProperty as 4-byte int.
                w.write_u32(*property as u32);
                w.write_bytes(value);
            }
            Self::ServerUpdatePlayerPosition(pos) => {
                w.write_i16(pos.x);
                w.write_i16(pos.y);
                w.write_i16(pos.z);
                w.write_u8(pos.theta);
                w.write_u8(pos.vy as u8);
            }
            Self::ClientUpdatePlayerPosition { user_id, pos } => {
                w.write_u32(*user_id);
                w.write_i16(pos.x);
                w.write_i16(pos.y);
                w.write_i16(pos.z);
                w.write_u8(pos.theta);
                w.write_u8(pos.vy as u8);
            }
            Self::ServerReceiveJSON { json } => w.write_str(json),
            Self::ClientReceiveJSON {
                info_json,
                msg_json,
            } => {
                w.write_str(info_json);
                w.write_str(msg_json);
            }
            Self::ClientReceivePing { sent_time_ms } => w.write_u32(*sent_time_ms),
            Self::ServerReceivePong { sent_time_ms } => w.write_u32(*sent_time_ms),
            Self::ClientReceivePingList { entries } => {
                // C++ server/Server.cpp appends raw little-endian u32 + u16 inside a length-prefixed string.
                let mut raw = Vec::with_capacity(entries.len() * 6);
                for &(uid, ping) in entries {
                    raw.extend_from_slice(&uid.to_le_bytes());
                    raw.extend_from_slice(&ping.to_le_bytes());
                }
                w.write_bytes(&raw);
            }
            Self::Unknown { body, .. } => w.write_raw(body),
        }
        w.into_bytes()
    }

    pub fn decode(header: CommandHeader, body: &[u8]) -> Result<Self, WireError> {
        let mut r = WireReader::new(body);
        Ok(match header {
            CommandHeader::FatalConnectionError => Self::FatalConnectionError,
            CommandHeader::UserFatalConnectionError => Self::UserFatalConnectionError {
                user_id: if body.is_empty() { 0 } else { r.read_u32()? },
            },
            CommandHeader::ServerStartEncryptedSession => Self::ServerStartEncryptedSession,
            CommandHeader::ClientStartEncryptedSession => Self::ClientStartEncryptedSession,
            CommandHeader::ClientRequestedClientInfo => Self::ClientRequestedClientInfo,
            CommandHeader::ServerReceiveClientInfo => Self::ServerReceiveClientInfo {
                fingerprint: r.read_bytes()?.to_vec(),
                protocol_version: r.read_u16()?,
                udp_port: r.read_u16()?,
            },
            CommandHeader::ClientRequestedPublicKey => Self::ClientRequestedPublicKey,
            CommandHeader::ServerReceivePublicKey => Self::ServerReceivePublicKey {
                public_key: r.read_bytes()?.to_vec(),
            },
            CommandHeader::ClientReceiveCommonKey => Self::ClientReceiveCommonKey {
                encrypted_common_key: r.read_bytes()?.to_vec(),
                signature: r.read_bytes()?.to_vec(),
                user_id: r.read_u32()?,
            },
            CommandHeader::ClientReceiveServerCrowdedError => Self::ClientReceiveServerCrowdedError,
            CommandHeader::ClientReceiveUnsupportVersionError => {
                Self::ClientReceiveUnsupportVersionError {
                    reason: r.read_u32()?,
                }
            }
            CommandHeader::ClientReceiveWriteAverageLimitUpdate => {
                Self::ClientReceiveWriteAverageLimitUpdate {
                    limit: r.read_u16()?,
                }
            }
            CommandHeader::ClientReceiveServerInfo => Self::ClientReceiveServerInfo {
                stage: r.read_string_lossy()?,
            },
            CommandHeader::ServerRequestedFullServerInfo => Self::ServerRequestedFullServerInfo,
            CommandHeader::ClientReceiveFullServerInfo => Self::ClientReceiveFullServerInfo {
                archive_text: r.read_string_lossy()?,
            },
            CommandHeader::ServerRequestedPlainFullServerInfo => {
                Self::ServerRequestedPlainFullServerInfo
            }
            CommandHeader::ClientReceivePlainFullServerInfo => {
                Self::ClientReceivePlainFullServerInfo {
                    archive_text: r.read_string_lossy()?,
                }
            }
            CommandHeader::ServerReceiveAccountInitializeData => {
                Self::ServerReceiveAccountInitializeData {
                    data: r.read_bytes()?.to_vec(),
                }
            }
            CommandHeader::ClientReceiveAccountRevisionUpdateNotify => {
                Self::ClientReceiveAccountRevisionUpdateNotify {
                    user_id: r.read_u32()?,
                    revision: r.read_u32()?,
                }
            }
            CommandHeader::ServerRequestedAccountRevisionPatch => {
                Self::ServerRequestedAccountRevisionPatch {
                    user_id: r.read_u32()?,
                    client_revision: r.read_u32()?,
                }
            }
            CommandHeader::ClientReceiveAccountRevisionPatch => {
                Self::ClientReceiveAccountRevisionPatch {
                    patch: r.read_bytes()?.to_vec(),
                }
            }
            CommandHeader::ServerUpdateAccountProperty => {
                let prop_raw = r.read_u32()?;
                let property = AccountProperty::from_u32(prop_raw)
                    .ok_or(WireError::InvalidProperty(prop_raw))?;
                let value = r.read_bytes()?.to_vec();
                Self::ServerUpdateAccountProperty { property, value }
            }
            CommandHeader::ServerUpdatePlayerPosition => {
                Self::ServerUpdatePlayerPosition(PlayerPosition {
                    x: r.read_i16()?,
                    y: r.read_i16()?,
                    z: r.read_i16()?,
                    theta: r.read_u8()?,
                    vy: r.read_i8()?,
                })
            }
            CommandHeader::ClientUpdatePlayerPosition => Self::ClientUpdatePlayerPosition {
                user_id: r.read_u32()?,
                pos: PlayerPosition {
                    x: r.read_i16()?,
                    y: r.read_i16()?,
                    z: r.read_i16()?,
                    theta: r.read_u8()?,
                    vy: r.read_i8()?,
                },
            },
            CommandHeader::ServerReceiveJSON => Self::ServerReceiveJSON {
                json: r.read_string_lossy()?,
            },
            CommandHeader::ClientReceiveJSON => Self::ClientReceiveJSON {
                info_json: r.read_string_lossy()?,
                msg_json: r.read_string_lossy()?,
            },
            CommandHeader::ClientReceivePing => Self::ClientReceivePing {
                sent_time_ms: r.read_u32()?,
            },
            CommandHeader::ServerReceivePong => Self::ServerReceivePong {
                sent_time_ms: r.read_u32()?,
            },
            CommandHeader::ClientReceivePingList => {
                let raw = r.read_bytes()?;
                let mut entries = Vec::with_capacity(raw.len() / 6);
                for chunk in raw.chunks_exact(6) {
                    let uid = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                    let ping = u16::from_le_bytes([chunk[4], chunk[5]]);
                    entries.push((uid, ping));
                }
                Self::ClientReceivePingList { entries }
            }
            CommandHeader::ServerRequestedStatus => Self::ServerRequestedStatus,
            other => Self::Unknown {
                header: other,
                body: body.to_vec(),
            },
        })
    }
}

/// Build `ServerReceiveAccountInitializeData` payload (`u16 prop_id || WireBytes(value)`).
pub fn encode_account_init_data(name: &str, model_name: &str, trip_passwd: &str, udp_port: u16) -> Vec<u8> {
    let mut w = WireWriter::new();
    if !name.is_empty() && name.len() <= 32 {
        w.write_u16(AccountProperty::Name as u16);
        w.write_str(name);
    }
    if !model_name.is_empty() && model_name.len() <= 64 {
        w.write_u16(AccountProperty::ModelName as u16);
        w.write_str(model_name);
    }
    if !trip_passwd.is_empty() && trip_passwd.len() <= 256 {
        w.write_u16(AccountProperty::Trip as u16);
        w.write_str(trip_passwd);
    }
    w.write_u16(AccountProperty::UdpPort as u16);
    w.write_u16(udp_port);
    w.into_bytes()
}
