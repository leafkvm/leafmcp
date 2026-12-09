use std::collections::BTreeMap;
use std::time::Duration;

use leafmcp_client::proto::{self, property::Prop, request::Req, response::Resp};
use leafmcp_client::{MacroOutcome, MacroRun, MacroSource, ShellRun};
use leafmcp_input::{KeyPresses, MouseGesture, TextTyping};
use leafmcp_types::*;
use rmcp::model::ContentBlock;
use serde::Serialize;
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};
use tokio_util::sync::CancellationToken;

use crate::catalog::{ToolCall, ToolSpec};
use crate::{LeafMcp, ProgressSink, ToolOutput};

/// Properties `device_status` shows, in this order.
const STATUS_PROPERTIES: &[&str] = &[
    "device_info",
    "video_input_state",
    "active_video_input",
    "usb_state",
    "usb_config",
    "keyboard_layout",
    "keyboard_led_state",
    "keys_down_state",
    "virtual_media_state",
    "stream_info",
    "jiggler",
];

#[derive(Serialize)]
struct StatusReport {
    device: String,
    /// Tier of the access token, when known from login.
    token_tier: Option<String>,
    /// Layout typed text and character shortcuts are mapped through; it
    /// must match the target operating system's layout.
    keyboard_layout: String,
    properties: BTreeMap<String, serde_json::Value>,
}

#[derive(Serialize)]
struct PropertyInfo {
    name: &'static str,
    number: u32,
    min_tier: &'static str,
    read_only: bool,
    lazy: bool,
}

#[derive(Serialize)]
struct UploadReport {
    path: String,
    bytes: u64,
    resumed_from: u64,
}

#[derive(Serialize)]
pub(crate) struct Done {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl LeafMcp {
    /// Runs a tool and folds failures into a tool error the model can read.
    pub async fn call(
        &self,
        call: ToolCall,
        cancel: &CancellationToken,
        progress: &ProgressSink,
    ) -> ToolOutput {
        let name = call.name();
        let hidden = ToolSpec::catalog()
            .into_iter()
            .find(|spec| spec.name == name && !spec.enabled(&self.args));
        let result = match hidden {
            Some(spec) => {
                let group = spec.group.name();
                Err(Error::InvalidArgument(format!(
                    "{name} is not exposed by this leafmcp: it belongs to the {group} tool \
                     group, which leafmcp must be restarted with (--tools ...,{group})"
                )))
            }
            None => self.dispatch(call, cancel, progress).await,
        };
        result.unwrap_or_else(|e| {
            tracing::info!(tool = name, "failed: {e}");
            let mut message = e.to_string();
            // The device's tier refusals read "requires full access, this
            // token is control"; other refusals have other reasons.
            if matches!(&e, Error::Device { code, detail, .. }
                if code == "ERROR_CODE_PERMISSION_DENIED" && detail.starts_with("requires "))
            {
                message.push_str(
                    " (the device refused this for the access token's tier; the user can log \
                     in again with a higher tier: leafmcp login)",
                );
            }
            ToolOutput {
                content: vec![ContentBlock::text(message)],
                is_error: true,
            }
        })
    }

