use serde_json::Value;
use thiserror::Error;

const BOOST_ARCHIVE_SIGNATURE: &str = "serialization::archive";
const BOOST_ARCHIVE_VERSION: u32 = 12;

#[derive(Debug, Error)]
pub enum PTreeError {
    #[error("unexpected end of boost text archive")]
    UnexpectedEof,
    #[error("invalid boost archive signature")]
    InvalidSignature,
    #[error("invalid integer token in boost archive: {0}")]
    InvalidInt(String),
    #[error("invalid string length in boost archive: {0}")]
    InvalidStringLen(usize),
}

/// Ordered key-value tree matching `boost::property_tree::ptree`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PTree {
    pub data: String,
    pub children: Vec<(String, PTree)>,
}

impl PTree {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_data(data: impl Into<String>) -> Self {
        Self {
            data: data.into(),
            children: Vec::new(),
        }
    }

    pub fn push(&mut self, key: impl Into<String>, child: PTree) {
        self.children.push((key.into(), child));
    }

    pub fn put(&mut self, key: impl Into<String>, val: impl Into<String>) {
        let key = key.into();
        let val = val.into();
        if let Some((_, existing)) = self.children.iter_mut().find(|(k, _)| k == &key) {
            existing.data = val;
        } else {
            self.children.push((key, PTree::with_data(val)));
        }
    }

    pub fn get_child(&self, key: &str) -> Option<&PTree> {
        self.children.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn get_path(&self, path: &str) -> Option<&PTree> {
        let mut cur = self;
        for part in path.split('.') {
            cur = cur.get_child(part)?;
        }
        Some(cur)
    }

    pub fn get_str(&self, path: &str) -> Option<&str> {
        self.get_path(path).map(|p| p.data.as_str())
    }

    pub fn from_json_value(v: &Value) -> Self {
        match v {
            Value::Null => PTree::new(),
            Value::Bool(b) => PTree::with_data(if *b { "true" } else { "false" }),
            Value::Number(n) => PTree::with_data(n.to_string()),
            Value::String(s) => PTree::with_data(s.clone()),
            Value::Array(arr) => {
                let mut pt = PTree::new();
                for item in arr {
                    pt.push("", Self::from_json_value(item));
                }
                pt
            }
            Value::Object(map) => {
                let mut pt = PTree::new();
                for (k, val) in map {
                    pt.push(k.clone(), Self::from_json_value(val));
                }
                pt
            }
        }
    }

    /// Serialize to exact Boost 1.58 `boost::archive::text_oarchive` format.
    pub fn to_boost_text_archive(&self) -> String {
        let mut writer = BoostTextWriter::new();
        writer.write_str(BOOST_ARCHIVE_SIGNATURE);
        writer.write_u32(BOOST_ARCHIVE_VERSION);
        let mut state = ArchiveState::default();
        self.write_boost(&mut writer, &mut state);
        writer.out
    }

    fn write_boost(&self, w: &mut BoostTextWriter, state: &mut ArchiveState) {
        if !state.seen_ptree {
            state.seen_ptree = true;
            w.write_u32(0); // class version
            w.write_u32(0); // tracking flag
        }
        w.write_u32(self.children.len() as u32);
        w.write_u32(0); // item_version
        for (key, child) in &self.children {
            if !state.seen_pair {
                state.seen_pair = true;
                w.write_u32(0); // class version
                w.write_u32(0); // tracking flag
            }
            w.write_str(key);
            child.write_boost(w, state);
        }
        w.write_str(&self.data);
    }

    /// Deserialize from Boost 1.58 `boost::archive::text_iarchive` format.
    pub fn from_boost_text_archive(input: &str) -> Result<Self, PTreeError> {
        let mut r = BoostTextReader::new(input.as_bytes());
        let sig = r.read_string()?;
        if sig != BOOST_ARCHIVE_SIGNATURE {
            return Err(PTreeError::InvalidSignature);
        }
        let _ver = r.read_usize()?;
        let mut state = ArchiveState::default();
        Self::read_boost(&mut r, &mut state)
    }

    fn read_boost(r: &mut BoostTextReader<'_>, state: &mut ArchiveState) -> Result<Self, PTreeError> {
        if !state.seen_ptree {
            state.seen_ptree = true;
            let _class_ver = r.read_usize()?;
            let _tracking = r.read_usize()?;
        }
        let count = r.read_usize()?;
        let _item_ver = r.read_usize()?;
        let mut children = Vec::with_capacity(count.min(4096));
        for _ in 0..count {
            if !state.seen_pair {
                state.seen_pair = true;
                let _pair_ver = r.read_usize()?;
                let _pair_tracking = r.read_usize()?;
            }
            let key = r.read_string()?;
            let val = Self::read_boost(r, state)?;
            children.push((key, val));
        }
        let data = r.read_string()?;
        Ok(Self { data, children })
    }
}

#[derive(Default)]
struct ArchiveState {
    seen_ptree: bool,
    seen_pair: bool,
}

struct BoostTextWriter {
    out: String,
    first: bool,
}

impl BoostTextWriter {
    fn new() -> Self {
        Self {
            out: String::new(),
            first: true,
        }
    }

    fn space(&mut self) {
        if self.first {
            self.first = false;
        } else {
            self.out.push(' ');
        }
    }

    fn write_u32(&mut self, v: u32) {
        self.space();
        use std::fmt::Write;
        let _ = write!(&mut self.out, "{v}");
    }

    fn write_str(&mut self, s: &str) {
        self.space();
        use std::fmt::Write;
        let _ = write!(&mut self.out, "{} ", s.len());
        self.out.push_str(s);
    }
}

struct BoostTextReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> BoostTextReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn read_token(&mut self) -> Result<&'a str, PTreeError> {
        self.skip_ws();
        if self.pos >= self.bytes.len() {
            return Err(PTreeError::UnexpectedEof);
        }
        let start = self.pos;
        while self.pos < self.bytes.len() && !self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| PTreeError::InvalidInt("utf8".into()))
    }

    fn read_usize(&mut self) -> Result<usize, PTreeError> {
        let tok = self.read_token()?;
        tok.parse::<usize>()
            .map_err(|_| PTreeError::InvalidInt(tok.to_string()))
    }

    fn read_string(&mut self) -> Result<String, PTreeError> {
        let len = self.read_usize()?;
        // Boost writes a single space separator between length and raw bytes.
        if self.pos >= self.bytes.len() {
            if len == 0 {
                return Ok(String::new());
            }
            return Err(PTreeError::UnexpectedEof);
        }
        if self.bytes[self.pos] == b' ' {
            self.pos += 1;
        }
        if self.pos + len > self.bytes.len() {
            return Err(PTreeError::InvalidStringLen(len));
        }
        let slice = &self.bytes[self.pos..self.pos + len];
        self.pos += len;
        Ok(String::from_utf8_lossy(slice).into_owned())
    }
}
