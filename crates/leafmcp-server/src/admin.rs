//! Tools beyond driving the target: reading and downloading store files,
//! mirror probing, and the device's network, firmware, VPN, remote
//! access and key operations.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use base64::Engine as _;
use leafmcp_client::proto::{
    self, event, property::Prop, request::Req, response::Resp, start_ota_request,
    start_tailscale_install_request, tailscale_command_event,
};
use leafmcp_types::*;
use rmcp::model::ContentBlock;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::broadcast::{self, error::RecvError};

use crate::actions::Done;
use crate::{LeafMcp, ProgressSink, ToolOutput};

#[derive(Serialize)]
pub(crate) struct FileText {
    path: String,
    size: u64,
    modified_unix_ms: i64,
    text: String,
}

#[derive(Serialize)]
pub(crate) struct DownloadReport {
    path: String,
    local_path: String,
    bytes: u64,
    resumed_from: u64,
}

/// Saved next to a partial download, so a later call resumes it only
/// while the device's file is unchanged.
#[derive(Serialize, Deserialize)]
struct PartialDownload {
    path: String,
    etag: String,
}

#[derive(Serialize)]
struct MirrorReport {
    /// Every candidate was answered before the time limit.
    complete: bool,
    results: Vec<proto::MirrorProbeEvent>,
}

/// A property after an action that completes in the background.
#[derive(Serialize)]
struct Settled {
    /// It reached the awaited state before the time limit; otherwise
    /// `value` is the state at the limit.
    settled: bool,
    value: serde_json::Value,
}

#[derive(Serialize)]
struct CommandReport {
    pid: u32,
    /// Still running at the time limit; stop it with terminate.
    running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_code: Option<i32>,
    output: String,
    truncated: bool,
}

#[derive(Serialize)]
struct SignedNonce {
    encrypted_nonce_base64: String,
}

impl LeafMcp {
    /// Named properties as ProtoJSON, keyed by name.
    async fn properties_json(&self, names: &[&str]) -> Result<BTreeMap<String, serde_json::Value>> {
        let mut values = BTreeMap::new();
        for name in names {
            let prop = self.rpc.property(name).await?;
            values.insert((*name).to_owned(), Self::property_json(prop)?);
        }
        Ok(values)
    }

