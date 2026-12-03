//! Keyed hashes, encryption and random tokens.
//!
//! Sign-in emails are never stored: only an HMAC under `IDENTITY_KEY`, which is enough to
//! recognise the same person signing in again but can't be turned back into an address.
//! Stripe ids are encrypted with AES-256-GCM under `DATA_KEY`. In production both keys live
//! in the cloud provider's secret store, so the database alone reveals nothing.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

#[derive(Clone)]
pub struct Crypto {
    identity_key: [u8; 32],
    cipher: Aes256Gcm,
}

impl Crypto {
    pub fn new(identity_key: [u8; 32], data_key: [u8; 32]) -> Crypto {
        Crypto {
            identity_key,
            cipher: Aes256Gcm::new(&data_key.into()),
        }
    }

    /// Keyed hash with a purpose label, so the same input hashed for two uses differs.
    pub fn keyed_hash(&self, purpose: &str, value: &str) -> Vec<u8> {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&self.identity_key)
            .expect("HMAC takes any key length");
        mac.update(purpose.as_bytes());
        mac.update(&[0]);
        mac.update(value.as_bytes());
        mac.finalize().into_bytes().to_vec()
    }

    pub fn identity(&self, email: &str) -> Vec<u8> {
        self.keyed_hash("email", &normalize_email(email))
    }

    pub fn encrypt(&self, plain: &str) -> Vec<u8> {
        let mut nonce = [0u8; 12];
        fill_random(&mut nonce);
        let mut out = nonce.to_vec();
        out.extend(
            self.cipher
                .encrypt(Nonce::from_slice(&nonce), plain.as_bytes())
                .expect("AES-GCM encryption does not fail"),
        );
        out
    }

    pub fn decrypt(&self, data: &[u8]) -> Option<String> {
        if data.len() < 12 {
            return None;
        }
        let (nonce, body) = data.split_at(12);
        let plain = self.cipher.decrypt(Nonce::from_slice(nonce), body).ok()?;
        String::from_utf8(plain).ok()
    }
}

pub fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

pub fn valid_email(email: &str) -> bool {
    let e = email.trim();
    let Some((local, domain)) = e.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && e.len() <= 254
        && !e.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub fn fill_random(buf: &mut [u8]) {
    getrandom::fill(buf).expect("the OS random number generator works");
}

/// A bearer token for the app: 32 random bytes, URL-safe base64.
pub fn new_token() -> String {
    let mut b = [0u8; 32];
    fill_random(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

/// Six digits, uniformly random.
pub fn new_code() -> String {
    loop {
        let mut b = [0u8; 4];
        fill_random(&mut b);
        let n = u32::from_le_bytes(b);
        // Reject the top sliver so every code is equally likely.
        if n < u32::MAX - (u32::MAX % 1_000_000) {
            return format!("{:06}", n % 1_000_000);
        }
    }
}

pub fn sha256(data: &[u8]) -> Vec<u8> {
    Sha256::digest(data).to_vec()
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Check a `Stripe-Signature` header: `t=<unix>,v1=<hex hmac>[,v1=...]`, signed over
/// `"{t}.{body}"` with the endpoint secret. Rejects anything older than `tolerance` seconds.
pub fn verify_stripe_signature(
    secret: &str,
    header: &str,
    body: &[u8],
    now: i64,
    tolerance: i64,
) -> bool {
    let mut t = None;
    let mut sigs = Vec::new();
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", v)) => t = v.parse::<i64>().ok(),
            Some(("v1", v)) => {
                if let Ok(s) = hex::decode(v) {
                    sigs.push(s)
                }
            }
            _ => {}
        }
    }
    let Some(t) = t else { return false };
    if (now - t).abs() > tolerance {
        return false;
    }
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(secret.as_bytes())
        .expect("HMAC takes any key length");
    mac.update(t.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    let expected = mac.finalize().into_bytes();
    sigs.iter().any(|s| constant_time_eq(s, &expected))
}

/// Sign a body the way Stripe does (for tests and local webhook replays).
pub fn stripe_signature(secret: &str, body: &[u8], t: i64) -> String {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(secret.as_bytes())
        .expect("HMAC takes any key length");
    mac.update(t.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    format!("t={t},v1={}", hex::encode(mac.finalize().into_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c() -> Crypto {
        Crypto::new([7; 32], [9; 32])
    }

    #[test]
    fn identity_ignores_case_and_spaces() {
        assert_eq!(
            c().identity(" Ari@Example.com "),
            c().identity("ari@example.com")
        );
        assert_ne!(c().identity("a@example.com"), c().identity("b@example.com"));
        assert_ne!(
            c().keyed_hash("email", "x"),
            c().keyed_hash("stripe_customer", "x")
        );
    }

    #[test]
    fn encryption_round_trips_and_detects_tampering() {
        let enc = c().encrypt("cus_123");
        assert_eq!(c().decrypt(&enc).as_deref(), Some("cus_123"));
        assert_ne!(c().encrypt("cus_123"), enc, "fresh nonce each time");
        let mut bad = enc.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(c().decrypt(&bad), None);
        assert_eq!(Crypto::new([7; 32], [1; 32]).decrypt(&enc), None);
    }

    #[test]
    fn codes_and_tokens() {
        let code = new_code();
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|c| c.is_ascii_digit()));
        assert_ne!(new_token(), new_token());
    }

    #[test]
    fn emails() {
        assert!(valid_email("a@b.co"));
        assert!(!valid_email("a@b"));
        assert!(!valid_email("ab.co"));
        assert!(!valid_email("a b@c.co"));
    }

    #[test]
    fn stripe_signatures() {
        let body = br#"{"id":"evt_1"}"#;
        let h = stripe_signature("whsec_x", body, 1000);
        assert!(verify_stripe_signature("whsec_x", &h, body, 1100, 300));
        assert!(
            !verify_stripe_signature("whsec_x", &h, body, 2000, 300),
            "too old"
        );
        assert!(!verify_stripe_signature("whsec_y", &h, body, 1100, 300));
        assert!(!verify_stripe_signature("whsec_x", &h, b"{}", 1100, 300));
        assert!(!verify_stripe_signature(
            "whsec_x", "garbage", body, 1100, 300
        ));
    }
}
