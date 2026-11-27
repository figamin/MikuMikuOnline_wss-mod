use mmo_protocol::{get_trip, whirlpool_hash, AccountProperty, PlayerPosition, WireReader, WireWriter};
use std::collections::{BTreeMap, HashMap};

pub type UserId = u32;

#[derive(Debug, Clone)]
struct PropertyValue {
    revision: u32,
    encoded_value: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct AccountStore {
    users: BTreeMap<UserId, BTreeMap<AccountProperty, PropertyValue>>,
    fingerprints: HashMap<Vec<u8>, UserId>,
    positions: HashMap<UserId, PlayerPosition>,
    max_user_id: UserId,
}

impl AccountStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_user_id_from_fingerprint(&self, _fingerprint: &[u8]) -> UserId {
        // Matches `server/Account.cpp:138` (`GetUserIdFromFingerPrint` returns 0 so each session
        // registers a fresh UserID cleanly, while keeping fingerprint_map updated).
        0
    }

    pub fn register_public_key(&mut self, public_key_der: &[u8]) -> UserId {
        let fp = whirlpool_hash(public_key_der);
        if self.get_user_id_from_fingerprint(&fp) == 0 {
            self.max_user_id += 1;
            let uid = self.max_user_id;
            self.fingerprints.insert(fp, uid);
            self.set_user_name(uid, "Mikudayo");
            self.set_raw(uid, AccountProperty::PublicKey, encode_bytes(public_key_der), false);
            self.set_raw(uid, AccountProperty::Revision, 1u32.to_be_bytes().to_vec(), false);
            uid
        } else {
            0
        }
    }

    pub fn get_public_key(&self, user_id: UserId) -> Option<Vec<u8>> {
        let raw = self.get_raw(user_id, AccountProperty::PublicKey)?;
        let mut r = WireReader::new(raw);
        r.read_bytes().ok().map(|b| b.to_vec())
    }

    pub fn login(&mut self, user_id: UserId) {
        self.set_raw(user_id, AccountProperty::Login, vec![1u8], true);
    }

    pub fn logout(&mut self, user_id: UserId) {
        self.set_raw(user_id, AccountProperty::Login, vec![0u8], true);
    }

    pub fn is_logged_in(&self, user_id: UserId) -> bool {
        self.get_raw(user_id, AccountProperty::Login)
            .and_then(|b| b.first().copied())
            .unwrap_or(0)
            != 0
    }

    pub fn remove_if_logged_out(&mut self, user_id: UserId) {
        if !self.is_logged_in(user_id) {
            self.users.remove(&user_id);
            self.positions.remove(&user_id);
        }
    }

    pub fn load_initialize_data(&mut self, user_id: UserId, data: &[u8]) {
        let mut r = WireReader::new(data);
        while r.remaining() >= 2 {
            let Ok(prop_u16) = r.read_u16() else {
                break;
            };
            let Some(prop) = AccountProperty::from_u16(prop_u16) else {
                break;
            };
            match prop {
                AccountProperty::Name => {
                    if let Ok(v) = r.read_string_lossy() {
                        self.set_user_name(user_id, &v);
                    }
                }
                AccountProperty::Trip => {
                    if let Ok(v) = r.read_string_lossy() {
                        self.set_user_trip(user_id, &v);
                    }
                }
                AccountProperty::ModelName => {
                    if let Ok(v) = r.read_string_lossy() {
                        self.set_user_model_name(user_id, &v);
                    }
                }
                AccountProperty::UdpPort => {
                    let _ = r.read_u16();
                }
                _ => break,
            }
        }
    }

    pub fn set_user_name(&mut self, user_id: UserId, name: &str) {
        if !name.is_empty() && name.len() <= 32 {
            self.set_raw(user_id, AccountProperty::Name, encode_bytes(name.as_bytes()), true);
        }
    }

    pub fn get_user_name(&self, user_id: UserId) -> String {
        self.get_string(user_id, AccountProperty::Name)
    }

