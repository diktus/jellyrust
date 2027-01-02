use aes::Aes256;
use aes_gcm::{
    aead::{Aead, KeyInit as AeadKeyInit},
    Aes256Gcm, Nonce,
};
use ctr::cipher::{KeyIvInit, StreamCipher, StreamCipherSeek};
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};

use crate::error::{AppError, AppResult};

type Aes256Ctr = ctr::Ctr128BE<Aes256>;
type HmacSha256 = Hmac<Sha256>;

/// Magic 8-byte header identifying a JellyRust Vault v1 encrypted stream (`JRV1ENCR`).
pub const JRV1_MAGIC: &[u8; 8] = b"JRV1ENCR";
/// Total header length in bytes: 8B magic + 8B plaintext size (u64 BE) + 16B random CTR IV.
pub const JRV1_HEADER_LEN: u64 = 32;
/// Filename prefix for vault-encrypted Drive file/folder names (deterministic Base32Hex).
pub const JRV1_NAME_PREFIX: &str = "jrv1_";

const BASE32HEX_ALPHABET: &[u8; 32] = b"0123456789abcdefghijklmnopqrstuv";
const RECOVERY_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789"; // unambiguous Crockford-like

/// Parsed 32-byte header stored at the start of every `JRV1` encrypted file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Jrv1Header {
    pub plaintext_size: u64,
    pub iv: [u8; 16],
}

impl Jrv1Header {
    pub fn new(plaintext_size: u64) -> Self {
        let mut iv = [0u8; 16];
        OsRng.fill_bytes(&mut iv);
        Self { plaintext_size, iv }
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        let mut buf = [0u8; 32];
        buf[0..8].copy_from_slice(JRV1_MAGIC);
        buf[8..16].copy_from_slice(&self.plaintext_size.to_be_bytes());
        buf[16..32].copy_from_slice(&self.iv);
        buf
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < JRV1_HEADER_LEN as usize {
            return None;
        }
        if &bytes[0..8] != JRV1_MAGIC {
            return None;
        }
        let mut size_arr = [0u8; 8];
        size_arr.copy_from_slice(&bytes[8..16]);
        let plaintext_size = u64::from_be_bytes(size_arr);

        let mut iv = [0u8; 16];
        iv.copy_from_slice(&bytes[16..32]);

        Some(Self { plaintext_size, iv })
    }

    pub fn encrypted_total_size(&self) -> u64 {
        self.plaintext_size.saturating_add(JRV1_HEADER_LEN)
    }
}

/// Cryptographic keyset derived from a single 256-bit Master Key via HMAC-SHA256.
#[derive(Clone)]
pub struct VaultKeys {
    master_key: [u8; 32],
    file_key: [u8; 32],
    name_key: [u8; 32],
    name_nonce_key: [u8; 32],
    fingerprint: String,
}

impl std::fmt::Debug for VaultKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultKeys")
            .field("fingerprint", &self.fingerprint)
            .finish()
    }
}

impl VaultKeys {
    pub fn generate() -> Self {
        let mut master = [0u8; 32];
        OsRng.fill_bytes(&mut master);
        Self::from_master_key(master)
    }

    pub fn from_master_key(master_key: [u8; 32]) -> Self {
        let file_key = derive_subkey(&master_key, b"jellyrust-vault-v1:file-ctr-key");
        let name_key = derive_subkey(&master_key, b"jellyrust-vault-v1:name-gcm-key");
        let name_nonce_key = derive_subkey(&master_key, b"jellyrust-vault-v1:name-siv-nonce");

        let mut fp_hasher = Sha256::new();
        fp_hasher.update(b"jellyrust-vault-v1:fingerprint:");
        fp_hasher.update(master_key);
        let fp = fp_hasher.finalize();
        let fingerprint = format!(
            "{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}",
            fp[0], fp[1], fp[2], fp[3], fp[4], fp[5]
        );

        Self {
            master_key,
            file_key,
            name_key,
            name_nonce_key,
            fingerprint,
        }
    }

    pub fn master_key_bytes(&self) -> &[u8; 32] {
        &self.master_key
    }

    pub fn master_key_hex(&self) -> String {
        hex_encode(&self.master_key)
    }

