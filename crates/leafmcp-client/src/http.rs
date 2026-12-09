use std::time::Duration;

use leafkvm_common::proto;
use leafmcp_types::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::address::DeviceAddress;
use crate::tls::TlsSetup;

/// The device's plain HTTP endpoints: the pre-login probe, token grants
/// and the file upload and download data planes. Everything else goes
/// over the RPC socket.
#[derive(Debug, Clone)]
pub struct DeviceHttp {
    pub address: DeviceAddress,
    pub client: reqwest::Client,
}

/// `GET /api/status`, readable without a token.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceStatus {
    pub ok: bool,
    /// Some privilege tier has a password.
    pub password_auth: bool,
    /// The on-device screen can approve token requests.
    pub manual_auth: bool,
    pub https_enabled: bool,
}

/// A freshly minted token. The device keeps only its hash.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenGrant {
    pub token: String,
    pub tier: String,
}

#[derive(Serialize)]
struct PasswordLogin<'a> {
    password: &'a str,
    name: &'a str,
}

#[derive(Serialize)]
struct ManualLogin<'a> {
    name: &'a str,
}

const UPLOAD_OFFSET: &str = "Upload-Offset";

impl DeviceHttp {
    pub fn new(address: DeviceAddress, tls: &TlsSetup, connect_timeout: Duration) -> Result<Self> {
        let client = reqwest::Client::builder()
            .tls_backend_preconfigured((*tls.config).clone())
            .connect_timeout(connect_timeout)
            .user_agent(concat!("leafmcp/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| Error::Other(format!("HTTP client: {e}")))?;
        Ok(Self { address, client })
    }

    pub async fn status(&self) -> Result<DeviceStatus> {
        let response = self
            .client
            .get(format!("{}/api/status", self.address.origin))
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| self.unreachable(e))?;
        self.json(response).await
    }

    pub async fn login_password(&self, password: &str, name: &str) -> Result<TokenGrant> {
        let response = self
            .client
            .post(format!("{}/api/auth/password", self.address.origin))
            .json(&PasswordLogin { password, name })
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| self.unreachable(e))?;
        self.json(response).await
    }

    /// Parks until someone approves (or rejects) the request on the
    /// device's screen.
    pub async fn login_manual(&self, name: &str, timeout: Duration) -> Result<TokenGrant> {
        let response = self
            .client
            .post(format!("{}/api/auth/manual", self.address.origin))
            .json(&ManualLogin { name })
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| self.unreachable(e))?;
        self.json(response).await
    }

    /// Committed bytes of an upload session (`HEAD /api/file/upload/{id}`).
    pub async fn upload_offset(&self, token: &str, upload_id: &str) -> Result<u64> {
        let response = self
            .client
            .head(format!(
                "{}/api/file/upload/{upload_id}",
                self.address.origin
            ))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| self.unreachable(e))?;
        if !response.status().is_success() {
            return Err(Error::Other(format!(
                "upload session {upload_id}: HTTP {}",
                response.status()
            )));
        }
        Self::offset_header(&response)
    }

    /// Appends `data` at `offset`; returns the new committed offset.
    /// Reaching the declared size finalizes the file on the device.
    pub async fn upload_chunk(
        &self,
        token: &str,
        upload_id: &str,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<u64> {
        let response = self
            .client
            .patch(format!(
                "{}/api/file/upload/{upload_id}",
                self.address.origin
            ))
            .bearer_auth(token)
            .header(UPLOAD_OFFSET, offset.to_string())
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/offset+octet-stream",
            )
            .body(data)
            .send()
            .await
            .map_err(|e| self.unreachable(e))?;
        if response.status().is_success() {
            return Self::offset_header(&response);
        }
        Err(self.error(response).await)
    }

    /// `GET /api/file/download` of a file-store path, from byte `offset`
    /// on. Resuming needs the ETag of the earlier response as `if_range`:
    /// the device then answers 206 with the rest, or 200 with the whole
    /// file when it changed since.
    pub async fn download(
        &self,
        token: &str,
        path: &str,
        offset: u64,
        if_range: Option<&str>,
    ) -> Result<reqwest::Response> {
        let mut url = reqwest::Url::parse(&format!("{}/api/file/download", self.address.origin))
            .map_err(|e| Error::Other(format!("download URL: {e}")))?;
        url.query_pairs_mut().append_pair("path", path);
        let mut request = self.client.get(url).bearer_auth(token);
        if let (true, Some(tag)) = (offset > 0, if_range) {
            request = request
                .header(reqwest::header::RANGE, format!("bytes={offset}-"))
                .header(reqwest::header::IF_RANGE, tag);
        }
        let response = request.send().await.map_err(|e| self.unreachable(e))?;
        if response.status().is_success() {
            Ok(response)
        } else {
            Err(self.error(response).await)
        }
    }

    fn offset_header(response: &reqwest::Response) -> Result<u64> {
        response
            .headers()
            .get(UPLOAD_OFFSET)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| Error::Other("device sent no valid Upload-Offset".to_owned()))
    }

    fn unreachable(&self, e: reqwest::Error) -> Error {
        // The TLS verifier's own message (e.g. a pin mismatch) sits in the
        // source chain; surface all of it.
        let mut message = e.to_string();
        let mut source = std::error::Error::source(&e);
        while let Some(cause) = source {
            message.push_str(": ");
            message.push_str(&cause.to_string());
            source = cause.source();
        }
        if e.is_timeout() {
            Error::Timeout(format!("{}: {message}", self.address.origin))
        } else {
            Error::Unavailable(format!("{}: {message}", self.address.origin))
        }
    }

    async fn json<T: for<'de> Deserialize<'de>>(&self, response: reqwest::Response) -> Result<T> {
        if !response.status().is_success() {
            return Err(self.error(response).await);
        }
        response
            .json()
            .await
            .map_err(|e| Error::Other(format!("{}: unexpected reply: {e}", self.address.origin)))
    }

    /// Failed calls carry the protocol's `Error` message as their JSON body.
    async fn error(&self, response: reqwest::Response) -> Error {
        let status = response.status();
        let body = response.bytes().await.unwrap_or_default();
        match serde_json::from_slice::<proto::Error>(&body) {
            Ok(error) => Error::Device {
                code: proto::ErrorCode::try_from(error.code)
                    .map(|c| c.as_str_name().to_owned())
                    .unwrap_or_default(),
                message: format!("{} (HTTP {})", error.message, status.as_u16()),
                detail: error.detail,
            },
            Err(_) => Error::Other(format!(
                "{}: HTTP {status}: {}",
                self.address.origin,
                String::from_utf8_lossy(&body)
            )),
        }
    }
}
