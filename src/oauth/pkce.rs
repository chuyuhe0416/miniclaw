//! PKCE (Proof Key for Code Exchange) utilities

use rand::{Rng, RngExt};
use sha2::{Digest, Sha256};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

/// PKCE verifier and challenge pair
pub struct PKCE {
    pub verifier: String,
    pub challenge: String,
}

/// Generate a PKCE verifier and challenge
pub fn generate_pkce() -> PKCE {
    // Generate 32 random bytes for verifier
    let mut rng = rand::rng();
    let random_bytes: [u8; 32] = rng.random();
    let verifier = hex::encode(random_bytes);
    
    // SHA256 hash and base64url encode for challenge
    let mut hasher = Sha256::new();
    hasher.update(verifier.as_bytes());
    let hash = hasher.finalize();
    let challenge = URL_SAFE_NO_PAD.encode(hash);
    
    PKCE { verifier, challenge }
}

/// Generate a random state string
pub fn generate_state() -> String {
    let mut rng = rand::rng();
    let random_bytes: [u8; 16] = rng.random();
    hex::encode(random_bytes)
}
