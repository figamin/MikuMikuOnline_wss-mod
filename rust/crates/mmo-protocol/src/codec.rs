use crate::crypto::{CryptoError, Encrypter};
use crate::header::{CommandHeader, COMPRESS_MIN_LENGTH, NETWORK_UTILS_DELIMITER};
use crate::wire::{byte_stuff_decode, frame_encode, Packet, WireError, WireReader, WireWriter};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CodecError {
    #[error("wire error: {0}")]
    Wire(#[from] WireError),
    #[error("crypto error: {0}")]
    Crypto(#[from] CryptoError),
    #[error("lz4 decompression error: {0}")]
    Lz4(#[from] lz4_flex::block::DecompressError),
    #[error("empty frame")]
    EmptyFrame,
}

/// Stateful per-session encoder/decoder matching `common/network/Session.cpp`.
pub struct SessionCodec {
    pub encrypter: Encrypter,
    pub encryption_enabled: bool,
}

impl SessionCodec {
    pub fn new(encrypter: Encrypter) -> Self {
        Self {
            encrypter,
            encryption_enabled: false,
        }
    }

    pub fn enable_encryption(&mut self) {
        self.encryption_enabled = true;
    }

    pub fn encode_packet(&mut self, packet: &Packet) -> Vec<u8> {
        let body = packet.encode_body();
        self.encode(packet.header(), &body, false)
    }

    /// Encode a raw `(header, body)` into framed wire bytes (with trailing `0x7e`).
    pub fn encode(&mut self, header: CommandHeader, body: &[u8], plain: bool) -> Vec<u8> {
        let mut msg = Vec::with_capacity(1 + body.len());
        msg.push(header as u8);
        msg.extend_from_slice(body);

        if plain {
            let mut w = WireWriter::with_capacity(4 + msg.len());
            w.write_u32(msg.len() as u32);
            w.write_raw(&msg);
            return w.into_bytes();
        }

        if body.len() >= COMPRESS_MIN_LENGTH && msg.len() < 65535 {
            let compressed = lz4_flex::block::compress(&msg);
            if msg.len() > compressed.len() + 1 {
                let mut cmsg = WireWriter::with_capacity(3 + compressed.len());
                cmsg.write_u8(CommandHeader::Lz4CompressHeader as u8);
                cmsg.write_u16(msg.len() as u16);
                cmsg.write_raw(&compressed);
                msg = cmsg.into_bytes();
            }
        }

        if self.encryption_enabled {
            let encrypted = self.encrypter.encrypt(&msg);
            let mut emsg = Vec::with_capacity(1 + encrypted.len());
            emsg.push(CommandHeader::EncryptHeader as u8);
            emsg.extend_from_slice(&encrypted);
            msg = emsg;
        }

        frame_encode(&msg)
    }

    /// Decode one un-delimited (stuffed) frame into `(CommandHeader, body)`.
    pub fn decode_frame(&mut self, stuffed_frame: &[u8]) -> Result<(CommandHeader, Vec<u8>), CodecError> {
        let mut decoded = byte_stuff_decode(stuffed_frame);
        if decoded.is_empty() {
            return Err(CodecError::EmptyFrame);
        }

        let mut header_byte = decoded[0];
        if header_byte == CommandHeader::EncryptHeader as u8 {
            decoded = self.encrypter.decrypt(&decoded[1..]);
            if decoded.is_empty() {
                return Err(CodecError::EmptyFrame);
            }
            header_byte = decoded[0];
        }

        if header_byte == CommandHeader::Lz4CompressHeader as u8 {
            let mut r = WireReader::new(&decoded[1..]);
            let original_size = r.read_u16()? as usize;
            let compressed = r.remaining_slice();
            decoded = lz4_flex::block::decompress(compressed, original_size)?;
            if decoded.is_empty() {
                return Err(CodecError::EmptyFrame);
            }
            header_byte = decoded[0];
        }

        let header =
            CommandHeader::from_u8(header_byte).ok_or(WireError::UnknownHeader(header_byte))?;
        let body = decoded[1..].to_vec();
        Ok((header, body))
    }

    pub fn decode_packet(&mut self, stuffed_frame: &[u8]) -> Result<Packet, CodecError> {
        let (header, body) = self.decode_frame(stuffed_frame)?;
        Ok(Packet::decode(header, &body)?)
    }
}

/// Incremental HDLC frame splitter on `0x7e`.
#[derive(Default)]
pub struct FrameBuffer {
    buf: Vec<u8>,
}

impl FrameBuffer {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Pop the next complete frame (without the `0x7e` delimiter), skipping empty frames.
    pub fn next_frame(&mut self) -> Option<Vec<u8>> {
        loop {
            let pos = self.buf.iter().position(|&b| b == NETWORK_UTILS_DELIMITER)?;
            let frame: Vec<u8> = self.buf.drain(..=pos).collect();
            let without_delim = &frame[..frame.len() - 1];
            if !without_delim.is_empty() {
                return Some(without_delim.to_vec());
            }
        }
    }
}
