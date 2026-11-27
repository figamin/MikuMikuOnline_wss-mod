use crate::config::{parse_flat_xml, write_flat_xml};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use mmo_protocol::{encode_account_init_data, Encrypter};

#[derive(Debug, Clone)]
pub struct AccountState {
    pub name: String,
    pub trip_passwd: String,
    pub model_name: String,
    pub udp_port: u16,
    pub host: String,
    pub public_key_der: Vec<u8>,
    pub private_key_der: Vec<u8>,
}

impl Default for AccountState {
    fn default() -> Self {
        #[cfg(target_arch = "wasm32")]
        let default_host = "ws://127.0.0.1:39392".to_string();
        #[cfg(not(target_arch = "wasm32"))]
        let default_host = "127.0.0.1".to_string();

        Self {
            name: "Mikudayo".into(),
            trip_passwd: String::new(),
            model_name: "char:初音ミク".into(),
            udp_port: 39391,
            host: default_host,
            public_key_der: Vec::new(),
            private_key_der: Vec::new(),
        }
    }
}

impl AccountState {
    pub fn load() -> Self {
        let mut st = Self::default();

        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Ok(xml) = std::fs::read_to_string("./user/account.xml") {
                st.apply_xml(&xml);
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            if let Some(storage) = crate::config::web_local_storage() {
                if let Ok(Some(xml)) = storage.get_item("mmo_account_xml") {
                    st.apply_xml(&xml);
                }
            }
        }

        if st.public_key_der.is_empty() || st.private_key_der.is_empty() {
            if let Ok(enc) = Encrypter::generate() {
                if let (Ok(pub_d), Ok(priv_d)) = (enc.public_key_der(), enc.private_key_der()) {
                    st.public_key_der = pub_d;
                    st.private_key_der = priv_d;
                }
            }
        }

        st.save();
        st
    }

    pub fn save(&self) {
        let pub_b64 = B64.encode(&self.public_key_der);
        let priv_b64 = B64.encode(&self.private_key_der);
        let udp_s = self.udp_port.to_string();
        let xml = write_flat_xml(&[
            ("name", &self.name),
            ("trip_passwd", &self.trip_passwd),
            ("model_name", &self.model_name),
            ("udp_port", &udp_s),
            ("host", &self.host),
            ("public_key", &pub_b64),
            ("private_key", &priv_b64),
        ]);

        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = std::fs::create_dir_all("./user");
            let _ = std::fs::write("./user/account.xml", xml);
        }

        #[cfg(target_arch = "wasm32")]
        {
            if let Some(storage) = crate::config::web_local_storage() {
                let _ = storage.set_item("mmo_account_xml", &xml);
            }
        }
    }

    fn apply_xml(&mut self, xml: &str) {
        let kv = parse_flat_xml(xml);
        if let Some(v) = kv.get("name") { self.name = v.clone(); }
        if let Some(v) = kv.get("trip_passwd") { self.trip_passwd = v.clone(); }
        if let Some(v) = kv.get("model_name") { self.model_name = v.clone(); }
        if let Some(v) = kv.get("udp_port").and_then(|s| s.parse().ok()) { self.udp_port = v; }
        if let Some(v) = kv.get("host") { self.host = v.clone(); }
        if let Some(v) = kv.get("public_key") {
            if let Ok(d) = B64.decode(v.trim()) {
                self.public_key_der = d;
            }
        }
        if let Some(v) = kv.get("private_key") {
            if let Ok(d) = B64.decode(v.trim()) {
                self.private_key_der = d;
            }
        }
    }

    pub fn serialized_init_data(&self) -> Vec<u8> {
        encode_account_init_data(&self.name, &self.model_name, &self.trip_passwd, self.udp_port)
    }
}