    pub fn set_user_trip(&mut self, user_id: UserId, trip_password: &str) {
        if !trip_password.is_empty() && trip_password.len() <= 256 {
            let trip = get_trip(trip_password);
            self.set_raw(user_id, AccountProperty::Trip, encode_bytes(trip.as_bytes()), true);
        } else {
            self.set_raw(user_id, AccountProperty::Trip, encode_bytes(&[]), true);
        }
    }

    pub fn set_user_model_name(&mut self, user_id: UserId, model: &str) {
        if !model.is_empty() && model.len() <= 64 {
            self.set_raw(
                user_id,
                AccountProperty::ModelName,
                encode_bytes(model.as_bytes()),
                true,
            );
        }
    }

    pub fn get_user_model_name(&self, user_id: UserId) -> String {
        self.get_string(user_id, AccountProperty::ModelName)
    }

    pub fn set_user_ip(&mut self, user_id: UserId, ip: &str) {
        self.set_raw(
            user_id,
            AccountProperty::IpAddress,
            encode_bytes(ip.as_bytes()),
            true,
        );
    }

    pub fn set_user_udp_port(&mut self, user_id: UserId, port: u16) {
        self.set_raw(
            user_id,
            AccountProperty::UdpPort,
            port.to_be_bytes().to_vec(),
            true,
        );
    }

    pub fn set_user_channel(&mut self, user_id: UserId, channel: u8) {
        self.set_raw(user_id, AccountProperty::Channel, vec![channel], true);
    }

    pub fn get_user_revision(&self, user_id: UserId) -> u32 {
        self.get_raw(user_id, AccountProperty::Revision)
            .and_then(|b| b.try_into().ok().map(u32::from_be_bytes))
            .unwrap_or(0)
    }

    pub fn set_user_position(&mut self, user_id: UserId, pos: PlayerPosition) {
        self.positions.insert(user_id, pos);
    }

    pub fn get_user_position(&self, user_id: UserId) -> PlayerPosition {
        self.positions.get(&user_id).copied().unwrap_or_default()
    }

    pub fn get_id_list(&self) -> Vec<UserId> {
        self.users.keys().copied().filter(|&id| id != 0).collect()
    }

    pub fn get_user_revision_patch(&self, user_id: UserId, client_rev: u32) -> Vec<u8> {
        let user_rev = self.get_user_revision(user_id);
        let mut w = WireWriter::new();
        if user_rev > client_rev {
            w.write_u32(user_id);
            w.write_u32(user_rev);
            if let Some(props) = self.users.get(&user_id) {
                for (&prop, pv) in props {
                    if pv.revision > client_rev {
                        w.write_u16(prop as u16);
                        w.write_raw(&pv.encoded_value);
                    }
                }
            }
        }
        w.into_bytes()
    }

    fn set_raw(&mut self, user_id: UserId, prop: AccountProperty, encoded_value: Vec<u8>, bump_rev: bool) {
        if user_id == 0 {
            return;
        }
        let unchanged = self
            .get_raw(user_id, prop)
            .is_some_and(|old| old == encoded_value.as_slice());
        if unchanged {
            return;
        }
        let new_rev = if bump_rev {
            self.get_user_revision(user_id) + 1
        } else {
            0
        };
        let map = self.users.entry(user_id).or_default();
        map.insert(
            prop,
            PropertyValue {
                revision: new_rev,
                encoded_value,
            },
        );
        if bump_rev {
            map.insert(
                AccountProperty::Revision,
                PropertyValue {
                    revision: 0,
                    encoded_value: new_rev.to_be_bytes().to_vec(),
                },
            );
        }
    }

    fn get_raw(&self, user_id: UserId, prop: AccountProperty) -> Option<&[u8]> {
        self.users
            .get(&user_id)
            .and_then(|m| m.get(&prop))
            .map(|pv| pv.encoded_value.as_slice())
    }

    fn get_string(&self, user_id: UserId, prop: AccountProperty) -> String {
        let Some(raw) = self.get_raw(user_id, prop) else {
            return String::new();
        };
        let mut r = WireReader::new(raw);
        r.read_string_lossy().unwrap_or_default()
    }
}

fn encode_bytes(bytes: &[u8]) -> Vec<u8> {
    let mut w = WireWriter::with_capacity(4 + bytes.len());
    w.write_bytes(bytes);
    w.into_bytes()
}
