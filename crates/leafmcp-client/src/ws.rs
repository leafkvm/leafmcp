use std::sync::Arc;
use std::time::Duration;

use leafmcp_types::{Error, Result};
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::address::DeviceAddress;

/// TCP or TLS, decided by the device URL at run time.
pub trait ByteStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> ByteStream for T {}

pub type DeviceSocket = WebSocketStream<Box<dyn ByteStream>>;

/// Opens authenticated WebSockets to the device: the RPC channel and the
/// terminal channel share everything but the query string.
#[derive(Debug, Clone)]
pub struct WsConnector {
    pub address: DeviceAddress,
    pub token: String,
    pub tls: Arc<rustls::ClientConfig>,
    pub connect_timeout: Duration,
    /// Largest message accepted from the device (screenshots are one message).
    pub max_message_bytes: usize,
}

impl WsConnector {
    /// `path_and_query` such as `/api/ws` or `/api/ws?channel=terminal`.
    pub async fn open(&self, path_and_query: &str) -> Result<DeviceSocket> {
        let origin = &self.address.origin;
        tokio::time::timeout(self.connect_timeout, self.handshake(path_and_query))
            .await
            .map_err(|_| Error::Timeout(format!("connecting to {origin}")))?
    }

    async fn handshake(&self, path_and_query: &str) -> Result<DeviceSocket> {
        let origin = &self.address.origin;
        let unavailable = |what: &str, e: &dyn std::fmt::Display| {
            Error::Unavailable(format!("{origin}: {what}: {e}"))
        };
        let tcp = TcpStream::connect((self.address.host.as_str(), self.address.port))
            .await
            .map_err(|e| unavailable("connect", &e))?;
        let _ = tcp.set_nodelay(true);
        let stream: Box<dyn ByteStream> = if self.address.tls {
            let name = ServerName::try_from(self.address.host.clone())
                .map_err(|e| Error::InvalidArgument(format!("{origin}: {e}")))?;
            let tls = tokio_rustls::TlsConnector::from(self.tls.clone())
                .connect(name, tcp)
                .await
                .map_err(|e| unavailable("TLS", &e))?;
            Box::new(tls)
        } else {
            Box::new(tcp)
        };

        let scheme = if self.address.tls { "wss" } else { "ws" };
        let host = if self.address.host.contains(':') {
            format!("[{}]", self.address.host)
        } else {
            self.address.host.clone()
        };
        let url = format!("{scheme}://{host}:{}{path_and_query}", self.address.port);
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|e| Error::InvalidArgument(format!("{url}: {e}")))?;
        // Browsers cannot set Authorization on a WebSocket, so the device
        // takes the token as a second offered subprotocol and only ever
        // selects plain "leafkvm".
        let protocols = HeaderValue::from_str(&format!("leafkvm, leafkvm.token.{}", self.token))
            .map_err(|_| {
                Error::Access("the access token contains invalid characters".to_owned())
            })?;
        request
            .headers_mut()
            .insert(tungstenite::http::header::SEC_WEBSOCKET_PROTOCOL, protocols);

        let config = WebSocketConfig::default()
            .max_message_size(Some(self.max_message_bytes))
            .max_frame_size(Some(self.max_message_bytes));
        let (socket, _) =
            tokio_tungstenite::client_async_with_config(request, stream, Some(config))
                .await
                .map_err(|e| match e {
                    tungstenite::Error::Http(response) if response.status().as_u16() == 401 => {
                        Error::Access(format!(
                            "{origin} rejected the access token; run `leafmcp login --url {origin}`"
                        ))
                    }
                    tungstenite::Error::Http(response) => {
                        unavailable("WebSocket upgrade", &response.status())
                    }
                    other => unavailable("WebSocket", &other),
                })?;
        Ok(socket)
    }
}
