//! The MCP side of leafmcp: tool catalog, tool implementations on top of
//! leafmcp-client, and the rmcp server handler (stdio or streamable HTTP).

mod actions;
mod catalog;
mod handler;
mod prompts;
mod screen;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use leafmcp_client::{
    Access, CredentialStore, DeviceHttp, MacroRunner, RpcClient, TerminalClient, WsConnector,
};
use leafmcp_input::ScreenGeometry;
use leafmcp_types::{Result, ServeArgs};
use rmcp::RoleServer;
use rmcp::model::{ContentBlock, ProgressNotificationParam, ProgressToken};
use rmcp::service::Peer;

pub use catalog::{ToolCall, ToolSpec};
pub use handler::LeafMcpServer;

/// The device connection and everything the tools share. One per process;
/// MCP sessions (stdio or HTTP) are thin handles onto it.
pub struct LeafMcp {
    pub args: ServeArgs,
    pub access: Access,
    pub http: DeviceHttp,
    pub rpc: Arc<RpcClient>,
    pub macros: MacroRunner,
    pub terminal: TerminalClient,
    /// Geometry of the last screenshot handed out, for mouse coordinates.
    pub screen: Mutex<Option<ScreenGeometry>>,
}

/// What a tool hands back: content blocks, flagged as a tool error when
/// the call failed (so the model reads why instead of the client
/// reporting a protocol error).
#[derive(Debug, Clone, Default)]
pub struct ToolOutput {
    pub content: Vec<ContentBlock>,
    pub is_error: bool,
}

/// Where progress of long tools goes.
#[derive(Clone)]
pub enum ProgressSink {
    Silent,
    /// Logged to stderr, for the command line.
    Log,
    Mcp {
        peer: Peer<RoleServer>,
        token: ProgressToken,
    },
}

impl ProgressSink {
    pub fn report(&self, current: u64, total: u64, message: &str) {
        match self {
            Self::Silent => {}
            Self::Log => tracing::info!("{message}: {current}/{total}"),
            Self::Mcp { peer, token } => {
                let peer = peer.clone();
                let param = ProgressNotificationParam::new(token.clone(), current as f64)
                    .with_total(total as f64)
                    .with_message(message);
                tokio::spawn(async move {
                    if let Err(e) = peer.notify_progress(param).await {
                        tracing::debug!("progress notification failed: {e}");
                    }
                });
            }
        }
    }
}

impl LeafMcp {
    /// Resolves credentials and builds the clients. Does not connect yet:
    /// the RPC socket opens on first use and reopens after failures.
    pub fn new(args: ServeArgs) -> Result<Self> {
        let store = CredentialStore::open(args.access.device.credentials_file.clone())?;
        let access = store.access(&args.access)?;
        let connect_timeout = Duration::from_secs(args.access.device.connect_timeout_secs);
        let request_timeout = Duration::from_secs(args.access.device.request_timeout_secs);
        let http = DeviceHttp::new(access.address.clone(), &access.tls, connect_timeout)?;
        let connector = WsConnector {
            address: access.address.clone(),
            token: access.token.clone(),
            tls: access.tls.config.clone(),
            connect_timeout,
            max_message_bytes: 64 << 20,
        };
        let rpc = Arc::new(RpcClient::new(connector.clone(), request_timeout));
        Ok(Self {
            macros: MacroRunner::new(rpc.clone()),
            terminal: TerminalClient { connector },
            screen: Mutex::new(None),
            args,
            access,
            http,
            rpc,
        })
    }
}
