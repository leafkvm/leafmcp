use serde::{Deserialize, Serialize};

/// One device's entry in the credential cache, keyed by the device origin
/// (e.g. `https://192.168.1.50`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Credential {
    /// Access token; the device stores only its hash.
    pub token: String,
    /// Privilege tier the device granted: read_only, control or full.
    pub tier: String,
    /// Label stored with the token on the device.
    pub name: String,
    /// Lowercase hex SHA-256 of the device's TLS leaf certificate seen at
    /// login (trust on first use); unset for plain-HTTP devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert_sha256: Option<String>,
}