    pub fn from_master_key_hex(raw: &str) -> AppResult<Self> {
        let bytes = hex_decode(raw.trim())?;
        if bytes.len() != 32 {
            return Err(AppError::BadRequest(
                "Master key vault tidak valid (harus 32 byte)".into(),
            ));
        }
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&bytes);
        Ok(Self::from_master_key(arr))
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// Encodes the 32-byte Master Key + 3-byte SHA-256 checksum into a human-friendly
    /// typo-checked Recovery Code: `JRV1-XXXX-XXXX-...` (14 groups of 4 chars).
    pub fn to_recovery_code(&self) -> String {
        let checksum = recovery_checksum(&self.master_key);
        let mut payload = [0u8; 35];
        payload[0..32].copy_from_slice(&self.master_key);
        payload[32..35].copy_from_slice(&checksum);

        let encoded = base32_encode(&payload, RECOVERY_ALPHABET);
        let mut out = String::from("JRV1");
        for chunk in encoded.as_bytes().chunks(4) {
            out.push('-');
            out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        }
        out
    }

    /// Parses and validates a Recovery Code (`JRV1-...`), verifying its 24-bit SHA-256 checksum.
    pub fn from_recovery_code(input: &str) -> AppResult<Self> {
        let cleaned: String = input
            .trim()
            .to_uppercase()
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .collect();

        let body = cleaned.strip_prefix("JRV1").ok_or_else(|| {
            AppError::BadRequest(
                "Format Recovery Code tidak valid (harus diawali dengan 'JRV1-')".into(),
            )
        })?;

        let decoded = base32_decode(body, RECOVERY_ALPHABET).map_err(|e| {
            AppError::BadRequest(format!("Recovery Code mengandung karakter tidak valid: {e}"))
        })?;

        if decoded.len() != 35 {
            return Err(AppError::BadRequest(format!(
                "Panjang Recovery Code tidak sesuai (ditemukan {} byte, seharusnya 35 byte). Periksa kembali apakah ada huruf yang terpotong.",
                decoded.len()
            )));
        }

        let mut master = [0u8; 32];
        master.copy_from_slice(&decoded[0..32]);
        let expected = recovery_checksum(&master);
        if decoded[32..35] != expected {
            return Err(AppError::BadRequest(
                "Checksum Recovery Code tidak cocok — pastikan tidak ada kesalahan ketik.".into(),
            ));
        }

        Ok(Self::from_master_key(master))
    }

    /// Creates a streaming AES-256-CTR cipher positioned at `plaintext_offset` in O(1) time.
    pub fn cipher_at(&self, iv: &[u8; 16], plaintext_offset: u64) -> Aes256Ctr {
        let mut cipher = Aes256Ctr::new(&self.file_key.into(), iv.into());
        if plaintext_offset > 0 {
            cipher.seek(plaintext_offset);
        }
        cipher
    }

    /// Encrypts an entire small buffer (e.g., `.srt`, `.vtt`, `.nfo`, poster) with a fresh 32-byte `JRV1` header.
    pub fn encrypt_buffer(&self, plaintext: &[u8]) -> Vec<u8> {
        let header = Jrv1Header::new(plaintext.len() as u64);
        let mut out = Vec::with_capacity(JRV1_HEADER_LEN as usize + plaintext.len());
        out.extend_from_slice(&header.to_bytes());
        out.extend_from_slice(plaintext);
        let mut cipher = self.cipher_at(&header.iv, 0);
        cipher.apply_keystream(&mut out[JRV1_HEADER_LEN as usize..]);
        out
    }

    /// Decrypts a small buffer if it carries the `JRV1ENCR` magic header; returns `None` if plaintext.
    pub fn try_decrypt_buffer(&self, data: &[u8]) -> Option<Vec<u8>> {
        let header = Jrv1Header::from_bytes(data)?;
        let body = &data[JRV1_HEADER_LEN as usize..];
        let take_len = (header.plaintext_size as usize).min(body.len());
        let mut out = body[..take_len].to_vec();
        let mut cipher = self.cipher_at(&header.iv, 0);
        cipher.apply_keystream(&mut out);
        Some(out)
    }

