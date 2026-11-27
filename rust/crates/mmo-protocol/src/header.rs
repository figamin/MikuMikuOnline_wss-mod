pub const MMO_PROTOCOL_VERSION: u16 = 3;
pub const NETWORK_UTILS_DELIMITER: u8 = 0x7e;
pub const NETWORK_UTILS_ESCAPE: u8 = 0x7d;
pub const COMPRESS_MIN_LENGTH: usize = 100;

/// Command opcodes matching `common/network/CommandHeader.hpp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum CommandHeader {
    ServerStartEncryptedSession = 0x02,
    ClientStartEncryptedSession = 0x03,
    ServerReceivePublicKey = 0x04,
    ClientReceiveCommonKey = 0x05,
    ClientUpdatePlayerPosition = 0x06,
    ServerUpdatePlayerPosition = 0x07,
    ServerReceiveClientInfo = 0x08,
    ClientRequestedPublicKey = 0x09,
    ClientRequestedClientInfo = 0x0A,
    ClientReceiveAccountRevisionPatch = 0x0B,
    ServerRequestedAccountRevisionPatch = 0x0C,
    ClientReceiveAccountRevisionUpdateNotify = 0x0D,
    ClientReceiveWriteAverageLimitUpdate = 0x0E,
    ClientReceiveServerCrowdedError = 0x0F,
    ClientReceiveUnsupportVersionError = 0x10,
    ServerReceiveAccountInitializeData = 0x11,
    ClientReceiveServerInfo = 0x12,
    ServerUpdateAccountProperty = 0x13,
    ServerReceiveJSON = 0x14,
    ClientReceiveJSON = 0x15,
    ServerRequestedFullServerInfo = 0x16,
    ClientReceiveFullServerInfo = 0x17,

    ServerReceiveWriteLimit = 0x20,

    ServerRequestedPlainFullServerInfo = 0x40,
    ClientReceivePlainFullServerInfo = 0x41,

    ClientReceivePing = 0x50,
    ServerReceivePong = 0x51,
    ClientReceivePingList = 0x52,

    FatalConnectionError = 0xA0,
    UserFatalConnectionError = 0xA1,

    ServerRequestedStatus = 0xE0,

    Lz4CompressHeader = 0xF0,
    EncryptHeader = 0xF1,
}

impl CommandHeader {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x02 => Some(Self::ServerStartEncryptedSession),
            0x03 => Some(Self::ClientStartEncryptedSession),
            0x04 => Some(Self::ServerReceivePublicKey),
            0x05 => Some(Self::ClientReceiveCommonKey),
            0x06 => Some(Self::ClientUpdatePlayerPosition),
            0x07 => Some(Self::ServerUpdatePlayerPosition),
            0x08 => Some(Self::ServerReceiveClientInfo),
            0x09 => Some(Self::ClientRequestedPublicKey),
            0x0A => Some(Self::ClientRequestedClientInfo),
            0x0B => Some(Self::ClientReceiveAccountRevisionPatch),
            0x0C => Some(Self::ServerRequestedAccountRevisionPatch),
            0x0D => Some(Self::ClientReceiveAccountRevisionUpdateNotify),
            0x0E => Some(Self::ClientReceiveWriteAverageLimitUpdate),
            0x0F => Some(Self::ClientReceiveServerCrowdedError),
            0x10 => Some(Self::ClientReceiveUnsupportVersionError),
            0x11 => Some(Self::ServerReceiveAccountInitializeData),
            0x12 => Some(Self::ClientReceiveServerInfo),
            0x13 => Some(Self::ServerUpdateAccountProperty),
            0x14 => Some(Self::ServerReceiveJSON),
            0x15 => Some(Self::ClientReceiveJSON),
            0x16 => Some(Self::ServerRequestedFullServerInfo),
            0x17 => Some(Self::ClientReceiveFullServerInfo),
            0x20 => Some(Self::ServerReceiveWriteLimit),
            0x40 => Some(Self::ServerRequestedPlainFullServerInfo),
            0x41 => Some(Self::ClientReceivePlainFullServerInfo),
            0x50 => Some(Self::ClientReceivePing),
            0x51 => Some(Self::ServerReceivePong),
            0x52 => Some(Self::ClientReceivePingList),
            0xA0 => Some(Self::FatalConnectionError),
            0xA1 => Some(Self::UserFatalConnectionError),
            0xE0 => Some(Self::ServerRequestedStatus),
            0xF0 => Some(Self::Lz4CompressHeader),
            0xF1 => Some(Self::EncryptHeader),
            _ => None,
        }
    }
}

/// Account property keys matching `common/database/AccountProperty.hpp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u16)]
pub enum AccountProperty {
    Revision = 0x0,
    PublicKey = 0x1,
    Login = 0x2,
    Channel = 0x3,
    Name = 0xA3,
    ModelName = 0xA5,
    Trip = 0xA6,
    IpAddress = 0xF0,
    UdpPort = 0xF1,
}

impl AccountProperty {
    pub fn from_u32(v: u32) -> Option<Self> {
        u16::try_from(v).ok().and_then(Self::from_u16)
    }

    pub fn from_u16(v: u16) -> Option<Self> {
        match v {
            0x0 => Some(Self::Revision),
            0x1 => Some(Self::PublicKey),
            0x2 => Some(Self::Login),
            0x3 => Some(Self::Channel),
            0xA3 => Some(Self::Name),
            0xA5 => Some(Self::ModelName),
            0xA6 => Some(Self::Trip),
            0xF0 => Some(Self::IpAddress),
            0xF1 => Some(Self::UdpPort),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayerPosition {
    pub x: i16,
    pub y: i16,
    pub z: i16,
    pub theta: u8,
    pub vy: i8,
}

/// 32-direction quantized theta encoding table from `client/PlayerManager.cpp` & `PlayerCharacter.cpp`.
pub const THETA_DEGTBL: [u8; 32] = [
    245, 107, 214, 32, 139, 246, 64, 215, 234, 96, 247, 21, 172, 235, 53, 204,
    223, 129, 236, 10, 161, 224, 86, 193, 212, 118, 225, 43, 150, 213, 75, 182,
];

/// Quantize a radian yaw angle into the wire `u8` expected by legacy C++ clients.
pub fn encode_theta(theta_rad: f32) -> u8 {
    let two_pi = std::f32::consts::TAU;
    let mut t = theta_rad % two_pi;
    if t < 0.0 {
        t += two_pi;
    }
    let idx = ((t / std::f32::consts::PI) * 16.0) as usize;
    THETA_DEGTBL[idx.min(31)]
}

/// Decode wire `u8` back to radians if it matches a table entry, otherwise linear mapping.
pub fn decode_theta(byte: u8) -> Option<f32> {
    // Note: C++ PlayerCharacter checks if `byte` is in `degtbl` and uses `(float)byte`
    // directly as radians when `rot_flag_` is true! Keep helper for both exact check & fallback.
    if THETA_DEGTBL.contains(&byte) {
        Some(byte as f32)
    } else {
        None
    }
}
