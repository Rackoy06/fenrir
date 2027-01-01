//! Password hashing, tokens and attempt limiting.

use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const SESSION_SECONDS: i64 = 30 * 24 * 3600;

pub fn random_hex<const N: usize>() -> String {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("operating system random source");
    hex::encode(bytes)
}

pub fn digest(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub fn hash_password(password: &str) -> Result<String, argon2::password_hash::Error> {
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).expect("operating system random source");
    let salt = SaltString::encode_b64(&salt)?;
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)?
        .to_string())
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| {
        Argon2::default()
            .verify_password(password.as_bytes(), &h)
            .is_ok()
    })
}

/// At most `LIMIT` attempts per key per window. Success clears the key.
#[derive(Default)]
pub struct Attempts(HashMap<String, (u32, Instant)>);

impl Attempts {
    const LIMIT: u32 = 5;
    const WINDOW: Duration = Duration::from_secs(300);

    pub fn allow(&mut self, key: &str) -> bool {
        let now = Instant::now();
        self.0
            .retain(|_, (_, start)| now.duration_since(*start) < Self::WINDOW);
        // Bounds memory when someone tries endless usernames.
        if self.0.len() >= 10_000 && !self.0.contains_key(key) {
            let oldest = self
                .0
                .iter()
                .min_by_key(|(_, (_, start))| *start)
                .map(|(k, _)| k.clone());
            if let Some(oldest) = oldest {
                self.0.remove(&oldest);
            }
        }
        let entry = self.0.entry(key.to_string()).or_insert((0, now));
        entry.0 += 1;
        entry.0 <= Self::LIMIT
    }

    pub fn clear(&mut self, key: &str) {
        self.0.remove(key);
    }
}
