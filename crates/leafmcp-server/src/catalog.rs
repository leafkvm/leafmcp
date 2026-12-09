use std::sync::Arc;

use leafmcp_types::*;
use rmcp::handler::server::common::schema_for_type;
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use serde::Deserialize;

use crate::prompts;

/// A tool call, decoded from its name and JSON arguments.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "name", content = "arguments", rename_all = "snake_case")]
pub enum ToolCall {
    Screenshot(ScreenshotArgs),
    DeviceStatus(NoArgs),
    PressKeys(PressKeysArgs),
    TypeText(TypeTextArgs),
    Mouse(MouseArgs),
    RunMacro(RunMacroArgs),
    MacroControl(MacroControlArgs),
    VirtualMedia(VirtualMediaArgs),
    WakeOnLan(WakeOnLanArgs),
    ReconnectUsb(NoArgs),
    CalibrateMouse(NoArgs),
    Files(FilesArgs),
    GetProperty(GetPropertyArgs),
    SetProperty(SetPropertyArgs),
    Network(NetworkArgs),
    Timezones(TimezonesArgs),
    RebootKvm(RebootArgs),
    FirmwareUpdate(FirmwareArgs),
    Tailscale(TailscaleArgs),
    Rustdesk(RustdeskArgs),
    DeviceGuiScreenshot(NoArgs),
    DeviceShell(DeviceShellArgs),
    RawRequest(RawRequestArgs),
    FactoryReset(NoArgs),
    SetPassword(SetPasswordArgs),
    SetTlsCertificate(SetTlsCertificateArgs),
    Logout(NoArgs),
    SignNonce(SignNonceArgs),
    SetVideoSocket(SetVideoSocketArgs),
    DecideLogin(DecideLoginArgs),
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Arc<JsonObject>,
    pub read_only: bool,
    pub destructive: bool,
    pub group: ToolGroup,
}

impl ToolCall {
    /// Decodes a call; missing arguments mean `{}`.
    pub fn parse(name: &str, arguments: Option<JsonObject>) -> Result<Self> {
        #[derive(serde::Serialize)]
        struct Envelope<'a> {
            name: &'a str,
            arguments: serde_json::Value,
        }
        let envelope = Envelope {
            name,
            arguments: serde_json::Value::Object(arguments.unwrap_or_default()),
        };
        let value = serde_json::to_value(envelope)
            .map_err(|e| Error::InvalidArgument(format!("{name}: {e}")))?;
        serde_json::from_value(value).map_err(|e| {
            if ToolSpec::catalog().iter().any(|spec| spec.name == name) {
                Error::InvalidArgument(format!("{name}: {e}"))
            } else {
                Error::InvalidArgument(format!("unknown tool {name:?}"))
            }
        })
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Screenshot(_) => "screenshot",
            Self::DeviceStatus(_) => "device_status",
            Self::PressKeys(_) => "press_keys",
            Self::TypeText(_) => "type_text",
            Self::Mouse(_) => "mouse",
            Self::RunMacro(_) => "run_macro",
            Self::MacroControl(_) => "macro_control",
            Self::VirtualMedia(_) => "virtual_media",
            Self::WakeOnLan(_) => "wake_on_lan",
            Self::ReconnectUsb(_) => "reconnect_usb",
            Self::CalibrateMouse(_) => "calibrate_mouse",
            Self::Files(_) => "files",
            Self::GetProperty(_) => "get_property",
            Self::SetProperty(_) => "set_property",
            Self::Network(_) => "network",
            Self::Timezones(_) => "timezones",
            Self::RebootKvm(_) => "reboot_kvm",
            Self::FirmwareUpdate(_) => "firmware_update",
            Self::Tailscale(_) => "tailscale",
            Self::Rustdesk(_) => "rustdesk",
            Self::DeviceGuiScreenshot(_) => "device_gui_screenshot",
            Self::DeviceShell(_) => "device_shell",
            Self::RawRequest(_) => "raw_request",
            Self::FactoryReset(_) => "factory_reset",
            Self::SetPassword(_) => "set_password",
            Self::SetTlsCertificate(_) => "set_tls_certificate",
            Self::Logout(_) => "logout",
            Self::SignNonce(_) => "sign_nonce",
            Self::SetVideoSocket(_) => "set_video_socket",
            Self::DecideLogin(_) => "decide_login",
        }
    }
}

