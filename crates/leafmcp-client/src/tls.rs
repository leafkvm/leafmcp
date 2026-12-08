use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use leafmcp_types::{Error, Result};
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, RootCertStore, SignatureScheme};
use sha2::{Digest as _, Sha256};

/// How to decide whether the device's TLS certificate is acceptable.
/// LeafKVM devices normally present a self-signed certificate, so the
/// usual policy is to pin the one seen at login.
#[derive(Debug, Clone)]
pub enum CertCheck {
    /// Only the certificate with this SHA-256 (of the DER leaf).
    Pinned([u8; 32]),
    /// Chain to a CA from this PEM bundle, with host name checks.
    CaBundle(PathBuf),
    /// Chain to a publicly trusted CA (Mozilla roots).
    PublicCa,
    /// Anything; the fingerprint is still recorded in [`TlsSetup::seen`].
    AcceptAny,
}

/// A rustls client configuration enforcing a [`CertCheck`], shared by the
/// HTTP client and the WebSocket connections.
#[derive(Debug, Clone)]
pub struct TlsSetup {
    pub config: Arc<rustls::ClientConfig>,
    /// SHA-256 of the last leaf certificate presented by the device.
    pub seen: Arc<Mutex<Option<[u8; 32]>>>,
}

impl TlsSetup {
    pub fn new(check: CertCheck) -> Result<Self> {
        let tls_error = |e: rustls::Error| Error::Other(format!("TLS setup: {e}"));
        // ring rather than aws-lc: it cross-builds with plain cc for every
        // release target (musl, macOS, Windows arm64). Its lack of
        // post-quantum key exchange is why rustls flags it deprecated.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mode = match check {
            CertCheck::Pinned(pin) => VerifierMode::Pinned(pin),
            CertCheck::AcceptAny => VerifierMode::AcceptAny,
            CertCheck::PublicCa => {
                let roots = RootCertStore {
                    roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
                };
                VerifierMode::Chain(
                    WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                        .build()
                        .map_err(|e| Error::Other(format!("TLS setup: {e}")))?,
                )
            }
            CertCheck::CaBundle(path) => {
                let mut roots = RootCertStore::empty();
                let certs = CertificateDer::pem_file_iter(&path)
                    .map_err(|e| Error::Other(format!("reading {}: {e}", path.display())))?;
                for cert in certs {
                    let cert =
                        cert.map_err(|e| Error::Other(format!("reading {}: {e}", path.display())))?;
                    roots.add(cert).map_err(tls_error)?;
                }
                VerifierMode::Chain(
                    WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                        .build()
                        .map_err(|e| Error::Other(format!("TLS setup: {e}")))?,
                )
            }
        };
        let seen = Arc::new(Mutex::new(None));
        let verifier = DeviceVerifier {
            mode,
            seen: seen.clone(),
            provider: provider.clone(),
        };
        let mut config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(tls_error)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Self {
            config: Arc::new(config),
            seen,
        })
    }
}

#[derive(Debug)]
enum VerifierMode {
    Pinned([u8; 32]),
    Chain(Arc<WebPkiServerVerifier>),
    AcceptAny,
}

/// rustls takes the verifier as a trait object; the policy itself is the
/// [`VerifierMode`] enum. Handshake signatures are always verified, only
/// the trust decision for the certificate differs.
#[derive(Debug)]
struct DeviceVerifier {
    mode: VerifierMode,
    seen: Arc<Mutex<Option<[u8; 32]>>>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for DeviceVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let digest: [u8; 32] = Sha256::digest(end_entity.as_ref()).into();
        if let Ok(mut seen) = self.seen.lock() {
            *seen = Some(digest);
        }
        match &self.mode {
            VerifierMode::Pinned(pin) if *pin == digest => Ok(ServerCertVerified::assertion()),
            VerifierMode::Pinned(_) => Err(rustls::Error::General(format!(
                "device certificate {} does not match the fingerprint pinned at login; \
                 if the device's certificate changed on purpose, run `leafmcp login` again",
                digest
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            ))),
            VerifierMode::Chain(verifier) => verifier.verify_server_cert(
                end_entity,
                intermediates,
                server_name,
                ocsp_response,
                now,
            ),
            VerifierMode::AcceptAny => Ok(ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}