    /// Deterministically encrypts a filename or folder name into a Drive-safe `jrv1_<base32hex>` token
    /// using AES-256-GCM with an HMAC-derived SIV nonce (reversible to exact UTF-8 original name).
    pub fn encrypt_name(&self, plaintext_name: &str) -> AppResult<String> {
        let trimmed = plaintext_name.trim();
        if trimmed.is_empty() {
            return Err(AppError::BadRequest("Nama file tidak boleh kosong".into()));
        }
        if is_encrypted_name(trimmed) {
            return Ok(trimmed.to_string());
        }

        let mut mac = <HmacSha256 as Mac>::new_from_slice(&self.name_nonce_key)
            .map_err(|_| AppError::Internal("HMAC key init failed".into()))?;
        mac.update(trimmed.as_bytes());
        let digest = mac.finalize().into_bytes();
        let mut nonce_bytes = [0u8; 12];
        nonce_bytes.copy_from_slice(&digest[0..12]);

        let cipher = Aes256Gcm::new_from_slice(&self.name_key)
            .map_err(|_| AppError::Internal("AES-GCM key init failed".into()))?;
        let ciphertext = cipher
            .encrypt(Nonce::from_slice(&nonce_bytes), trimmed.as_bytes())
            .map_err(|_| AppError::Internal("Filename encryption failed".into()))?;

        let mut raw = Vec::with_capacity(12 + ciphertext.len());
        raw.extend_from_slice(&nonce_bytes);
        raw.extend_from_slice(&ciphertext);

        Ok(format!(
            "{JRV1_NAME_PREFIX}{}",
            base32_encode(&raw, BASE32HEX_ALPHABET)
        ))
    }

    /// Attempts to decrypt a `jrv1_<base32hex>` Drive filename/folder name back to its original UTF-8 name.
    /// Returns `Ok(None)` if the name is not vault-encrypted (plaintext) or does not match this key.
    pub fn try_decrypt_name(&self, drive_name: &str) -> Option<String> {
        let rest = drive_name.trim().strip_prefix(JRV1_NAME_PREFIX)?;
        // Strip any trailing duplicate suffix Google Drive might append like " (1)"
        let core = rest.split_whitespace().next().unwrap_or(rest);
        let raw = base32_decode(core, BASE32HEX_ALPHABET).ok()?;
        if raw.len() < 12 + 16 {
            return None;
        }
        let nonce = Nonce::from_slice(&raw[0..12]);
        let cipher = Aes256Gcm::new_from_slice(&self.name_key).ok()?;
        let plaintext = cipher.decrypt(nonce, &raw[12..]).ok()?;
        String::from_utf8(plaintext).ok()
    }
}

pub fn is_encrypted_name(name: &str) -> bool {
    name.trim().starts_with(JRV1_NAME_PREFIX)
}

fn derive_subkey(master: &[u8; 32], label: &[u8]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(master).expect("HMAC accepts any key size");
    mac.update(label);
    let bytes = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    out
}

fn recovery_checksum(master: &[u8; 32]) -> [u8; 3] {
    let mut h = Sha256::new();
    h.update(b"jellyrust-vault-v1:recovery-check:");
    h.update(master);
    let d = h.finalize();
    [d[0], d[1], d[2]]
}

fn base32_encode(data: &[u8], alphabet: &[u8; 32]) -> String {
    let mut out = String::with_capacity((data.len() * 8 + 4) / 5);
    let mut buffer: u32 = 0;
    let mut bits_left: u8 = 0;

    for &b in data {
        buffer = (buffer << 8) | u32::from(b);
        bits_left += 8;
        while bits_left >= 5 {
            bits_left -= 5;
            let idx = ((buffer >> bits_left) & 0x1F) as usize;
            out.push(alphabet[idx] as char);
        }
    }
    if bits_left > 0 {
        let idx = ((buffer << (5 - bits_left)) & 0x1F) as usize;
        out.push(alphabet[idx] as char);
    }
    out
}

