use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::PathBuf;

use leafmcp_types::{AccessArgs, Credential, Error, Result};

use crate::address::DeviceAddress;
use crate::tls::{CertCheck, TlsSetup};

/// The credential cache: one token per device origin, in a JSON file only
/// the user can read.
#[derive(Debug, Clone)]
pub struct CredentialStore {
    pub path: PathBuf,
    pub entries: BTreeMap<String, Credential>,
}

/// Everything needed to talk to one device with a token.
#[derive(Debug, Clone)]
pub struct Access {
    pub address: DeviceAddress,
    pub token: String,
    /// Tier recorded at login; unknown for a token given on the command line.
    pub tier: Option<String>,
    pub tls: TlsSetup,
}

impl CredentialStore {
    /// Resolves the token (command line first, then the cache) and the TLS
    /// policy: an explicit CA or `--insecure` win, then the fingerprint
    /// pinned at login, then publicly trusted CAs.
    pub fn access(&self, args: &AccessArgs) -> Result<Access> {
        let address = DeviceAddress::parse(&args.device.url)?;
        let cached = self.entries.get(&address.origin);
        let (token, tier) = match (&args.token, cached) {
            (Some(token), _) => (token.clone(), None),
            (None, Some(credential)) => (credential.token.clone(), Some(credential.tier.clone())),
            (None, None) => {
                return Err(Error::Access(format!(
                    "no token for {origin} in {path}; run `leafmcp login --url {origin}` or pass --token",
                    origin = address.origin,
                    path = self.path.display()
                )));
            }
        };
        let pin = cached
            .and_then(|credential| credential.cert_sha256.as_deref())
            .map(|hex| {
                let bytes: Option<Vec<u8>> = (0..hex.len())
                    .step_by(2)
                    .map(|i| {
                        hex.get(i..i + 2)
                            .and_then(|b| u8::from_str_radix(b, 16).ok())
                    })
                    .collect();
                bytes
                    .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
                    .ok_or_else(|| Error::Other(format!("bad cert_sha256 for {}", address.origin)))
            })
            .transpose()?;
        let check = match (&args.device.ca_cert, args.device.insecure, pin) {
            (_, true, _) => CertCheck::AcceptAny,
            (Some(ca), false, _) => CertCheck::CaBundle(ca.clone()),
            (None, false, Some(pin)) => CertCheck::Pinned(pin),
            (None, false, None) => CertCheck::PublicCa,
        };
        Ok(Access {
            address,
            token,
            tier,
            tls: TlsSetup::new(check)?,
        })
    }

    /// Loads `path`, or `<config dir>/leafmcp/credentials.json` when unset.
    /// A missing file is an empty store.
    pub fn open(path: Option<PathBuf>) -> Result<Self> {
        let path = match path {
            Some(path) => path,
            None => dirs::config_dir()
                .ok_or_else(|| {
                    Error::Other("no user config directory; pass --credentials-file".to_owned())
                })?
                .join("leafmcp")
                .join("credentials.json"),
        };
        let entries = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
                Error::Other(format!(
                    "credential cache {} is corrupt: {e}",
                    path.display()
                ))
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(source) => {
                return Err(Error::Io {
                    context: format!("reading {}", path.display()),
                    source,
                });
            }
        };
        Ok(Self { path, entries })
    }

    /// Writes the store atomically (temp file + rename), readable only by
    /// the owner, so an interrupted write never leaves a truncated cache.
    pub fn save(&self) -> Result<()> {
        let io = |context: &str, source| Error::Io {
            context: format!("{context} {}", self.path.display()),
            source,
        };
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| io("creating the directory of", e))?;
        }
        let json = serde_json::to_vec_pretty(&self.entries)
            .map_err(|e| Error::Other(format!("encoding credentials: {e}")))?;
        let tmp = self.path.with_extension("json.tmp");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&tmp).map_err(|e| io("creating", e))?;
        file.write_all(&json)
            .and_then(|()| file.write_all(b"\n"))
            .and_then(|()| file.sync_all())
            .map_err(|e| io("writing", e))?;
        drop(file);
        std::fs::rename(&tmp, &self.path).map_err(|e| io("replacing", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_tolerates_a_missing_file() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("leafmcp-cred-test-{}", std::process::id()));
        let path = dir.join("nested").join("credentials.json");
        let mut store = CredentialStore::open(Some(path.clone()))?;
        assert!(store.entries.is_empty());
        store.entries.insert(
            "https://kvm.local".to_owned(),
            Credential {
                token: "lk1_x".to_owned(),
                tier: "full".to_owned(),
                name: "test".to_owned(),
                cert_sha256: Some("ab".repeat(32)),
            },
        );
        store.save()?;
        let again = CredentialStore::open(Some(path.clone()))?;
        assert_eq!(again.entries, store.entries);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path)
                .map_err(|source| Error::Io {
                    context: "stat".to_owned(),
                    source,
                })?
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }
}
