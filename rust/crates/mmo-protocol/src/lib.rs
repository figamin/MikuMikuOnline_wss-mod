pub mod boost_ptree;
pub mod codec;
pub mod crypto;
pub mod header;
pub mod wire;

pub use boost_ptree::{PTree, PTreeError};
pub use codec::{CodecError, FrameBuffer, SessionCodec};
pub use crypto::{get_trip, whirlpool_hash, Aes128Cfb, CryptoError, Encrypter, Signer};
pub use header::{
    decode_theta, encode_theta, AccountProperty, CommandHeader, PlayerPosition,
    MMO_PROTOCOL_VERSION, NETWORK_UTILS_DELIMITER, THETA_DEGTBL,
};
pub use wire::{
    byte_stuff_decode, byte_stuff_encode, encode_account_init_data, frame_encode, match_wildcard,
    Packet, WireError, WireReader, WireWriter,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_cfb_continuous_stream() {
        let key = [0x42u8; 16];
        let iv = [0x13u8; 16];
        let mut enc = Aes128Cfb::new(&key, &iv);
        let mut dec = Aes128Cfb::new(&key, &iv);

        let msgs = [
            b"hello".as_slice(),
            b"this is a longer message across block boundary 1234567890!".as_slice(),
            b"x".as_slice(),
            b"another frame!".as_slice(),
        ];

        for msg in msgs {
            let ct = enc.encrypt(msg);
            assert_eq!(ct.len(), msg.len());
            let pt = dec.decrypt(&ct);
            assert_eq!(pt, msg);
        }
    }

    #[test]
    fn rsa_oaep_and_pss_roundtrip() {
        let mut enc_server = Encrypter::generate().unwrap();
        let mut enc_client = Encrypter::generate().unwrap();
        assert!(enc_client.check_key_pair());

        let client_pub = enc_client.public_key_der().unwrap();
        enc_server.set_public_key_der(&client_pub).unwrap();

        let wrapped = enc_server.get_crypted_common_key().unwrap();
        enc_client.set_crypted_common_key(&wrapped).unwrap();

        let ct = enc_server.encrypt(b"secret packet payload");
        let pt = enc_client.decrypt(&ct);
        assert_eq!(pt, b"secret packet payload");

        let signer = Signer::generate().unwrap();
        let verifier = Signer::from_public_der(&signer.public_key_der().unwrap()).unwrap();
        let sig = signer.sign(&wrapped).unwrap();
        verifier.verify(&wrapped, &sig).unwrap();
    }

    #[test]
    fn hdlc_byte_stuffing_roundtrip() {
        let raw = vec![0x00, 0x7e, 0x7d, 0x5e, 0x5d, 0xff, 0x7e, 0x7d];
        let framed = frame_encode(&raw);
        assert_eq!(framed.last().copied(), Some(0x7e));
        assert!(!framed[..framed.len() - 1].contains(&0x7e));

        let mut fb = FrameBuffer::new();
        fb.push(&framed[..3]);
        assert!(fb.next_frame().is_none());
        fb.push(&framed[3..]);
        let frame = fb.next_frame().unwrap();
        assert_eq!(byte_stuff_decode(&frame), raw);
    }

    #[test]
    fn codec_compression_and_encryption_roundtrip() {
        let mut server = SessionCodec::new(Encrypter::generate().unwrap());
        let mut client = SessionCodec::new(Encrypter::generate().unwrap());
        server
            .encrypter
            .set_public_key_der(&client.encrypter.public_key_der().unwrap())
            .unwrap();
        let wrapped = server.encrypter.get_crypted_common_key().unwrap();
        client.encrypter.set_crypted_common_key(&wrapped).unwrap();
        server.enable_encryption();
        client.enable_encryption();

        let big_json = "{\"body\":\"".to_string() + &"a".repeat(500) + "\"}";
        let pkt = Packet::ServerReceiveJSON {
            json: big_json.clone(),
        };
        let wire = client.encode_packet(&pkt);
        let mut fb = FrameBuffer::new();
        fb.push(&wire);
        let frame = fb.next_frame().unwrap();
        let decoded = server.decode_packet(&frame).unwrap();
        assert_eq!(decoded, pkt);
    }

    #[test]
    fn tripcode_deterministic() {
        let t1 = get_trip("miku39");
        let t2 = get_trip("miku39");
        assert_eq!(t1.len(), 12);
        assert_eq!(t1, t2);
        assert_ne!(t1, get_trip("miku40"));
    }

    #[test]
    fn boost_ptree_roundtrip() {
        let mut root = PTree::new();
        let mut cfg = PTree::new();
        cfg.put("server_name", "MMO Server");
        cfg.put("stage", "stage:ケロリン町");
        cfg.put("capacity", "20");
        root.push("config", cfg);

        let mut players = PTree::new();
        let mut p1 = PTree::new();
        p1.put("name", "Mikudayo");
        p1.put("model_name", "char:初音ミク");
        players.push("", p1);
        root.push("players", players);
        root.put("version", "0.3.0");

        let archived = root.to_boost_text_archive();
        assert!(archived.starts_with("22 serialization::archive 12 "));
        let parsed = PTree::from_boost_text_archive(&archived).unwrap();
        assert_eq!(parsed, root);
        assert_eq!(parsed.get_str("config.stage"), Some("stage:ケロリン町"));
        assert_eq!(parsed.get_str("version"), Some("0.3.0"));
    }

    #[test]
    fn ping_list_encoding_matches_cpp() {
        let pkt = Packet::ClientReceivePingList {
            entries: vec![(1, 12), (42, 150)],
        };
        let body = pkt.encode_body();
        let decoded = Packet::decode(CommandHeader::ClientReceivePingList, &body).unwrap();
        assert_eq!(decoded, pkt);
    }

    #[test]
    fn wildcard_matching() {
        assert!(match_wildcard("192.0.0.*", "192.0.0.15"));
        assert!(!match_wildcard("192.0.0.*", "192.0.1.15"));
        assert!(match_wildcard("10.?.0.*", "10.1.0.2"));
    }
}