impl ToolSpec {
    /// Every tool, in the order clients list them.
    pub fn catalog() -> Vec<ToolSpec> {
        let spec = |name, description, schema, read_only, destructive, group| ToolSpec {
            name,
            description,
            schema,
            read_only,
            destructive,
            group,
        };
        vec![
            spec(
                "screenshot",
                prompts::SCREENSHOT,
                schema_for_type::<ScreenshotArgs>(),
                true,
                false,
                ToolGroup::Target,
            ),
            spec(
                "device_status",
                prompts::DEVICE_STATUS,
                schema_for_type::<NoArgs>(),
                true,
                false,
                ToolGroup::Target,
            ),
            spec(
                "press_keys",
                prompts::PRESS_KEYS,
                schema_for_type::<PressKeysArgs>(),
                false,
                false,
                ToolGroup::Target,
            ),
            spec(
                "type_text",
                prompts::TYPE_TEXT,
                schema_for_type::<TypeTextArgs>(),
                false,
                false,
                ToolGroup::Target,
            ),
            spec(
                "mouse",
                prompts::MOUSE,
                schema_for_type::<MouseArgs>(),
                false,
                false,
                ToolGroup::Target,
            ),
            spec(
                "run_macro",
                prompts::RUN_MACRO,
                schema_for_type::<RunMacroArgs>(),
                false,
                false,
                ToolGroup::Target,
            ),
            spec(
                "macro_control",
                prompts::MACRO_CONTROL,
                schema_for_type::<MacroControlArgs>(),
                false,
                false,
                ToolGroup::Target,
            ),
            spec(
                "virtual_media",
                prompts::VIRTUAL_MEDIA,
                schema_for_type::<VirtualMediaArgs>(),
                false,
                true,
                ToolGroup::Target,
            ),
            spec(
                "wake_on_lan",
                prompts::WAKE_ON_LAN,
                schema_for_type::<WakeOnLanArgs>(),
                false,
                false,
                ToolGroup::Target,
            ),
            spec(
                "reconnect_usb",
                prompts::RECONNECT_USB,
                schema_for_type::<NoArgs>(),
                false,
                false,
                ToolGroup::Target,
            ),
            spec(
                "calibrate_mouse",
                prompts::CALIBRATE_MOUSE,
                schema_for_type::<NoArgs>(),
                false,
                false,
                ToolGroup::Target,
            ),
            spec(
                "files",
                prompts::FILES,
                schema_for_type::<FilesArgs>(),
                false,
                true,
                ToolGroup::Files,
            ),
            spec(
                "get_property",
                prompts::GET_PROPERTY,
                schema_for_type::<GetPropertyArgs>(),
                true,
                false,
                ToolGroup::Settings,
            ),
            spec(
                "set_property",
                prompts::SET_PROPERTY,
                schema_for_type::<SetPropertyArgs>(),
                false,
                true,
                ToolGroup::Settings,
            ),
            spec(
                "network",
                prompts::NETWORK,
                schema_for_type::<NetworkArgs>(),
                false,
                true,
                ToolGroup::Settings,
            ),
            spec(
                "timezones",
                prompts::TIMEZONES,
                schema_for_type::<TimezonesArgs>(),
                true,
                false,
                ToolGroup::Settings,
            ),
            spec(
                "reboot_kvm",
                prompts::REBOOT_KVM,
                schema_for_type::<RebootArgs>(),
                false,
                true,
                ToolGroup::Maintenance,
            ),
            spec(
                "firmware_update",
                prompts::FIRMWARE_UPDATE,
                schema_for_type::<FirmwareArgs>(),
                false,
                true,
                ToolGroup::Maintenance,
            ),
            spec(
                "tailscale",
                prompts::TAILSCALE,
                schema_for_type::<TailscaleArgs>(),
                false,
                true,
                ToolGroup::Maintenance,
            ),
            spec(
                "rustdesk",
                prompts::RUSTDESK,
                schema_for_type::<RustdeskArgs>(),
                false,
                false,
                ToolGroup::Maintenance,
            ),
            spec(
                "device_gui_screenshot",
                prompts::DEVICE_GUI_SCREENSHOT,
                schema_for_type::<NoArgs>(),
                true,
                false,
                ToolGroup::Maintenance,
            ),
            spec(
                "device_shell",
                prompts::DEVICE_SHELL,
                schema_for_type::<DeviceShellArgs>(),
                false,
                true,
                ToolGroup::Dangerous,
            ),
            spec(
                "raw_request",
                prompts::RAW_REQUEST,
                schema_for_type::<RawRequestArgs>(),
                false,
                true,
                ToolGroup::Dangerous,
            ),
            spec(
                "factory_reset",
                prompts::FACTORY_RESET,
                schema_for_type::<NoArgs>(),
                false,
                true,
                ToolGroup::Dangerous,
            ),
            spec(
                "set_password",
                prompts::SET_PASSWORD,
                schema_for_type::<SetPasswordArgs>(),
                false,
                true,
                ToolGroup::Dangerous,
            ),
            spec(
                "set_tls_certificate",
                prompts::SET_TLS_CERTIFICATE,
                schema_for_type::<SetTlsCertificateArgs>(),
                false,
                true,
                ToolGroup::Dangerous,
            ),
            spec(
                "logout",
                prompts::LOGOUT,
                schema_for_type::<NoArgs>(),
                false,
                true,
                ToolGroup::Dangerous,
            ),
            spec(
                "sign_nonce",
                prompts::SIGN_NONCE,
                schema_for_type::<SignNonceArgs>(),
                true,
                false,
                ToolGroup::Dangerous,
            ),
            spec(
                "set_video_socket",
                prompts::SET_VIDEO_SOCKET,
                schema_for_type::<SetVideoSocketArgs>(),
                false,
                true,
                ToolGroup::Dangerous,
            ),
            spec(
                "decide_login",
                prompts::DECIDE_LOGIN,
                schema_for_type::<DecideLoginArgs>(),
                false,
                true,
                ToolGroup::Dangerous,
            ),
        ]
    }

