//! Arguments of the MCP tools. Field doc comments become the JSON schema
//! descriptions the model sees.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoArgs {}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    /// Hardware-encoded JPEG: small and fast. The default.
    #[default]
    Jpeg,
    /// Lossless PNG: larger and slower; for reading small text exactly.
    Png,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScreenshotArgs {
    /// Image format, jpeg (default) or png.
    #[serde(default)]
    pub format: ImageFormat,
    /// JPEG quality 1-99; defaults to the server setting.
    pub quality: Option<u8>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetPropertyArgs {
    /// Property name such as "video_input_state". Omit to list every property.
    pub name: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PressKeysArgs {
    /// Key combinations pressed one after another, e.g. ["ctrl+alt+delete"],
    /// ["ctrl+c"], ["enter"], ["alt+f4"], ["cmd+space"], ["F2", "down", "down", "enter"].
    /// Modifiers: ctrl, shift, alt (option), altgr, meta (cmd, win, super).
    /// The last part is a key name (enter, esc, tab, backspace, delete, space,
    /// up/down/left/right, home, end, pgup, pgdn, F1-F24, KeyA, Digit1, ...)
    /// or a single character, which is mapped through the target's keyboard
    /// layout like typed text. Write a literal plus sign as "plus".
    pub keys: Vec<String>,
    /// Press the whole list this many times (default 1).
    pub repeat: Option<u32>,
    /// Pause after each combination, in milliseconds (default 50).
    pub interval_ms: Option<u32>,
    /// Target keyboard layout for character keys, e.g. "de-DE"; defaults to
    /// the device's keyboard_layout setting.
    pub layout: Option<String>,
    /// After the keys, wait this many milliseconds and return a screenshot.
    pub screenshot_after_ms: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TypeTextArgs {
    /// Text to type on the target. "\n" presses Enter, "\t" presses Tab.
    pub text: String,
    /// Target keyboard layout such as "en-US" or "de-DE"; defaults to the
    /// device's keyboard_layout setting. It must match the layout the
    /// target operating system uses.
    pub layout: Option<String>,
    /// Pause between characters in milliseconds; defaults to the server setting.
    pub delay_ms: Option<u32>,
    /// After typing, wait this many milliseconds and return a screenshot.
    pub screenshot_after_ms: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MouseAction {
    /// Move the pointer to (x, y).
    Move,
    /// Left click at (x, y).
    Click,
    /// Double left click at (x, y).
    DoubleClick,
    /// Right click at (x, y).
    RightClick,
    /// Middle click at (x, y).
    MiddleClick,
    /// Press the left button at (x, y), move to (to_x, to_y), release.
    Drag,
    /// Move to (x, y) when given, then turn the wheel.
    Scroll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ScrollDirection {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MouseArgs {
    pub action: MouseAction,
    /// X in pixels of the most recent screenshot image.
    pub x: Option<f64>,
    /// Y in pixels of the most recent screenshot image.
    pub y: Option<f64>,
    /// Drag destination X, in screenshot pixels.
    pub to_x: Option<f64>,
    /// Drag destination Y, in screenshot pixels.
    pub to_y: Option<f64>,
    /// Scroll direction (scroll only).
    pub direction: Option<ScrollDirection>,
    /// Wheel notches to scroll (default 3).
    pub amount: Option<u32>,
    /// After the action, wait this many milliseconds and return a screenshot.
    pub screenshot_after_ms: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunMacroArgs {
    /// Rhai macro source. Mutually exclusive with path.
    pub script: Option<String>,
    /// Stored macro in the device file store, e.g. "macros/login.rhai".
    pub path: Option<String>,
    /// Only compile and check the macro.
    #[serde(default)]
    pub dry_run: bool,
    /// Cancel the macro after this many milliseconds; defaults to the server setting.
    pub timeout_ms: Option<u64>,
    /// After the macro, wait this many milliseconds and return a screenshot.
    pub screenshot_after_ms: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MediaAction {
    /// Show the virtual drive state.
    Status,
    /// Mount an http(s) image URL (streamed with range requests).
    MountUrl,
    /// Mount an image from the device file store (e.g. "media/debian.iso").
    MountFile,
    /// Eject and clear the virtual drive.
    Eject,
    /// Re-insert a medium the target ejected.
    Insert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MediaMode {
    /// Read-only optical disc (default; right for ISO installers).
    Cdrom,
    /// Write-protected removable disk.
    DiskRo,
    /// Writable removable disk (file store images only).
    DiskRw,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VirtualMediaArgs {
    pub action: MediaAction,
    /// Image URL for mount_url.
    pub url: Option<String>,
    /// File store path for mount_file.
    pub path: Option<String>,
    /// Drive mode for mounting (default cdrom).
    pub mode: Option<MediaMode>,
    /// Eject even if the target holds the medium locked (risks data loss
    /// for disk_rw).
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FilesAction {
    /// List a directory ("" is the store root; media/, macros/, edid/).
    List,
    /// Upload local_path (on the machine running leafmcp) to path.
    Upload,
    /// Let the device download url to path in the background.
    FetchUrl,
    /// Show the background URL download.
    DownloadStatus,
    /// Stop the background URL download.
    CancelDownload,
    /// Delete path.
    Delete,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FilesArgs {
    pub action: FilesAction,
    /// File store path, '/'-separated, relative to the store root.
    pub path: Option<String>,
    /// Local file to upload (upload only).
    pub local_path: Option<String>,
    /// Source URL (fetch_url only).
    pub url: Option<String>,
    /// Replace an existing file.
    #[serde(default)]
    pub overwrite: bool,
    /// Delete directories with their contents.
    #[serde(default)]
    pub recursive: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WakeOnLanArgs {
    /// MAC address such as "aa:bb:cc:dd:ee:ff".
    pub mac: Option<String>,
    /// Name of a device saved in the wake_on_lan_devices property.
    pub name: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetPropertyArgs {
    /// Property name, e.g. "jiggler".
    pub name: String,
    /// The whole new value in ProtoJSON (snake_case fields), as get_property returns it.
    pub value: serde_json::Value,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RebootMode {
    #[default]
    Normal,
    /// Rockusb bootloader mode.
    Loader,
    /// Bootloader recovery menu.
    Menu,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RebootArgs {
    #[serde(default)]
    pub mode: RebootMode,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RawRequestArgs {
    /// A leafkvm.Request in ProtoJSON without "id", e.g. {"list_files": {"path": "media"}}.
    pub request: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeviceShellArgs {
    /// Executable on the KVM device, e.g. "/bin/sh".
    pub command: String,
    /// Arguments, e.g. ["-c", "uptime"].
    #[serde(default)]
    pub args: Vec<String>,
    /// Kill the command after this many milliseconds (default 30000).
    pub timeout_ms: Option<u64>,
}
