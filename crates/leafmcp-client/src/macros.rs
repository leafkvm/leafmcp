use std::sync::Arc;
use std::time::Duration;

use leafkvm_common::proto::{self, event, request, response, run_macro_request};
use leafmcp_types::{Error, Result};
use serde::Serialize;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::rpc::RpcClient;

#[derive(Debug, Clone)]
pub enum MacroSource {
    /// Rhai source sent with the request.
    Script(String),
    /// A stored macro, `macros/<name>.rhai` in the file store.
    Path(String),
}

#[derive(Debug, Clone)]
pub struct MacroRun {
    pub source: MacroSource,
    /// Marks the run as a text paste (the web UI shows paste progress).
    pub paste: bool,
    /// Compile and validate only.
    pub dry_run: bool,
    pub timeout: Duration,
}

/// How a macro run ended.
#[derive(Debug, Clone, Serialize)]
pub struct MacroOutcome {
    /// finished, failed, cancelled, compile_error or valid (dry run).
    pub phase: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub execution_id: String,
    /// `print` output of the script (progress reports excluded).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prints: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// 1-based source line of a compile error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// Plays macros on the device one at a time and follows each run to its
/// end through the `macro_event` stream.
///
/// The device has a single playback slot; serializing here keeps this
/// client's own runs from failing on each other. Runs are tied to the RPC
/// connection: if it drops, the device cancels the run.
pub struct MacroRunner {
    pub rpc: Arc<RpcClient>,
    slot: tokio::sync::Mutex<()>,
}

impl MacroRunner {
    pub fn new(rpc: Arc<RpcClient>) -> Self {
        Self {
            rpc,
            slot: tokio::sync::Mutex::new(()),
        }
    }

    /// Runs one macro to completion. `on_progress(current, total)` sees the
    /// script's progress reports. Cancelling `cancel` (or the timeout)
    /// cancels the run on the device.
    pub async fn run<F: FnMut(u32, u32)>(
        &self,
        run: MacroRun,
        cancel: &CancellationToken,
        mut on_progress: F,
    ) -> Result<MacroOutcome> {
        let _slot = self.slot.lock().await;
        let connection = self.rpc.connection().await?;
        // Subscribe before starting: a short macro can finish before the
        // response to run_macro arrives.
        let mut events = self.rpc.events.subscribe();
        let source = match run.source {
            MacroSource::Script(script) => run_macro_request::Source::Script(script.into_bytes()),
            MacroSource::Path(path) => run_macro_request::Source::Path(path),
        };
        let reply = connection
            .request(
                request::Req::RunMacro(proto::RunMacroRequest {
                    source: Some(source),
                    paste: run.paste,
                    dry_run: run.dry_run,
                }),
                self.rpc.request_timeout,
            )
            .await
            .map_err(|e| match e {
                Error::Device { detail, .. } if detail.contains("already running") => {
                    Error::Device {
                        code: "ERROR_CODE_BUSY".to_owned(),
                        message: "another macro or paste is running on the device".to_owned(),
                        detail,
                    }
                }
                other => other,
            })?;
        let started = match reply {
            Some(response::Resp::RunMacro(started)) => started,
            _ => proto::RunMacroResponse::default(),
        };
        let mut outcome = MacroOutcome {
            phase: String::new(),
            execution_id: started.execution_id.clone(),
            prints: Vec::new(),
            error: None,
            line: None,
        };
        if !started.error.is_empty() {
            outcome.phase = "compile_error".to_owned();
            outcome.error = Some(started.error);
            outcome.line = (started.line > 0).then_some(started.line);
            return Ok(outcome);
        }
        if run.dry_run {
            outcome.phase = "valid".to_owned();
            return Ok(outcome);
        }

        let deadline = tokio::time::sleep(run.timeout);
        tokio::pin!(deadline);
        // Once we asked the device to cancel, wait a little for it to say so.
        let grace = tokio::time::sleep(Duration::MAX / 4);
        tokio::pin!(grace);
        let mut stop_reason: Option<&str> = None;
        loop {
            tokio::select! {
                received = events.recv() => match received {
                    Ok(proto::Event { event: Some(event::Event::MacroEvent(update)) })
                        if update.execution_id == started.execution_id =>
                    {
                        match (update.cur_step, update.all_step) {
                            (Some(current), Some(total)) => on_progress(current, total),
                            _ => {
                                if let Some(message) = &update.message {
                                    outcome.prints.push(message.clone());
                                }
                            }
                        }
                        match update.phase() {
                            proto::MacroPhase::Finished => {
                                outcome.phase = "finished".to_owned();
                                return Ok(outcome);
                            }
                            proto::MacroPhase::Failed => {
                                outcome.phase = "failed".to_owned();
                                outcome.error = Some(update.error);
                                return Ok(outcome);
                            }
                            proto::MacroPhase::Cancelled => {
                                outcome.phase = "cancelled".to_owned();
                                outcome.error = stop_reason.map(str::to_owned);
                                return Ok(outcome);
                            }
                            _ => {}
                        }
                    }
                    Ok(_) => {}
                    Err(RecvError::Lagged(missed)) => {
                        tracing::warn!(missed, "macro events lagged");
                    }
                    Err(RecvError::Closed) => {
                        return Err(Error::Unavailable("event stream closed".to_owned()));
                    }
                },
                _ = &mut deadline, if stop_reason.is_none() => {
                    stop_reason = Some("timed out; cancelled on the device");
                    self.cancel_on_device().await;
                    grace.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(5));
                }
                _ = cancel.cancelled(), if stop_reason.is_none() => {
                    stop_reason = Some("cancelled by the client");
                    self.cancel_on_device().await;
                    grace.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(5));
                }
                _ = &mut grace => {
                    outcome.phase = "cancelled".to_owned();
                    outcome.error = stop_reason.map(str::to_owned);
                    return Ok(outcome);
                }
                _ = connection.closed.cancelled() => {
                    return Err(Error::Unavailable(
                        "connection lost; the device cancels the macro".to_owned(),
                    ));
                }
            }
        }
    }

    async fn cancel_on_device(&self) {
        if let Err(e) = self
            .rpc
            .request(request::Req::CancelMacro(proto::CancelMacroRequest {}))
            .await
        {
            tracing::warn!("cancel_macro failed: {e}");
        }
    }
}