fn base32_decode(input: &str, alphabet: &[u8; 32]) -> Result<Vec<u8>, String> {
    let mut rev = [255u8; 128];
    for (i, &ch) in alphabet.iter().enumerate() {
        rev[ch as usize] = i as u8;
    }

    let mut out = Vec::with_capacity((input.len() * 5) / 8);
    let mut buffer: u32 = 0;
    let mut bits_left: u8 = 0;

    for ch in input.bytes() {
        if ch == b'=' {
            break;
        }
        let val = if (ch as usize) < rev.len() {
            rev[ch as usize]
        } else {
            255
        };
        if val == 255 {
            return Err(format!("karakter '{}'", ch as char));
        }
        buffer = (buffer << 5) | u32::from(val);
        bits_left += 5;
        if bits_left >= 8 {
            bits_left -= 8;
            out.push(((buffer >> bits_left) & 0xFF) as u8);
        }
    }
    Ok(out)
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn hex_decode(input: &str) -> AppResult<Vec<u8>> {
    if input.len() % 2 != 0 {
        return Err(AppError::BadRequest("Hex string tidak genap".into()));
    }
    let mut out = Vec::with_capacity(input.len() / 2);
    for pair in input.as_bytes().chunks_exact(2) {
        let s = std::str::from_utf8(pair)
            .map_err(|_| AppError::BadRequest("Karakter hex tidak valid".into()))?;
        let byte = u8::from_str_radix(s, 16)
            .map_err(|_| AppError::BadRequest("Karakter hex tidak valid".into()))?;
        out.push(byte);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_code_roundtrip_and_typo_detection() {
        let keys = VaultKeys::generate();
        let code = keys.to_recovery_code();
        assert!(code.starts_with("JRV1-"));

        let restored = VaultKeys::from_recovery_code(&code).expect("valid recovery code");
        assert_eq!(keys.master_key_bytes(), restored.master_key_bytes());
        assert_eq!(keys.fingerprint(), restored.fingerprint());

        // Case-insensitive & whitespace tolerant
        let messy = code.to_lowercase().replace('-', " ");
        let restored2 = VaultKeys::from_recovery_code(&messy).expect("normalized code");
        assert_eq!(keys.master_key_bytes(), restored2.master_key_bytes());

        // Flip 1 character -> checksum rejects
        let mut bad = code.clone().into_bytes();
        let last = bad.len() - 1;
        bad[last] = if bad[last] == b'A' { b'B' } else { b'A' };
        let bad_str = String::from_utf8(bad).unwrap();
        assert!(VaultKeys::from_recovery_code(&bad_str).is_err());
    }

    #[test]
    fn filename_encryption_is_deterministic_reversible_and_opaque() {
        let keys = VaultKeys::generate();
        let orig = "Agak Laen (2024) 1080p WEB-DL H265.mkv";
        let enc1 = keys.encrypt_name(orig).unwrap();
        let enc2 = keys.encrypt_name(orig).unwrap();
        assert_eq!(enc1, enc2);
        assert!(enc1.starts_with(JRV1_NAME_PREFIX));
        assert!(!enc1.contains("Agak"));
        assert!(!enc1.contains("mkv"));

        let dec = keys.try_decrypt_name(&enc1).expect("must decrypt");
        assert_eq!(dec, orig);

        // Wrong key must not decrypt
        let other = VaultKeys::generate();
        assert!(other.try_decrypt_name(&enc1).is_none());
        // Plaintext filename returns None
        assert!(keys.try_decrypt_name("normal_movie.mkv").is_none());
    }

    #[test]
    fn ctr_stream_supports_exact_random_access_range_seeking() {
        let keys = VaultKeys::generate();
        let plaintext: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        let encrypted = keys.encrypt_buffer(&plaintext);
        assert_eq!(encrypted.len(), plaintext.len() + JRV1_HEADER_LEN as usize);

        let header = Jrv1Header::from_bytes(&encrypted).expect("valid header");
        assert_eq!(header.plaintext_size, plaintext.len() as u64);

        // Simulate arbitrary HTTP 206 Range requests at non-block-aligned offsets
        for (start, end) in [(0usize, 15), (17, 4099), (65_537, 99_999), (12_345, 12_345)] {
            let mut slice = encrypted
                [JRV1_HEADER_LEN as usize + start..=JRV1_HEADER_LEN as usize + end]
                .to_vec();
            let mut cipher = keys.cipher_at(&header.iv, start as u64);
            cipher.apply_keystream(&mut slice);
            assert_eq!(slice, plaintext[start..=end]);
        }
    }
}