    async fn dispatch(
        &self,
        call: ToolCall,
        cancel: &CancellationToken,
        progress: &ProgressSink,
    ) -> Result<ToolOutput> {
        match call {
            ToolCall::Screenshot(args) => self.screenshot(&args).await,
            ToolCall::DeviceStatus(_) => self.device_status().await,
            ToolCall::GetProperty(args) => self.get_property(args).await,
            ToolCall::PressKeys(args) => {
                let script = KeyPresses {
                    keys: args.keys,
                    repeat: args.repeat.unwrap_or(1),
                    interval_ms: args.interval_ms.unwrap_or(50),
                    layout: args.layout,
                    tap_ms: self.args.tap_ms,
                }
                .script(&self.args.limits)?;
                let outcome = self
                    .play(self.input_run(script, false, None), cancel, |c, t| {
                        progress.report(u64::from(c), u64::from(t), "keys")
                    })
                    .await?;
                self.after(outcome, args.screenshot_after_ms).await
            }
            ToolCall::TypeText(args) => self.type_text(args, cancel, progress).await,
            ToolCall::Mouse(args) => self.mouse(args, cancel).await,
            ToolCall::RunMacro(args) => {
                let source = match (args.script, args.path) {
                    (Some(script), None) => MacroSource::Script(script),
                    (None, Some(path)) => MacroSource::Path(path),
                    _ => {
                        return Err(Error::InvalidArgument(
                            "give exactly one of script and path".to_owned(),
                        ));
                    }
                };
                let run = MacroRun {
                    source,
                    paste: false,
                    dry_run: args.dry_run,
                    timeout: args
                        .timeout_ms
                        .map(Duration::from_millis)
                        .unwrap_or(Duration::from_secs(self.args.macro_timeout_secs)),
                };
                let outcome = self
                    .play(run, cancel, |c, t| {
                        progress.report(u64::from(c), u64::from(t), "macro")
                    })
                    .await?;
                self.after(outcome, args.screenshot_after_ms).await
            }
            ToolCall::MacroControl(args) => {
                let req = match args.action {
                    MacroControlAction::Pause => Req::PauseMacro(proto::PauseMacroRequest {}),
                    MacroControlAction::Resume => Req::ResumeMacro(proto::ResumeMacroRequest {}),
                    MacroControlAction::Cancel => Req::CancelMacro(proto::CancelMacroRequest {}),
                };
                self.rpc.request(req).await?;
                Self::json(&Done {
                    ok: true,
                    detail: None,
                })
            }
            ToolCall::CalibrateMouse(_) => {
                let reply = self
                    .rpc
                    .request(Req::CalibrateResolution(
                        proto::CalibrateResolutionRequest {},
                    ))
                    .await?;
                match reply {
                    Some(Resp::CalibrateResolution(area)) => Self::json(&area),
                    _ => Err(Error::Other("device returned no calibration".to_owned())),
                }
            }
            ToolCall::VirtualMedia(args) => self.virtual_media(args).await,
            ToolCall::Files(args) => self.files(args, progress).await,
            ToolCall::Network(args) => self.network(args).await,
            ToolCall::Timezones(args) => self.timezones(args).await,
            ToolCall::FirmwareUpdate(args) => self.firmware_update(args).await,
            ToolCall::Tailscale(args) => self.tailscale(args).await,
            ToolCall::Rustdesk(args) => self.rustdesk(args).await,
            ToolCall::DeviceGuiScreenshot(_) => self.device_gui_screenshot().await,
            ToolCall::FactoryReset(_) => {
                self.rpc
                    .request(Req::FactoryReset(proto::FactoryResetRequest {}))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: Some(
                        "the device is resetting to factory settings; this token no longer works"
                            .to_owned(),
                    ),
                })
            }
            ToolCall::SetPassword(args) => {
                self.rpc
                    .request(Req::SetAuthPassword(proto::SetAuthPasswordRequest {
                        tier: args.tier.name().to_owned(),
                        password: args.password,
                    }))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: None,
                })
            }
            ToolCall::SetTlsCertificate(args) => {
                self.rpc
                    .request(Req::SetTlsCertificate(proto::SetTlsCertificateRequest {
                        certificate: args.certificate,
                        private_key: args.private_key,
                    }))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: Some(
                        "stored; leafmcp pins the old certificate, so run `leafmcp login` once \
                         the device serves the new one"
                            .to_owned(),
                    ),
                })
            }
            ToolCall::Logout(_) => {
                self.rpc
                    .request(Req::Logout(proto::LogoutRequest {}))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: Some(
                        "the access token is revoked; leafmcp needs `leafmcp login` again"
                            .to_owned(),
                    ),
                })
            }
            ToolCall::SignNonce(args) => self.sign_nonce(args).await,
            ToolCall::SetVideoSocket(args) => {
                self.rpc
                    .request(Req::SetVideoSocket(proto::SetVideoSocketRequest {
                        path: args.path,
                    }))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: None,
                })
            }
            ToolCall::DecideLogin(args) => {
                self.rpc
                    .request(Req::ManualAuthDecision(proto::ManualAuthDecisionRequest {
                        request_id: args.request_id,
                        approve: args.approve,
                        tier: args
                            .tier
                            .map(AccessTier::name)
                            .unwrap_or_default()
                            .to_owned(),
                    }))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: None,
                })
            }
            ToolCall::WakeOnLan(args) => self.wake_on_lan(args).await,
            ToolCall::ReconnectUsb(_) => {
                self.rpc
                    .request(Req::ReconnectUsb(proto::ReconnectUsbRequest {}))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: Some("USB gadget reattached; the target re-enumerates it".to_owned()),
                })
            }
            ToolCall::SetProperty(args) => self.set_property(args).await,
            ToolCall::RebootKvm(args) => {
                let mode = match args.mode {
                    RebootMode::Normal => proto::RebootMode::Normal,
                    RebootMode::Loader => proto::RebootMode::Loader,
                    RebootMode::Menu => proto::RebootMode::Menu,
                };
                self.rpc
                    .request(Req::Reboot(proto::RebootRequest { mode: mode as i32 }))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: Some("the KVM device is rebooting".to_owned()),
                })
            }
            ToolCall::RawRequest(args) => self.raw_request(args).await,
            ToolCall::DeviceShell(args) => {
                let outcome = self
                    .terminal
                    .run(ShellRun {
                        command: args.command,
                        args: args.args,
                        timeout: Duration::from_millis(args.timeout_ms.unwrap_or(30_000)),
                        output_limit: self.args.shell_output_bytes,
                    })
                    .await?;
                let failed = outcome.timed_out || outcome.exit_code.is_some_and(|code| code != 0);
                let mut output = Self::json(&outcome)?;
                output.is_error = failed;
                Ok(output)
            }
        }
    }

    pub(crate) fn json<T: Serialize>(value: &T) -> Result<ToolOutput> {
        let text = serde_json::to_string_pretty(value)
            .map_err(|e| Error::Other(format!("encoding the result: {e}")))?;
        Ok(ToolOutput {
            content: vec![ContentBlock::text(text)],
            is_error: false,
        })
    }

    /// A property as ProtoJSON, e.g. `{"jiggler": {...}}` reduced to the inner value.
    pub(crate) fn property_json(prop: Prop) -> Result<serde_json::Value> {
        let value = serde_json::to_value(proto::Property { prop: Some(prop) })
            .map_err(|e| Error::Other(format!("encoding a property: {e}")))?;
        Ok(match value {
            serde_json::Value::Object(map) => map
                .into_iter()
                .next()
                .map(|(_, inner)| inner)
                .unwrap_or_default(),
            other => other,
        })
    }

    async fn device_status(&self) -> Result<ToolOutput> {
        let cached = self.rpc.cached_properties().await?;
        let mut properties = BTreeMap::new();
        for name in STATUS_PROPERTIES {
            let Some(number) = Prop::number_of(name) else {
                continue;
            };
            if let Some(prop) = cached.get(&number) {
                properties.insert((*name).to_owned(), Self::property_json(prop.clone())?);
            }
        }
        // "" and the legacy "en_US" both mean en-US on the device, and an id
        // without an OS suffix means Windows.
        let keyboard_layout = Prop::number_of("keyboard_layout")
            .and_then(|number| cached.get(&number))
            .and_then(|prop| match prop {
                Prop::KeyboardLayout(layout) => Some(layout.layout.clone()),
                _ => None,
            })
            .filter(|layout| !layout.is_empty() && layout != "en_US")
            .unwrap_or_else(|| "en-US".to_owned());
        let keyboard_layout = if ["-win", "-linux", "-mac"]
            .iter()
            .any(|suffix| keyboard_layout.ends_with(suffix))
        {
            keyboard_layout
        } else {
            format!("{keyboard_layout}-win")
        };
        Self::json(&StatusReport {
            device: self.access.address.origin.clone(),
            token_tier: self.access.tier.clone(),
            keyboard_layout,
            properties,
        })
    }

    async fn get_property(&self, args: GetPropertyArgs) -> Result<ToolOutput> {
        let Some(name) = args.name else {
            let list: Vec<PropertyInfo> = (1..=u32::from(u8::MAX))
                .filter_map(|number| {
                    Some(PropertyInfo {
                        name: Prop::name_of(number)?,
                        number,
                        min_tier: match Prop::tier_of(number)? {
                            proto::Tier::ReadOnly => "read_only",
                            proto::Tier::Control => "control",
                            proto::Tier::Full => "full",
                        },
                        read_only: Prop::read_only_of(number)?,
                        lazy: Prop::lazy_of(number)?,
                    })
                })
                .collect();
            return Self::json(&list);
        };
        let prop = self.rpc.property(&name).await?;
        Self::json(&Self::property_json(prop)?)
    }

    /// Plays a macro to its end. A failure caused by a function this
    /// firmware lacks becomes an error that says so.
    async fn play<F: FnMut(u32, u32)>(
        &self,
        run: MacroRun,
        cancel: &CancellationToken,
        on_progress: F,
    ) -> Result<MacroOutcome> {
        let outcome = self.macros.run(run, cancel, on_progress).await?;
        if let Some(error) = &outcome.error {
            let newer = [
                "type",
                "shortcut",
                "set_layout",
                "set_type_delay",
                "unsupported",
            ];
            if error.contains("Function not found") && newer.iter().any(|f| error.contains(f)) {
                return Err(Error::Unsupported(format!(
                    "this firmware lacks the keyboard functions leafmcp needs; update LeafKVM ({error})"
                )));
            }
        }
        Ok(outcome)
    }

    /// An input macro with the default timeout, reporting progress.
    fn input_run(&self, script: String, paste: bool, timeout: Option<Duration>) -> MacroRun {
        MacroRun {
            source: MacroSource::Script(script),
            paste,
            dry_run: false,
            timeout: timeout.unwrap_or(Duration::from_secs(self.args.macro_timeout_secs)),
        }
    }

    /// The outcome of an input macro, plus a screenshot when asked for.
    async fn after(
        &self,
        outcome: MacroOutcome,
        screenshot_after_ms: Option<u32>,
    ) -> Result<ToolOutput> {
        let finished = matches!(outcome.phase.as_str(), "finished" | "valid");
        let mut output = Self::json(&outcome)?;
        output.is_error = !finished;
        if let (true, Some(delay)) = (finished, screenshot_after_ms) {
            tokio::time::sleep(Duration::from_millis(u64::from(delay))).await;
            let shot = self.screenshot(&ScreenshotArgs::default()).await?;
            output.content.extend(shot.content);
        }
        Ok(output)
    }

    async fn type_text(
        &self,
        args: TypeTextArgs,
        cancel: &CancellationToken,
        progress: &ProgressSink,
    ) -> Result<ToolOutput> {
        if args.text.is_empty() {
            return Err(Error::InvalidArgument("text is empty".to_owned()));
        }
        let typing = TextTyping {
            text: args.text,
            layout: args.layout,
            delay_ms: args.delay_ms.unwrap_or(self.args.type_delay_ms),
            tap_ms: self.args.tap_ms,
        };
        let scripts = typing.scripts(&self.args.limits)?;
        if scripts.len() > 1 {
            // Several macros: make sure the whole text is typeable before
            // the first one types anything.
            for check in typing.validation_scripts(&self.args.limits)? {
                let outcome = self
                    .play(self.input_run(check, false, None), cancel, |_, _| {})
                    .await?;
                if outcome.phase != "finished" {
                    return self.after(outcome, None).await;
                }
            }
        }
        let total: u64 = scripts.iter().map(|script| script.characters).sum();
        let mut done = 0u64;
        let mut last = None;
        for script in scripts {
            let offset = done;
            // Tabs split a macro into several keyboard::type calls, each
            // counting from zero; a count going back marks the next call.
            let (mut base, mut last_current, mut last_total) = (0u64, 0u64, 0u64);
            let outcome = self
                .play(
                    self.input_run(script.source, true, None),
                    cancel,
                    |current, call_total| {
                        let (current, call_total) = (u64::from(current), u64::from(call_total));
                        if current < last_current || (last_total != 0 && call_total != last_total) {
                            base += last_total;
                        }
                        last_current = current;
                        last_total = call_total;
                        progress.report((offset + base + current).min(total), total, "typing");
                    },
                )
                .await?;
            done += script.characters;
            let finished = outcome.phase == "finished";
            last = Some(outcome);
            if !finished {
                break;
            }
        }
        let outcome = last.ok_or_else(|| Error::InvalidArgument("nothing to type".to_owned()))?;
        self.after(outcome, args.screenshot_after_ms).await
    }

    async fn mouse(&self, args: MouseArgs, cancel: &CancellationToken) -> Result<ToolOutput> {
        let usb = match self.rpc.property("usb_config").await? {
            Prop::UsbConfig(usb) => usb,
            _ => return Err(Error::Other("unexpected usb_config value".to_owned())),
        };
        if !usb.absolute_mouse {
            return Err(Error::InvalidArgument(
                "the device's absolute mouse is disabled (usb_config.absolute_mouse)".to_owned(),
            ));
        }
        let geometry = self.geometry().await?;
        let at = match (args.x, args.y) {
            (Some(x), Some(y)) => Some((x, y)),
            (None, None) => None,
            _ => return Err(Error::InvalidArgument("give both x and y".to_owned())),
        };
        let to = match (args.to_x, args.to_y) {
            (Some(x), Some(y)) => Some((x, y)),
            _ => None,
        };
        let script = MouseGesture {
            action: args.action,
            at,
            to,
            direction: args.direction,
            amount: args.amount.unwrap_or(3),
            drag_steps: 10,
            relative_wheel: usb.relative_mouse,
        }
        .script(&geometry)?;
        let outcome = self
            .play(self.input_run(script, false, None), cancel, |_, _| {})
            .await?;
        self.after(outcome, args.screenshot_after_ms).await
    }

    async fn virtual_media(&self, args: VirtualMediaArgs) -> Result<ToolOutput> {
        let mode = match args.mode.unwrap_or(MediaMode::Cdrom) {
            MediaMode::Cdrom => proto::VirtualMediaMode::Cdrom,
            MediaMode::DiskRo => proto::VirtualMediaMode::DiskRo,
            MediaMode::DiskRw => proto::VirtualMediaMode::DiskRw,
        } as i32;
        let required = |value: Option<String>, what: &str| {
            value.ok_or_else(|| Error::InvalidArgument(format!("this action needs {what}")))
        };
        let req = match args.action {
            MediaAction::Status => None,
            MediaAction::MountUrl => Some(Req::MountHttpMedia(proto::MountHttpMediaRequest {
                url: required(args.url, "url")?,
                mode,
            })),
            MediaAction::MountFile => {
                Some(Req::MountStorageMedia(proto::MountStorageMediaRequest {
                    path: required(args.path, "path")?,
                    mode,
                }))
            }
            MediaAction::Eject => Some(Req::EjectMedia(proto::EjectMediaRequest {
                force: args.force,
            })),
            MediaAction::Insert => Some(Req::InsertMedia(proto::InsertMediaRequest {})),
            MediaAction::History => {
                let history = self.rpc.property("http_media_history").await?;
                return Self::json(&Self::property_json(history)?);
            }
            MediaAction::ClearHistory => Some(Req::ClearHttpMediaHistory(
                proto::ClearHttpMediaHistoryRequest {},
            )),
            MediaAction::ProbeMirrors => return self.probe_mirrors(args.urls).await,
        };
        if let Some(req) = req {
            self.rpc.request(req).await.map_err(|e| match e {
                Error::Device { code, message, detail } if code == "ERROR_CODE_MEDIA_BUSY" => {
                    Error::Device {
                        code,
                        message: format!("{message} (the target holds the medium; retry with force=true to eject anyway)"),
                        detail,
                    }
                }
                other => other,
            })?;
            // The new state is pushed right after the request completes.
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let state = self.rpc.property("virtual_media_state").await?;
        Self::json(&Self::property_json(state)?)
    }

    async fn files(&self, args: FilesArgs, progress: &ProgressSink) -> Result<ToolOutput> {
        let path = || {
            args.path
                .clone()
                .ok_or_else(|| Error::InvalidArgument("this action needs path".to_owned()))
        };
        match args.action {
            FilesAction::List => {
                let reply = self
                    .rpc
                    .request(Req::ListFiles(proto::ListFilesRequest {
                        path: args.path.clone().unwrap_or_default(),
                    }))
                    .await?;
                match reply {
                    Some(Resp::ListFiles(list)) => Self::json(&list),
                    _ => Self::json(&proto::ListFilesResponse::default()),
                }
            }
            FilesAction::Upload => {
                let local = args
                    .local_path
                    .clone()
                    .ok_or_else(|| Error::InvalidArgument("upload needs local_path".to_owned()))?;
                let report = self
                    .upload(&local, &path()?, args.overwrite, progress)
                    .await?;
                Self::json(&report)
            }
            FilesAction::FetchUrl => {
                let url = args
                    .url
                    .clone()
                    .ok_or_else(|| Error::InvalidArgument("fetch_url needs url".to_owned()))?;
                self.rpc
                    .request(Req::StartUrlDownload(proto::StartUrlDownloadRequest {
                        url,
                        path: path()?,
                        overwrite: args.overwrite,
                    }))
                    .await?;
                tokio::time::sleep(Duration::from_millis(500)).await;
                let state = self.rpc.property("url_download_state").await?;
                Self::json(&Self::property_json(state)?)
            }
            FilesAction::DownloadStatus => {
                let state = self.rpc.property("url_download_state").await?;
                Self::json(&Self::property_json(state)?)
            }
            FilesAction::CancelDownload => {
                self.rpc
                    .request(Req::CancelUrlDownload(proto::CancelUrlDownloadRequest {
                        keep_partial: false,
                    }))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: None,
                })
            }
            FilesAction::Delete => {
                self.rpc
                    .request(Req::DeleteFile(proto::DeleteFileRequest {
                        path: path()?,
                        recursive: args.recursive,
                        partial_upload: false,
                    }))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: None,
                })
            }
            FilesAction::Read => Self::json(&self.read_text(&path()?).await?),
            FilesAction::Download => {
                let local = args.local_path.clone().ok_or_else(|| {
                    Error::InvalidArgument("download needs local_path".to_owned())
                })?;
                let report = self
                    .download(&path()?, &local, args.overwrite, progress)
                    .await?;
                Self::json(&report)
            }
            FilesAction::Rename => {
                let to = args
                    .to
                    .clone()
                    .ok_or_else(|| Error::InvalidArgument("rename needs to".to_owned()))?;
                self.rpc
                    .request(Req::RenameFile(proto::RenameFileRequest {
                        from: path()?,
                        to,
                        overwrite: args.overwrite,
                    }))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: None,
                })
            }
            FilesAction::CreateDiskImage => {
                let size_mib = args.size_mib.ok_or_else(|| {
                    Error::InvalidArgument("create_disk_image needs size_mib".to_owned())
                })?;
                self.rpc
                    .request(Req::CreateDiskImage(proto::CreateDiskImageRequest {
                        path: path()?,
                        size: size_mib.saturating_mul(1024 * 1024),
                    }))
                    .await?;
                Self::json(&Done {
                    ok: true,
                    detail: Some(format!(
                        "{size_mib} MiB image created; the target has to format it before use"
                    )),
                })
            }
        }
    }

    /// Resumable upload: begin_file_upload resumes a partial upload of the
    /// same size, then the bytes go over HTTP PATCH in chunks.
    async fn upload(
        &self,
        local: &str,
        remote: &str,
        overwrite: bool,
        progress: &ProgressSink,
    ) -> Result<UploadReport> {
        let io = |context: String| move |source| Error::Io { context, source };
        let mut file = tokio::fs::File::open(local)
            .await
            .map_err(io(format!("opening {local}")))?;
        let size = file
            .metadata()
            .await
            .map_err(io(format!("reading {local}")))?
            .len();
        let reply = self
            .rpc
            .request(Req::BeginFileUpload(proto::BeginFileUploadRequest {
                path: remote.to_owned(),
                size,
                overwrite,
            }))
            .await?;
        let Some(Resp::BeginFileUpload(session)) = reply else {
            return Err(Error::Other("device returned no upload session".to_owned()));
        };
        let resumed_from = session.offset;
        let mut offset = session.offset;
        let mut buffer = vec![0u8; self.args.upload_chunk_bytes.max(64 * 1024)];
        while offset < size {
            file.seek(std::io::SeekFrom::Start(offset))
                .await
                .map_err(io(format!("seeking {local}")))?;
            let want = buffer.len().min((size - offset) as usize);
            file.read_exact(&mut buffer[..want])
                .await
                .map_err(io(format!("reading {local}")))?;
            offset = self
                .http
                .upload_chunk(
                    &self.access.token,
                    &session.upload_id,
                    offset,
                    buffer[..want].to_vec(),
                )
                .await?;
            progress.report(offset, size, "uploading");
        }
        Ok(UploadReport {
            path: remote.to_owned(),
            bytes: size,
            resumed_from,
        })
    }

    async fn wake_on_lan(&self, args: WakeOnLanArgs) -> Result<ToolOutput> {
        let mac = match (args.mac, args.name) {
            (Some(mac), _) => mac,
            (None, Some(name)) => match self.rpc.property("wake_on_lan_devices").await? {
                Prop::WakeOnLanDevices(saved) => saved
                    .devices
                    .into_iter()
                    .find(|device| device.name.eq_ignore_ascii_case(&name))
                    .map(|device| device.mac_address)
                    .ok_or_else(|| {
                        Error::InvalidArgument(format!(
                            "no saved Wake-on-LAN device named {name:?}"
                        ))
                    })?,
                _ => {
                    return Err(Error::Other(
                        "unexpected wake_on_lan_devices value".to_owned(),
                    ));
                }
            },
            (None, None) => {
                return Err(Error::InvalidArgument("give mac or name".to_owned()));
            }
        };
        self.rpc
            .request(Req::SendWolPacket(proto::SendWolPacketRequest {
                mac_address: mac.clone(),
            }))
            .await?;
        Self::json(&Done {
            ok: true,
            detail: Some(format!("magic packet sent to {mac}")),
        })
    }

    async fn set_property(&self, args: SetPropertyArgs) -> Result<ToolOutput> {
        let number = Prop::number_of(&args.name)
            .ok_or_else(|| Error::InvalidArgument(format!("unknown property {:?}", args.name)))?;
        if Prop::read_only_of(number) == Some(true) {
            return Err(Error::InvalidArgument(format!(
                "{} is read-only",
                args.name
            )));
        }
        let mut wrapper = serde_json::Map::new();
        wrapper.insert(args.name.clone(), args.value);
        let property: proto::Property = serde_json::from_value(serde_json::Value::Object(wrapper))
            .map_err(|e| Error::InvalidArgument(format!("{}: {e}", args.name)))?;
        self.rpc.request(Req::SetProperty(property)).await?;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let now = self.rpc.property(&args.name).await?;
        Self::json(&Self::property_json(now)?)
    }

    async fn raw_request(&self, args: RawRequestArgs) -> Result<ToolOutput> {
        let serde_json::Value::Object(mut object) = args.request else {
            return Err(Error::InvalidArgument(
                "request must be a JSON object".to_owned(),
            ));
        };
        object.remove("id");
        let request: proto::Request = serde_json::from_value(serde_json::Value::Object(object))
            .map_err(|e| Error::InvalidArgument(format!("not a leafkvm.Request: {e}")))?;
        let req = request
            .req
            .ok_or_else(|| Error::InvalidArgument("empty request".to_owned()))?;
        let resp = self.rpc.request(req).await?;
        Self::json(&proto::Response { id: 0, resp })
    }
}
