//! The public key that signs the releases.

use super::UpdateError;

/// The Ed25519 public key of the releases, in hex (32 bytes). The private key is the GitHub
/// secret `BEAVER_UPDATE_SIGNING_KEY`. To rotate the key, ship a release that the old key
/// signs and that holds the new key.
pub const UPDATE_PUBLIC_KEY_HEX: &str =
    "3024b85621bceb90610495390f2a71271d1763c31ada5f456b859ac9229cfb92";
/// Debug builds only: replaces the key, and only together with a local `TVX_DL_BASE`.
#[cfg(debug_assertions)]
pub const KEY_OVERRIDE_VAR: &str = "TVX_UPDATE_PUBKEY_HEX";

/// Decodes lower or upper case hex. `None` if the text has an odd length or a bad digit.
pub(super) fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    text.as_bytes()
        .chunks(2)
        .map(|pair| {
            let digit = |byte: u8| char::from(byte).to_digit(16);
            u8::try_from(digit(pair[0])? * 16 + digit(pair[1])?).ok()
        })
        .collect()
}

/// The key that checks the manifest. `base` is the value of `TVX_DL_BASE`: the program already
/// checked it as a local address. `key_override` is the value of `TVX_UPDATE_PUBKEY_HEX`. A
/// release build ignores it.
pub fn trusted_key(base: Option<&str>, key_override: Option<&str>) -> Result<Vec<u8>, UpdateError> {
    let has_local_base = base.is_some_and(|text| !text.is_empty());
    match key_override.filter(|_| cfg!(debug_assertions) && has_local_base) {
        Some(hex) => decode_hex(hex).ok_or(UpdateError::BadKey),
        None => decode_hex(UPDATE_PUBLIC_KEY_HEX).ok_or(UpdateError::BadKey),
    }
}

/// The key for this run: [`trusted_key`] with the variables of the environment.
pub(super) fn key_from_env(base: Option<&str>) -> Result<Vec<u8>, UpdateError> {
    #[cfg(debug_assertions)]
    let key_override = std::env::var(KEY_OVERRIDE_VAR).ok();
    #[cfg(not(debug_assertions))]
    let key_override: Option<String> = None;
    trusted_key(base, key_override.as_deref())
}