    /// Whether `--tools` exposes this tool.
    pub fn enabled(&self, args: &ServeArgs) -> bool {
        args.tools.contains(&ToolGroup::All) || args.tools.contains(&self.group)
    }

    /// The server instructions: how to work with the device, then which
    /// tool groups this session has and which it lacks.
    pub fn instructions(args: &ServeArgs) -> String {
        let catalog = Self::catalog();
        let mut text = format!("{}\n\nTool groups:\n", prompts::INSTRUCTIONS);
        for (group, summary) in [
            (ToolGroup::Target, prompts::GROUP_TARGET),
            (ToolGroup::Files, prompts::GROUP_FILES),
            (ToolGroup::Settings, prompts::GROUP_SETTINGS),
            (ToolGroup::Maintenance, prompts::GROUP_MAINTENANCE),
            (ToolGroup::Dangerous, prompts::GROUP_DANGEROUS),
        ] {
            let tools: Vec<&str> = catalog
                .iter()
                .filter(|spec| spec.group == group)
                .map(|spec| spec.name)
                .collect();
            let exposed = catalog
                .iter()
                .any(|spec| spec.group == group && spec.enabled(args));
            text.push_str(&format!(
                "- {} ({}): {summary}. Tools: {}.\n",
                group.name(),
                if exposed { "exposed" } else { "NOT exposed" },
                tools.join(", ")
            ));
        }
        text.push('\n');
        text.push_str(prompts::GROUPS);
        text
    }

    pub fn tool(&self) -> Tool {
        let mut tool = Tool::new(self.name, self.description, self.schema.clone());
        tool.annotations = Some(
            ToolAnnotations::new()
                .read_only(self.read_only)
                .destructive(self.destructive)
                .open_world(false),
        );
        tool
    }
}
