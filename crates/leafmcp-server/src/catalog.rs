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
    GetProperty(GetPropertyArgs),
    PressKeys(PressKeysArgs),
    TypeText(TypeTextArgs),
    Mouse(MouseArgs),
    RunMacro(RunMacroArgs),
    VirtualMedia(VirtualMediaArgs),
    Files(FilesArgs),
    WakeOnLan(WakeOnLanArgs),
    ReconnectUsb(NoArgs),
    SetProperty(SetPropertyArgs),
    RebootKvm(RebootArgs),
    RawRequest(RawRequestArgs),
    DeviceShell(DeviceShellArgs),
}

/// Which command-line switch exposes a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Always,
    Admin,
    DeviceShell,
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Arc<JsonObject>,
    pub read_only: bool,
    pub destructive: bool,
    pub gate: Gate,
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
            Self::GetProperty(_) => "get_property",
            Self::PressKeys(_) => "press_keys",
            Self::TypeText(_) => "type_text",
            Self::Mouse(_) => "mouse",
            Self::RunMacro(_) => "run_macro",
            Self::VirtualMedia(_) => "virtual_media",
            Self::Files(_) => "files",
            Self::WakeOnLan(_) => "wake_on_lan",
            Self::ReconnectUsb(_) => "reconnect_usb",
            Self::SetProperty(_) => "set_property",
            Self::RebootKvm(_) => "reboot_kvm",
            Self::RawRequest(_) => "raw_request",
            Self::DeviceShell(_) => "device_shell",
        }
    }
}

impl ToolSpec {
    /// Every tool, in the order clients list them.
    pub fn catalog() -> Vec<ToolSpec> {
        let spec = |name, description, schema, read_only, destructive, gate| ToolSpec {
            name,
            description,
            schema,
            read_only,
            destructive,
            gate,
        };
        vec![
            spec(
                "screenshot",
                prompts::SCREENSHOT,
                schema_for_type::<ScreenshotArgs>(),
                true,
                false,
                Gate::Always,
            ),
            spec(
                "device_status",
                prompts::DEVICE_STATUS,
                schema_for_type::<NoArgs>(),
                true,
                false,
                Gate::Always,
            ),
            spec(
                "get_property",
                prompts::GET_PROPERTY,
                schema_for_type::<GetPropertyArgs>(),
                true,
                false,
                Gate::Always,
            ),
            spec(
                "press_keys",
                prompts::PRESS_KEYS,
                schema_for_type::<PressKeysArgs>(),
                false,
                false,
                Gate::Always,
            ),
            spec(
                "type_text",
                prompts::TYPE_TEXT,
                schema_for_type::<TypeTextArgs>(),
                false,
                false,
                Gate::Always,
            ),
            spec(
                "mouse",
                prompts::MOUSE,
                schema_for_type::<MouseArgs>(),
                false,
                false,
                Gate::Always,
            ),
            spec(
                "run_macro",
                prompts::RUN_MACRO,
                schema_for_type::<RunMacroArgs>(),
                false,
                false,
                Gate::Always,
            ),
            spec(
                "virtual_media",
                prompts::VIRTUAL_MEDIA,
                schema_for_type::<VirtualMediaArgs>(),
                false,
                true,
                Gate::Always,
            ),
            spec(
                "files",
                prompts::FILES,
                schema_for_type::<FilesArgs>(),
                false,
                true,
                Gate::Always,
            ),
            spec(
                "wake_on_lan",
                prompts::WAKE_ON_LAN,
                schema_for_type::<WakeOnLanArgs>(),
                false,
                false,
                Gate::Always,
            ),
            spec(
                "reconnect_usb",
                prompts::RECONNECT_USB,
                schema_for_type::<NoArgs>(),
                false,
                false,
                Gate::Always,
            ),
            spec(
                "set_property",
                prompts::SET_PROPERTY,
                schema_for_type::<SetPropertyArgs>(),
                false,
                true,
                Gate::Admin,
            ),
            spec(
                "reboot_kvm",
                prompts::REBOOT_KVM,
                schema_for_type::<RebootArgs>(),
                false,
                true,
                Gate::Admin,
            ),
            spec(
                "raw_request",
                prompts::RAW_REQUEST,
                schema_for_type::<RawRequestArgs>(),
                false,
                true,
                Gate::Admin,
            ),
            spec(
                "device_shell",
                prompts::DEVICE_SHELL,
                schema_for_type::<DeviceShellArgs>(),
                false,
                true,
                Gate::DeviceShell,
            ),
        ]
    }

    pub fn enabled(&self, args: &ServeArgs) -> bool {
        match self.gate {
            Gate::Always => true,
            Gate::Admin => args.allow_admin,
            Gate::DeviceShell => args.allow_device_shell,
        }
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
