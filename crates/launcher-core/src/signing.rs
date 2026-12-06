//! Ed25519 signatures over the exact bytes of `latest.json`.
//!
//! Keys are plain base64: the private key is the 32-byte seed, the public key its 32-byte point.
//! The private key lives only in your CI secrets (`UPDATE_SIGNING_KEY`); the public key is built
//! into the launcher and your apps.

use anyhow::{Context, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, Signer};

use crate::Result;

pub use ed25519_dalek::{SigningKey, VerifyingKey};

/// A new key pair as `(private, public)`, both base64.
pub fn generate() -> Result<(String, String)> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| anyhow!("the system's random source failed: {e}"))?;
    let key = SigningKey::from_bytes(&seed);
    Ok((
        STANDARD.encode(key.to_bytes()),
        STANDARD.encode(key.verifying_key().to_bytes()),
    ))
}

pub fn parse_signing_key(text: &str) -> Result<SigningKey> {
    let bytes = decode_32(text).context("the signing key isn't a base64 Ed25519 private key")?;
    Ok(SigningKey::from_bytes(&bytes))
}

pub fn parse_public_key(text: &str) -> Result<VerifyingKey> {
    let bytes = decode_32(text).context("the public key isn't a base64 Ed25519 public key")?;
    VerifyingKey::from_bytes(&bytes)
        .map_err(|_| anyhow!("the public key isn't a valid Ed25519 key"))
}

/// The base64 signature of `data`, as written to `latest.json.sig`.
pub fn sign(key: &SigningKey, data: &[u8]) -> String {
    STANDARD.encode(key.sign(data).to_bytes())
}

/// Checks `signature` (base64, surrounding whitespace allowed) over `data`.
pub fn verify(key: &VerifyingKey, data: &[u8], signature: &str) -> Result<()> {
    let raw = STANDARD
        .decode(signature.trim())
        .map_err(|_| anyhow!("the signature file isn't base64"))?;
    let raw: [u8; 64] = raw
        .try_into()
        .map_err(|_| anyhow!("the signature has the wrong length"))?;
    key.verify_strict(data, &Signature::from_bytes(&raw))
        .map_err(|_| anyhow!("the update's signature doesn't match: it wasn't signed with your key, or it was changed after signing"))
}

fn decode_32(text: &str) -> Result<[u8; 32]> {
    let raw = STANDARD.decode(text.trim())?;
    match <[u8; 32]>::try_from(raw) {
        Ok(bytes) => Ok(bytes),
        Err(raw) => bail!("expected 32 bytes, found {}", raw.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signature_verifies_only_for_the_same_bytes_and_key() {
        let (private, public) = generate().unwrap();
        let signing = parse_signing_key(&private).unwrap();
        let public = parse_public_key(&public).unwrap();
        let sig = sign(&signing, b"{\"version\":\"1.0.0\"}");
        assert!(verify(&public, b"{\"version\":\"1.0.0\"}", &format!("{sig}\n")).is_ok());
        assert!(verify(&public, b"{\"version\":\"9.0.0\"}", &sig).is_err());
        let (_, other) = generate().unwrap();
        assert!(
            verify(
                &parse_public_key(&other).unwrap(),
                b"{\"version\":\"1.0.0\"}",
                &sig
            )
            .is_err()
        );
    }
}
