use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use leafkvm_common::proto::{self, terminal_client_message, terminal_server_message};
use leafmcp_types::{Error, Result};
use prost::Message as _;
use serde::Serialize;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

use crate::ws::WsConnector;

#[derive(Debug, Clone)]
pub struct ShellRun {
    pub command: String,
    pub args: Vec<String>,
    pub timeout: Duration,
    /// Output kept, in bytes; the rest is dropped.
    pub output_limit: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ShellOutcome {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub output: String,
    pub truncated: bool,
    pub timed_out: bool,
}

/// Runs one command in a PTY on the KVM device through the terminal
/// channel (full tier). Closing the channel kills the command.
pub struct TerminalClient {
    pub connector: WsConnector,
}

impl TerminalClient {
    pub async fn run(&self, run: ShellRun) -> Result<ShellOutcome> {
        let socket = self.connector.open("/api/ws?channel=terminal").await?;
        let (mut sink, mut stream) = socket.split();
        let open = proto::TerminalClientMessage {
            msg: Some(terminal_client_message::Msg::Open(proto::TerminalOpen {
                rows: 50,
                cols: 200,
                executable: Some(run.command),
                args: run.args,
            })),
        };
        sink.send(Message::Binary(open.encode_to_vec().into()))
            .await
            .map_err(|e| Error::Unavailable(format!("terminal: {e}")))?;

        let mut outcome = ShellOutcome {
            exit_code: None,
            error: None,
            output: String::new(),
            truncated: false,
            timed_out: false,
        };
        let mut output = Vec::new();
        let deadline = tokio::time::sleep(run.timeout);
        tokio::pin!(deadline);
        loop {
            let frame = tokio::select! {
                frame = stream.next() => frame,
                _ = &mut deadline => {
                    outcome.timed_out = true;
                    break;
                }
            };
            match frame {
                Some(Ok(Message::Binary(bytes))) => {
                    let message = proto::TerminalServerMessage::decode(bytes.as_ref())
                        .map_err(|e| Error::Other(format!("terminal: bad message: {e}")))?;
                    match message.msg {
                        Some(terminal_server_message::Msg::Output(data)) => {
                            let room = run.output_limit.saturating_sub(output.len());
                            outcome.truncated |= data.len() > room;
                            output.extend_from_slice(&data[..data.len().min(room)]);
                        }
                        Some(terminal_server_message::Msg::Exit(exit)) => {
                            outcome.exit_code = exit.exit_code;
                            outcome.error = exit.error;
                            break;
                        }
                        _ => {}
                    }
                }
                Some(Ok(Message::Close(Some(frame))))
                    if matches!(frame.code, CloseCode::Library(4403)) =>
                {
                    return Err(Error::Device {
                        code: "ERROR_CODE_PERMISSION_DENIED".to_owned(),
                        message: "the terminal needs a full-tier token".to_owned(),
                        detail: frame.reason.to_string(),
                    });
                }
                Some(Ok(Message::Close(_))) | None => break,
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(Error::Unavailable(format!("terminal: {e}"))),
            }
        }
        let _ = sink.close().await;
        // A PTY turns "\n" into "\r\n".
        outcome.output = String::from_utf8_lossy(&output).replace("\r\n", "\n");
        Ok(outcome)
    }
}
