use serde::{Deserialize, Serialize};
use zeroize::Zeroize;
devbox_protocol::domain_error! {pub enum SecretsError {
 Locked = "secrets_locked",
 KeyMismatch = "secrets.key_mismatch",
 InvalidInput = "secrets.invalid_input",
 Missing { names:Vec<String> } = "secrets.missing",
 Unavailable = "secrets.unavailable",
 // `config.toml` is linked, not a regular file, not UTF-8/TOML or has an invalid `[secrets]`.
 ConfigInvalid { file:String } = "secrets.config_invalid",
}}
#[derive(Serialize, Deserialize, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct Empty {}
#[derive(Serialize, Deserialize, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct Name {
    pub name: String,
}
#[derive(Serialize, Deserialize, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct SetSecret {
    pub name: String,
    pub value: String,
}
impl Drop for SetSecret {
    fn drop(&mut self) {
        self.value.zeroize();
    }
}
#[derive(Serialize, Deserialize, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct Recovery {
    pub recovery: String,
}
impl Drop for Recovery {
    fn drop(&mut self) {
        self.recovery.zeroize();
    }
}
/// The longest text that is masked at once, in bytes.
pub const MASK_BYTES: usize = 256 * 1024;
// Deliberately no Debug implementation on either: the text is the user's.
#[derive(Serialize, Deserialize, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct MaskText {
    pub text: String,
}
#[derive(Serialize, Deserialize, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct MaskedText {
    /// Without colour codes and other control characters. Tabs and line feeds stay.
    pub text: String,
    /// The places that were masked.
    pub count: u32,
}
#[derive(Debug, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct SecretInfo {
    pub name: String,
    pub has_value: bool,
}
pub fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 128
        && bytes
            .next()
            .is_some_and(|b| b == b'_' || b.is_ascii_alphabetic())
        && bytes.all(|b| b == b'_' || b.is_ascii_alphanumeric())
}

/// Renderer-safe key state. The native key identity/blob stay on channel zero.
#[derive(Debug, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PublicKeyStatus {
    pub locked: bool,
    pub key_mismatch: bool,
}