    /// Waits for `name` to change after an action (`changes` subscribed
    /// before it) until `settled` holds or `timeout` passes.
    async fn await_property<F: Fn(&Prop) -> bool>(
        &self,
        name: &str,
        mut changes: broadcast::Receiver<u32>,
        settled: F,
        timeout: Duration,
    ) -> Result<ToolOutput> {
        let number = Prop::number_of(name)
            .ok_or_else(|| Error::Other(format!("unknown property {name}")))?;
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            match tokio::time::timeout_at(deadline, changes.recv()).await {
                Ok(Ok(changed)) if changed != number => {}
                Ok(Ok(_)) | Ok(Err(RecvError::Lagged(_))) => {
                    let prop = self.rpc.property(name).await?;
                    if settled(&prop) {
                        return Self::json(&Settled {
                            settled: true,
                            value: Self::property_json(prop)?,
                        });
                    }
                }
                Ok(Err(RecvError::Closed)) | Err(_) => {
                    let prop = self.rpc.property(name).await?;
                    return Self::json(&Settled {
                        settled: false,
                        value: Self::property_json(prop)?,
                    });
                }
            }
        }
    }

    pub(crate) async fn read_text(&self, path: &str) -> Result<FileText> {
        let limit = self.args.file_read_bytes;
        let mut data = Vec::new();
        loop {
            let reply = self
                .rpc
                .request(Req::ReadFile(proto::ReadFileRequest {
                    path: path.to_owned(),
                    offset: data.len() as u64,
                    length: u32::try_from(limit).unwrap_or(u32::MAX),
                }))
                .await?;
            let Some(Resp::ReadFile(chunk)) = reply else {
                return Err(Error::Other("device returned no file data".to_owned()));
            };
            if chunk.file_size > limit {
                return Err(Error::InvalidArgument(format!(
                    "{path} has {} bytes, more than read returns ({limit}); use download",
                    chunk.file_size
                )));
            }
            let done = chunk.data.is_empty()
                || data.len() as u64 + chunk.data.len() as u64 >= chunk.file_size;
            data.extend_from_slice(&chunk.data);
            if done {
                let text = String::from_utf8(data).map_err(|_| {
                    Error::InvalidArgument(format!("{path} is not UTF-8 text; use download"))
                })?;
                return Ok(FileText {
                    path: path.to_owned(),
                    size: chunk.file_size,
                    modified_unix_ms: chunk.modified_at_unix_ms,
                    text,
                });
            }
        }
    }

    /// Streams a store file into `<local>.leafmcp-part` and renames it to
    /// `local` once complete, so `local` never holds a partial file. An
    /// interrupted download resumes on the next call while the device's
    /// file is unchanged.
    pub(crate) async fn download(
        &self,
        remote: &str,
        local: &str,
        overwrite: bool,
        progress: &ProgressSink,
    ) -> Result<DownloadReport> {
        let io = |context: String| move |source| Error::Io { context, source };
        if !overwrite && tokio::fs::try_exists(local).await.unwrap_or(false) {
            return Err(Error::InvalidArgument(format!(
                "{local} exists; pass overwrite to replace it"
            )));
        }
        let part = PathBuf::from(format!("{local}.leafmcp-part"));
        let record = PathBuf::from(format!("{local}.leafmcp-part.json"));
        let earlier = match (
            tokio::fs::read(&record).await,
            tokio::fs::metadata(&part).await,
        ) {
            (Ok(bytes), Ok(meta)) => serde_json::from_slice::<PartialDownload>(&bytes)
                .ok()
                .filter(|partial| partial.path == remote)
                .map(|partial| (partial.etag, meta.len())),
            _ => None,
        };
        let (if_range, offset) = match &earlier {
            Some((etag, len)) => (Some(etag.as_str()), *len),
            None => (None, 0),
        };
        let mut response = self
            .http
            .download(&self.access.token, remote, offset, if_range)
            .await?;
        // 206: the rest of an unchanged file; 200: the whole file.
        let resumed_from = if response.status().as_u16() == 206 {
            offset
        } else {
            0
        };
        let size = resumed_from + response.content_length().unwrap_or(0);
        let etag = response
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let mut file = if resumed_from > 0 {
            tokio::fs::OpenOptions::new().append(true).open(&part).await
        } else {
            tokio::fs::File::create(&part).await
        }
        .map_err(io(format!("writing {}", part.display())))?;
        let saved = serde_json::to_vec(&PartialDownload {
            path: remote.to_owned(),
            etag,
        })
        .map_err(|e| Error::Other(format!("encoding the download record: {e}")))?;
        tokio::fs::write(&record, saved)
            .await
            .map_err(io(format!("writing {}", record.display())))?;
        let mut written = resumed_from;
        loop {
            let chunk = response.chunk().await.map_err(|e| {
                Error::Unavailable(format!(
                    "download of {remote} broke off at byte {written}: {e}; call download again \
                     to resume"
                ))
            })?;
            let Some(chunk) = chunk else { break };
            file.write_all(&chunk)
                .await
                .map_err(io(format!("writing {}", part.display())))?;
            written += chunk.len() as u64;
            progress.report(written, size, "downloading");
        }
        file.flush()
            .await
            .map_err(io(format!("writing {}", part.display())))?;
        file.sync_all()
            .await
            .map_err(io(format!("writing {}", part.display())))?;
        drop(file);
        if written != size {
            return Err(Error::Unavailable(format!(
                "download of {remote} stopped at {written} of {size} bytes; call download again \
                 to resume"
            )));
        }
        tokio::fs::rename(&part, local)
            .await
            .map_err(io(format!("moving the download to {local}")))?;
        let _ = tokio::fs::remove_file(&record).await;
        Ok(DownloadReport {
            path: remote.to_owned(),
            local_path: local.to_owned(),
            bytes: size,
            resumed_from,
        })
    }

    pub(crate) async fn probe_mirrors(&self, urls: Vec<String>) -> Result<ToolOutput> {
        if urls.is_empty() {
            return Err(Error::InvalidArgument(
                "probe_mirrors needs urls".to_owned(),
            ));
        }
        // Subscribed first: results may arrive before the reply.
        let mut events = self.rpc.events.subscribe();
        let reply = self
            .rpc
            .request(Req::ProbeMirrors(proto::ProbeMirrorsRequest { urls }))
            .await?;
        let Some(Resp::ProbeMirrors(probe)) = reply else {
            return Err(Error::Other("device returned no probe id".to_owned()));
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        let mut results = Vec::new();
        let complete = loop {
            match tokio::time::timeout_at(deadline, events.recv()).await {
                Ok(Ok(proto::Event {
                    event: Some(event::Event::MirrorProbeEvent(found)),
                })) if found.probe_id == probe.probe_id => {
                    if found.done {
                        break true;
                    }
                    results.push(found);
                }
                Ok(Ok(_)) | Ok(Err(RecvError::Lagged(_))) => {}
                Ok(Err(RecvError::Closed)) | Err(_) => break false,
            }
        };
        Self::json(&MirrorReport { complete, results })
    }

    pub(crate) async fn network(&self, args: NetworkArgs) -> Result<ToolOutput> {
        let ssid = args
            .ssid
            .clone()
            .ok_or_else(|| Error::InvalidArgument("this action needs ssid".to_owned()));
        let changes = self.rpc.changes().await?;
        match args.action {
            NetworkAction::Status => {
                let mut report = self
                    .properties_json(&[
                        "network_config",
                        "ethernet_state",
                        "wlan_config",
                        "wlan_state",
                        "wpa_state",
                        "saved_wlan_networks",
                    ])
                    .await?;
                // The access point's password stays on the device.
                if let Some(psk) = report
                    .get_mut("wlan_config")
                    .and_then(|config| config.get_mut("ap"))
                    .and_then(|ap| ap.get_mut("psk"))
                {
                    *psk = serde_json::Value::String("<set>".to_owned());
                }
                Self::json(&report)
            }
            NetworkAction::RenewDhcp => {
                self.rpc
                    .request(Req::RenewDhcpLease(proto::RenewDhcpLeaseRequest {}))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: None,
                })
            }
            NetworkAction::WifiScan => {
                self.rpc
                    .request(Req::ScanWlan(proto::WlanScanRequest {}))
                    .await?;
                self.await_property(
                    "wlan_scan_state",
                    changes,
                    |prop| matches!(prop, Prop::WlanScanState(state) if !state.scanning),
                    Duration::from_secs(20),
                )
                .await
            }
            NetworkAction::WifiConnect => {
                let ssid = ssid?;
                self.rpc
                    .request(Req::ConnectWlan(proto::ConnectWlanRequest {
                        ssid: ssid.clone(),
                        username: args.username,
                        psk: args.password,
                    }))
                    .await?;
                self.await_property(
                    "wpa_state",
                    changes,
                    |prop| {
                        matches!(prop, Prop::WpaState(state)
                            if state.wpa_state == "COMPLETED"
                                && state.ssid.as_deref() == Some(ssid.as_str()))
                    },
                    Duration::from_secs(30),
                )
                .await
            }
            NetworkAction::WifiDisconnect => {
                self.rpc
                    .request(Req::DisconnectWlan(proto::DisconnectWlanRequest {
                        ssid: ssid?,
                    }))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: None,
                })
            }
            NetworkAction::WifiForget => {
                self.rpc
                    .request(Req::ForgetWlan(proto::ForgetWlanRequest { ssid: ssid? }))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: None,
                })
            }
        }
    }

    pub(crate) async fn timezones(&self, args: TimezonesArgs) -> Result<ToolOutput> {
        let reply = self
            .rpc
            .request(Req::GetTimezoneList(proto::GetTimezoneListRequest {}))
            .await?;
        let Some(Resp::GetTimezoneList(list)) = reply else {
            return Err(Error::Other("device returned no time zones".to_owned()));
        };
        let Some(filter) = args.filter.map(|f| f.to_lowercase()) else {
            let names: Vec<String> = list.zones.into_iter().map(|zone| zone.name).collect();
            return Self::json(&names);
        };
        let zones: Vec<proto::TimezoneInfo> = list
            .zones
            .into_iter()
            .filter(|zone| {
                std::iter::once(&zone.name)
                    .chain(&zone.aliases)
                    .chain(&zone.countries)
                    .any(|text| text.to_lowercase().contains(&filter))
            })
            .collect();
        Self::json(&zones)
    }

    pub(crate) async fn firmware_update(&self, args: FirmwareArgs) -> Result<ToolOutput> {
        match args.action {
            FirmwareAction::Status => Self::json(
                &self
                    .properties_json(&["ota_state", "ota_update_check_state"])
                    .await?,
            ),
            FirmwareAction::Check => {
                let changes = self.rpc.changes().await?;
                self.rpc
                    .request(Req::CheckOtaUpdates(proto::CheckOtaUpdatesRequest {
                        show_all: args.show_all,
                    }))
                    .await?;
                self.await_property(
                    "ota_update_check_state",
                    changes,
                    |prop| matches!(prop, Prop::OtaUpdateCheckState(state) if !state.checking),
                    Duration::from_secs(60),
                )
                .await
            }
            FirmwareAction::Start => {
                let source = match (args.update_id, args.path) {
                    (Some(id), None) => start_ota_request::Source::UpdateId(id),
                    (None, Some(path)) => start_ota_request::Source::Path(path),
                    _ => {
                        return Err(Error::InvalidArgument(
                            "give exactly one of update_id and path".to_owned(),
                        ));
                    }
                };
                self.rpc
                    .request(Req::StartOta(proto::StartOtaRequest {
                        source: Some(source),
                        no_switch_ab: args.no_switch_ab,
                    }))
                    .await?;
                tokio::time::sleep(Duration::from_millis(500)).await;
                Self::json(&Self::property_json(self.rpc.property("ota_state").await?)?)
            }
            FirmwareAction::Cancel => {
                self.rpc
                    .request(Req::CancelOta(proto::CancelOtaRequest {}))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: None,
                })
            }
        }
    }

    pub(crate) async fn tailscale(&self, args: TailscaleArgs) -> Result<ToolOutput> {
        match args.action {
            TailscaleAction::Status => Self::json(
                &self
                    .properties_json(&[
                        "tailscale_enabled",
                        "tailscale_status",
                        "vpn_install_state",
                    ])
                    .await?,
            ),
            TailscaleAction::Install => {
                let source = match (args.url, args.source.unwrap_or(TailscaleSource::Official)) {
                    (Some(url), _) => start_tailscale_install_request::Source::CustomUrl(url),
                    (None, TailscaleSource::Official) => {
                        start_tailscale_install_request::Source::Latest(
                            proto::TailscaleDownloadSource::Official as i32,
                        )
                    }
                    (None, TailscaleSource::LeafkvmCdn) => {
                        start_tailscale_install_request::Source::Latest(
                            proto::TailscaleDownloadSource::LeafkvmCdn as i32,
                        )
                    }
                };
                self.rpc
                    .request(Req::StartTailscaleInstall(
                        proto::StartTailscaleInstallRequest {
                            source: Some(source),
                        },
                    ))
                    .await?;
                tokio::time::sleep(Duration::from_millis(500)).await;
                Self::json(&Self::property_json(
                    self.rpc.property("vpn_install_state").await?,
                )?)
            }
            TailscaleAction::CancelInstall => {
                self.rpc
                    .request(Req::CancelVpnInstall(proto::CancelVpnInstallRequest {}))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: None,
                })
            }
            TailscaleAction::Run => {
                let timeout = Duration::from_millis(args.timeout_ms.unwrap_or(15_000));
                self.tailscale_run(args.args, timeout).await
            }
            TailscaleAction::Terminate => {
                let pid = args
                    .pid
                    .ok_or_else(|| Error::InvalidArgument("terminate needs pid".to_owned()))?;
                self.rpc
                    .request(Req::TerminateTailscaleCommand(
                        proto::TerminateTailscaleCommandRequest { pid },
                    ))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: None,
                })
            }
        }
    }

    /// Runs `tailscale <args>` and collects its output until it exits or
    /// `timeout` passes; a command still running (`tailscale up` waiting
    /// for a login) keeps running.
    async fn tailscale_run(&self, args: Vec<String>, timeout: Duration) -> Result<ToolOutput> {
        // Subscribed first: output may arrive before the reply.
        let mut events = self.rpc.events.subscribe();
        let reply = self
            .rpc
            .request(Req::RunTailscaleCommand(
                proto::RunTailscaleCommandRequest { args },
            ))
            .await?;
        let Some(Resp::RunTailscaleCommand(started)) = reply else {
            return Err(Error::Other("device returned no process id".to_owned()));
        };
        let deadline = tokio::time::Instant::now() + timeout;
        let mut report = CommandReport {
            pid: started.pid,
            running: true,
            exit_code: None,
            output: String::new(),
            truncated: false,
        };
        loop {
            match tokio::time::timeout_at(deadline, events.recv()).await {
                Ok(Ok(proto::Event {
                    event: Some(event::Event::TailscaleCommandEvent(update)),
                })) if update.pid == started.pid => match update.event {
                    Some(tailscale_command_event::Event::Output(text)) => {
                        if report.output.len() + text.len() > self.args.shell_output_bytes {
                            report.truncated = true;
                        } else {
                            report.output.push_str(&text);
                        }
                    }
                    Some(tailscale_command_event::Event::Exit(exit)) => {
                        report.running = false;
                        report.exit_code = exit.exit_code;
                        break;
                    }
                    None => {}
                },
                Ok(Ok(_)) | Ok(Err(RecvError::Lagged(_))) => {}
                Ok(Err(RecvError::Closed)) | Err(_) => break,
            }
        }
        let failed = !report.running && report.exit_code != Some(0);
        let mut output = Self::json(&report)?;
        output.is_error = failed;
        Ok(output)
    }

    pub(crate) async fn rustdesk(&self, args: RustdeskArgs) -> Result<ToolOutput> {
        let approve = match args.action {
            RustdeskAction::Status => {
                return Self::json(&self.properties_json(&["rustdesk_status"]).await?);
            }
            RustdeskAction::Approve => true,
            RustdeskAction::Reject => false,
        };
        let conn_id = args
            .conn_id
            .ok_or_else(|| Error::InvalidArgument("this action needs conn_id".to_owned()))?;
        self.rpc
            .request(Req::RustdeskCmAction(proto::RustdeskCmActionRequest {
                conn_id,
                approve,
            }))
            .await?;
        Self::json(&Done {
            ok: true,
            detail: None,
        })
    }

    pub(crate) async fn device_gui_screenshot(&self) -> Result<ToolOutput> {
        let reply = self
            .rpc
            .request(Req::RequestGuiScreenshot(
                proto::RequestGuiScreenshotRequest {},
            ))
            .await?;
        let Some(Resp::RequestGuiScreenshot(shot)) = reply else {
            return Err(Error::Other("device returned no image".to_owned()));
        };
        Ok(ToolOutput {
            content: vec![ContentBlock::image(
                base64::engine::general_purpose::STANDARD.encode(&shot.image),
                "image/png",
            )],
            is_error: false,
        })
    }

    pub(crate) async fn sign_nonce(&self, args: SignNonceArgs) -> Result<ToolOutput> {
        let nonce = base64::engine::general_purpose::STANDARD
            .decode(args.nonce_base64.trim())
            .map_err(|e| Error::InvalidArgument(format!("nonce_base64: {e}")))?;
        if nonce.len() != 32 {
            return Err(Error::InvalidArgument(format!(
                "the nonce must be 32 bytes, got {}",
                nonce.len()
            )));
        }
        let reply = self
            .rpc
            .request(Req::SignNonce(proto::SignNonceRequest { nonce }))
            .await?;
        let Some(Resp::SignNonce(signed)) = reply else {
            return Err(Error::Other("device returned no result".to_owned()));
        };
        Self::json(&SignedNonce {
            encrypted_nonce_base64: base64::engine::general_purpose::STANDARD
                .encode(&signed.encrypted_nonce),
        })
    }
}
