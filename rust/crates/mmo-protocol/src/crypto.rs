use aes::Aes128;
use cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
use rand::rngs::OsRng;
use rand::RngCore;
use rsa::pss::{BlindedSigningKey, Signature as PssSignature, VerifyingKey};
use rsa::signature::{RandomizedSigner, SignatureEncoding, Verifier};
use rsa::{Oaep, RsaPrivateKey, RsaPublicKey};
use sha1::Sha1;
use sha2::{Digest, Sha512};
use thiserror::Error;
use whirlpool::Whirlpool;

pub const RSA_KEY_BITS: usize = 3072;
pub const AES_KEY_LEN: usize = 16;
pub const AES_BLOCK_LEN: usize = 16;
const TRIP_LENGTH: usize = 12;
const TRIP_CHARS: &[u8] =
    b"opt0uXE{WZABCcdvi&_gMrsmn9)<Q(TU}q5wx:DP3yFKL1Gab>|@=*8[$%NO6Ye#-!?R4ShHIJV72)f+](jklz/\\";

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("rsa error: {0}")]
    Rsa(#[from] rsa::Error),
    #[error("pkcs8 error: {0}")]
    Pkcs8(#[from] pkcs8::Error),
    #[error("spki error: {0}")]
    Spki(#[from] pkcs8::spki::Error),
    #[error("missing RSA public key")]
    MissingPublicKey,
    #[error("missing RSA private key")]
    MissingPrivateKey,
    #[error("invalid common key payload length: {0}")]
    InvalidCommonKeyLength(usize),
    #[error("invalid signature")]
    InvalidSignature,
}

/// Stateful byte-granular AES-128-CFB stream matching Crypto++ `CFB_Mode<AES>`.
///
/// Crypto++ keeps a continuous 16-byte feedback shift register across separate `ProcessData` calls,
/// producing keystream blocks on demand as bytes are consumed.
#[derive(Clone)]
pub struct Aes128Cfb {
    cipher: Aes128,
    shift_reg: [u8; AES_BLOCK_LEN],
    keystream: [u8; AES_BLOCK_LEN],
    pos: usize,
}

impl Aes128Cfb {
    pub fn new(key: &[u8; AES_KEY_LEN], iv: &[u8; AES_BLOCK_LEN]) -> Self {
        let cipher = Aes128::new(GenericArray::from_slice(key));
        Self {
            cipher,
            shift_reg: *iv,
            keystream: [0u8; AES_BLOCK_LEN],
            pos: AES_BLOCK_LEN,
        }
    }

    fn refill(&mut self) {
        let mut block = GenericArray::clone_from_slice(&self.shift_reg);
        self.cipher.encrypt_block(&mut block);
        self.keystream.copy_from_slice(&block);
        self.pos = 0;
    }

    pub fn encrypt(&mut self, input: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(input.len());
        for &b in input {
            if self.pos >= AES_BLOCK_LEN {
                self.refill();
            }
            let c = b ^ self.keystream[self.pos];
            self.shift_reg[self.pos] = c;
            self.pos += 1;
            out.push(c);
        }
        out
    }

    pub fn decrypt(&mut self, input: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(input.len());
        for &c in input {
            if self.pos >= AES_BLOCK_LEN {
                self.refill();
            }
            let p = c ^ self.keystream[self.pos];
            self.shift_reg[self.pos] = c;
            self.pos += 1;
            out.push(p);
        }
        out
    }
}

pub struct Encrypter {
    common_key: [u8; AES_KEY_LEN],
    common_key_iv: [u8; AES_BLOCK_LEN],
    aes_encrypt: Aes128Cfb,
    aes_decrypt: Aes128Cfb,
    private_key: Option<RsaPrivateKey>,
    public_key: Option<RsaPublicKey>,
}

impl Encrypter {
    /// Generate a fresh random AES-128 common key/IV and an RSA-3072 keypair.
    pub fn generate() -> Result<Self, CryptoError> {
        let mut rng = OsRng;
        let private_key = RsaPrivateKey::new(&mut rng, RSA_KEY_BITS)?;
        let public_key = RsaPublicKey::from(&private_key);
        Ok(Self::from_keypair(Some(public_key), Some(private_key)))
    }

    /// Create an Encrypter with random AES session key and no RSA keys yet (e.g. server session
    /// before receiving client's public key, or client loading saved keys).
    pub fn new_empty() -> Self {
        Self::from_keypair(None, None)
    }

    pub fn from_keypair(
        public_key: Option<RsaPublicKey>,
        private_key: Option<RsaPrivateKey>,
    ) -> Self {
        let mut common_key = [0u8; AES_KEY_LEN];
        let mut common_key_iv = [0u8; AES_BLOCK_LEN];
        OsRng.fill_bytes(&mut common_key);
        OsRng.fill_bytes(&mut common_key_iv);
        let aes_encrypt = Aes128Cfb::new(&common_key, &common_key_iv);
        let aes_decrypt = Aes128Cfb::new(&common_key, &common_key_iv);
        Self {
            common_key,
            common_key_iv,
            aes_encrypt,
            aes_decrypt,
            private_key,
            public_key,
        }
    }

    pub fn encrypt(&mut self, data: &[u8]) -> Vec<u8> {
        self.aes_encrypt.encrypt(data)
    }

    pub fn decrypt(&mut self, data: &[u8]) -> Vec<u8> {
        self.aes_decrypt.decrypt(data)
    }

    pub fn set_public_key_der(&mut self, der: &[u8]) -> Result<(), CryptoError> {
        if der.is_empty() {
            return Ok(());
        }
        self.public_key = Some(RsaPublicKey::from_public_key_der(der)?);
        Ok(())
    }

    pub fn set_private_key_der(&mut self, der: &[u8]) -> Result<(), CryptoError> {
        if der.is_empty() {
            return Ok(());
        }
        let priv_key = RsaPrivateKey::from_pkcs8_der(der)?;
        if self.public_key.is_none() {
            self.public_key = Some(RsaPublicKey::from(&priv_key));
        }
        self.private_key = Some(priv_key);
        Ok(())
    }

    pub fn public_key_der(&self) -> Result<Vec<u8>, CryptoError> {
        let pk = self
            .public_key
            .as_ref()
            .ok_or(CryptoError::MissingPublicKey)?;
        Ok(pk.to_public_key_der()?.into_vec())
    }

    pub fn private_key_der(&self) -> Result<Vec<u8>, CryptoError> {
        let sk = self
            .private_key
            .as_ref()
            .ok_or(CryptoError::MissingPrivateKey)?;
        Ok(sk.to_pkcs8_der()?.as_bytes().to_vec())
    }

    pub fn public_encrypt(&self, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let pk = self
            .public_key
            .as_ref()
            .ok_or(CryptoError::MissingPublicKey)?;
        let mut rng = OsRng;
        Ok(pk.encrypt(&mut rng, Oaep::new::<Sha1>(), data)?)
    }

    pub fn public_decrypt(&self, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let sk = self
            .private_key
            .as_ref()
            .ok_or(CryptoError::MissingPrivateKey)?;
        Ok(sk.decrypt(Oaep::new::<Sha1>(), data)?)
    }

    pub fn get_crypted_common_key(&self) -> Result<Vec<u8>, CryptoError> {
        let mut combined = [0u8; AES_KEY_LEN + AES_BLOCK_LEN];
        combined[..AES_KEY_LEN].copy_from_slice(&self.common_key);
        combined[AES_KEY_LEN..].copy_from_slice(&self.common_key_iv);
        self.public_encrypt(&combined)
    }

    pub fn set_crypted_common_key(&mut self, encrypted: &[u8]) -> Result<(), CryptoError> {
        let key_bytes = self.public_decrypt(encrypted)?;
        if key_bytes.len() < AES_KEY_LEN + AES_BLOCK_LEN {
            return Err(CryptoError::InvalidCommonKeyLength(key_bytes.len()));
        }
        self.common_key.copy_from_slice(&key_bytes[..AES_KEY_LEN]);
        self.common_key_iv
            .copy_from_slice(&key_bytes[AES_KEY_LEN..AES_KEY_LEN + AES_BLOCK_LEN]);
        self.aes_encrypt = Aes128Cfb::new(&self.common_key, &self.common_key_iv);
        self.aes_decrypt = Aes128Cfb::new(&self.common_key, &self.common_key_iv);
        Ok(())
    }

    pub fn check_key_pair(&self) -> bool {
        let test_data = b"test";
        let Ok(enc) = self.public_encrypt(test_data) else {
            return false;
        };
        let Ok(dec) = self.public_decrypt(&enc) else {
            return false;
        };
        dec.starts_with(test_data)
    }

    pub fn public_key_fingerprint(&self) -> Result<Vec<u8>, CryptoError> {
        Ok(whirlpool_hash(&self.public_key_der()?))
    }
}

/// Whirlpool 64-byte digest matching `Encrypter::GetHash`.
pub fn whirlpool_hash(data: &[u8]) -> Vec<u8> {
    let mut hasher = Whirlpool::new();
    hasher.update(data);
    hasher.finalize().to_vec()
}

/// SHA-512 64-byte digest matching `Encrypter::GetTripHash`.
fn sha512_hash(data: &[u8]) -> Vec<u8> {
    let mut hasher = Sha512::new();
    hasher.update(data);
    hasher.finalize().to_vec()
}

/// Exact tripcode derivation matching `common/network/Encrypter.cpp::GetTrip`.
pub fn get_trip(password: &str) -> String {
    let pw = password.as_bytes();
    let mut digest = sha512_hash(pw);
    for _ in 0..20 {
        let mut left_in = Vec::with_capacity(digest.len() + pw.len());
        left_in.extend_from_slice(&digest);
        left_in.extend_from_slice(pw);
        let mut next = sha512_hash(&left_in);

        let mut right_in = Vec::with_capacity(pw.len() + digest.len());
        right_in.extend_from_slice(pw);
        right_in.extend_from_slice(&digest);
        next.extend_from_slice(&whirlpool_hash(&right_in));
        digest = next;
    }

    let pattern_size = TRIP_CHARS.len();
    let mut out = String::with_capacity(TRIP_LENGTH);
    for &b in &digest[..TRIP_LENGTH.min(digest.len())] {
        out.push(TRIP_CHARS[(b as usize) % pattern_size] as char);
    }
    out
}

/// RSA-PSS SHA1 signer/verifier matching `common/network/Signature.cpp`.
pub struct Signer {
    private_key: Option<RsaPrivateKey>,
    public_key: Option<RsaPublicKey>,
}

impl Signer {
    pub fn generate() -> Result<Self, CryptoError> {
        let mut rng = OsRng;
        let private_key = RsaPrivateKey::new(&mut rng, RSA_KEY_BITS)?;
        let public_key = RsaPublicKey::from(&private_key);
        Ok(Self {
            private_key: Some(private_key),
            public_key: Some(public_key),
        })
    }

    pub fn from_public_der(der: &[u8]) -> Result<Self, CryptoError> {
        let public_key = if der.is_empty() {
            None
        } else {
            Some(RsaPublicKey::from_public_key_der(der)?)
        };
        Ok(Self {
            private_key: None,
            public_key,
        })
    }

    pub fn sign(&self, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let sk = self
            .private_key
            .as_ref()
            .ok_or(CryptoError::MissingPrivateKey)?;
        let signing_key = BlindedSigningKey::<Sha1>::new(sk.clone());
        let mut rng = OsRng;
        let sig: PssSignature = signing_key.sign_with_rng(&mut rng, data);
        Ok(sig.to_bytes().to_vec())
    }

    pub fn verify(&self, data: &[u8], signature: &[u8]) -> Result<(), CryptoError> {
        let pk = self
            .public_key
            .as_ref()
            .ok_or(CryptoError::MissingPublicKey)?;
        let verifying_key = VerifyingKey::<Sha1>::new(pk.clone());
        let sig = PssSignature::try_from(signature).map_err(|_| CryptoError::InvalidSignature)?;
        verifying_key
            .verify(data, &sig)
            .map_err(|_| CryptoError::InvalidSignature)
    }

    pub fn public_key_der(&self) -> Result<Vec<u8>, CryptoError> {
        let pk = self
            .public_key
            .as_ref()
            .ok_or(CryptoError::MissingPublicKey)?;
        Ok(pk.to_public_key_der()?.into_vec())
    }
}
