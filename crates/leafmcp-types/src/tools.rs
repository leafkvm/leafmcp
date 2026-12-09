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
    /// Target keyboard layout for character keys, e.g. "de-DE" (Windows),
    /// "de-DE-linux" or "de-DE-mac"; defaults to the device's
    /// keyboard_layout setting.
    pub layout: Option<String>,
    /// After the keys, wait this many milliseconds and return a screenshot.
    pub screenshot_after_ms: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TypeTextArgs {
    /// Text to type on the target. "\n" presses Enter, "\t" presses Tab.
    pub text: String,
    /// Target keyboard layout such as "en-US" or "de-DE" (Windows), or with
    /// the target OS spelled out: "de-DE-win", "de-DE-linux", "de-DE-mac";
    /// defaults to the device's keyboard_layout setting. It must match the
    /// layout and operating system of the target.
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
pub enum MacroControlAction {
    /// Pause the playing macro.
    Pause,
    /// Resume a paused macro.
    Resume,
    /// Stop the playing macro.
    Cancel,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MacroControlArgs {
    pub action: MacroControlAction,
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
    /// List recently mounted image URLs.
    History,
    /// Clear the list of recently mounted image URLs.
    ClearHistory,
    /// Measure which of several mirror URLs of one image answers fastest (urls).
    ProbeMirrors,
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
    /// Candidate URLs for probe_mirrors (up to 16).
    #[serde(default)]
    pub urls: Vec<String>,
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
    /// Return the content of a text file at path (small files only).
    Read,
    /// Save the file at path to local_path; an interrupted download resumes
    /// when called again.
    Download,
    /// Rename or move path to `to`.
    Rename,
    /// Create a blank disk image of size_mib at path: partitioned but not
    /// formatted, for mounting as a writable USB drive (virtual_media
    /// mount_file with mode disk_rw).
    CreateDiskImage,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FilesArgs {
    pub action: FilesAction,
    /// File store path, '/'-separated, relative to the store root.
    pub path: Option<String>,
    /// File on the machine running leafmcp: the source of upload, the
    /// destination of download.
    pub local_path: Option<String>,
    /// New path (rename only).
    pub to: Option<String>,
    /// Image size in MiB (create_disk_image only; at least 2).
    pub size_mib: Option<u64>,
    /// Source URL (fetch_url only).
    pub url: Option<String>,
    /// Replace an existing file (upload, fetch_url, download, rename).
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NetworkAction {
    /// Wired and Wi-Fi configuration and state, saved Wi-Fi networks.
    Status,
    /// Renew the DHCP lease of the wired interface.
    RenewDhcp,
    /// Scan for Wi-Fi networks and return them.
    WifiScan,
    /// Connect to the Wi-Fi network ssid: password for WPA-PSK, username
    /// and password for WPA-EAP, neither for an open network.
    WifiConnect,
    /// Disconnect from ssid.
    WifiDisconnect,
    /// Forget the saved network ssid.
    WifiForget,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NetworkArgs {
    pub action: NetworkAction,
    pub ssid: Option<String>,
    pub password: Option<String>,
    pub username: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimezonesArgs {
    /// Only zones whose name, alias or country code contains this text
    /// (case-insensitive).
    pub filter: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FirmwareAction {
    /// Progress of a running update and the result of the last check.
    Status,
    /// Ask the update server for available firmware and return it.
    Check,
    /// Install update_id (from check) or the image at path in the file store.
    Start,
    /// Stop a running update.
    Cancel,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FirmwareArgs {
    pub action: FirmwareAction,
    /// Check: include versions no newer than the running one and every channel.
    #[serde(default)]
    pub show_all: bool,
    /// Start: an update id returned by check.
    pub update_id: Option<String>,
    /// Start: a firmware image in the file store.
    pub path: Option<String>,
    /// Start: write the image without switching to it on the next boot.
    #[serde(default)]
    pub no_switch_ab: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TailscaleAction {
    /// Whether Tailscale is installed and enabled, its status and install progress.
    Status,
    /// Download and install Tailscale on the device (source or url).
    Install,
    /// Stop a running install.
    CancelInstall,
    /// Run `tailscale <args>` on the device and return its output.
    Run,
    /// Stop a command started by run (pid).
    Terminate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TailscaleSource {
    /// The latest stable release from tailscale.com (default).
    Official,
    /// The latest stable release from the LeafKVM mirror.
    LeafkvmCdn,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TailscaleArgs {
    pub action: TailscaleAction,
    /// Install: where to download the latest release from.
    pub source: Option<TailscaleSource>,
    /// Install: a custom package URL instead of source.
    pub url: Option<String>,
    /// Run: arguments after `tailscale`, e.g. ["up"] or ["status"].
    #[serde(default)]
    pub args: Vec<String>,
    /// Terminate: the pid run returned.
    pub pid: Option<u32>,
    /// Run: return after this many milliseconds even if the command still
    /// runs (default 15000); it keeps running and can be stopped with
    /// terminate.
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RustdeskAction {
    /// The RustDesk service state and number of connections.
    Status,
    /// Accept the pending incoming connection conn_id.
    Approve,
    /// Refuse the pending incoming connection conn_id.
    Reject,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RustdeskArgs {
    pub action: RustdeskAction,
    pub conn_id: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccessTier {
    ReadOnly,
    Control,
    Full,
}

impl AccessTier {
    /// The tier's name in the protocol.
    pub fn name(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Control => "control",
            Self::Full => "full",
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetPasswordArgs {
    /// The privilege tier whose password changes.
    pub tier: AccessTier,
    /// The new password; omit to remove the tier's password.
    pub password: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetTlsCertificateArgs {
    /// Certificate chain in PEM.
    pub certificate: String,
    /// Private key in PEM.
    pub private_key: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SignNonceArgs {
    /// 32 bytes, base64-encoded.
    pub nonce_base64: String,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetVideoSocketArgs {
    /// UNIX socket path on the device; omit to turn the raw video feed off.
    pub path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DecideLoginArgs {
    /// The pending login request.
    pub request_id: u32,
    pub approve: bool,
    /// Tier granted on approval.
    pub tier: Option<AccessTier>,
}
