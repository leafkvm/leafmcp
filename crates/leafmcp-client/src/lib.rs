//! Client side of the LeafKVM protocol: credentials, TLS policy, the HTTP
//! endpoints, the persistent RPC WebSocket with its property cache and
//! event stream, macro playback and the terminal channel.

mod address;
mod credentials;
mod http;
mod macros;
mod rpc;
mod terminal;
mod tls;
mod ws;

pub use address::DeviceAddress;
pub use credentials::{Access, CredentialStore};
pub use http::{DeviceHttp, DeviceStatus, TokenGrant};
pub use macros::{MacroOutcome, MacroRun, MacroRunner, MacroSource};
pub use rpc::RpcClient;
pub use terminal::{ShellOutcome, ShellRun, TerminalClient};
pub use tls::{CertCheck, TlsSetup};
pub use ws::WsConnector;

/// Re-exported so dependents use the same generated protocol types.
pub use leafkvm_common::proto;
