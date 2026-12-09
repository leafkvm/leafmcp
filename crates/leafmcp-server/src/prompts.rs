//! Everything the model reads: server instructions and tool descriptions.

pub const INSTRUCTIONS: &str = "\
leafmcp controls one LeafKVM device, an IP-KVM attached to a target computer: it captures the \
target's screen over HDMI and acts as the target's USB keyboard, mouse and drive.

Working loop: call `screenshot` to see the target, act with `mouse`, `press_keys` or `type_text`, \
then look again (or pass `screenshot_after_ms` to get a screenshot back from the action itself).

- Mouse coordinates are pixels of the most recent screenshot image as you received it.
- Text and character shortcuts are converted to key positions with the target's keyboard layout \
  (the device's keyboard_layout setting, shown by `device_status`). A layout id names the target \
  OS too, since AltGr/Option keys and dead keys differ: \"de-DE-win\" (also plain \"de-DE\"), \
  \"de-DE-linux\", \"de-DE-mac\". If typed characters come out wrong, the setting does not match \
  the target operating system or its layout.
- `type_text` does not press Enter unless the text contains \"\\n\".
- Keystrokes reach the target as if typed on a physical keyboard: if an input method (Chinese, \
  Japanese, ...) is active in native mode, typed letters become candidates instead of text. Check \
  with a screenshot and switch the input method to English first (often Shift or win+space).
- The target may be off, asleep or showing no signal: `device_status` tells. Keyboard input often \
  wakes a sleeping target; `wake_on_lan` can power one on.
- Errors such as \"requires full access, this token is control\" mean the device refused the \
  request because the access token's tier is too low. Tell the user; they can log in again with a \
  higher tier (`leafmcp login`).";

/// Follows the list of tool groups in the server instructions.
pub const GROUPS: &str = "\
Tools come in groups, and whoever runs leafmcp chooses which groups a session gets (`--tools`). \
Only the tools of the exposed groups exist in this session. When a task needs a capability of a \
group that is not exposed, do not work around it: tell the user that leafmcp must be restarted \
with that group added to `--tools` (e.g. `--tools target,files`, or `--tools all`) in the MCP \
server configuration.";

pub const GROUP_TARGET: &str = "operate the target computer: screen, keyboard, mouse, macros, \
virtual USB drive, Wake-on-LAN, USB reconnect";
pub const GROUP_FILES: &str = "the device's file store: list, read, download, upload, rename, \
delete, create blank disk images";
pub const GROUP_SETTINGS: &str = "device settings: read and change properties, wired and Wi-Fi \
network, time zones";
pub const GROUP_MAINTENANCE: &str = "the KVM device itself: reboot, firmware update, Tailscale, \
RustDesk, a screenshot of its own touchscreen";
pub const GROUP_DANGEROUS: &str = "root shell and raw protocol access on the device, factory \
reset, passwords, TLS certificate, token and device-key operations";

pub const SCREENSHOT: &str = "\
Capture the target computer's screen as an image. Coordinates for the mouse tool refer to this \
image (as returned, possibly scaled down). Fails with the capture state when there is no video signal.";

pub const DEVICE_STATUS: &str = "\
Summarize the KVM device and the target: video signal and resolution, USB state (whether the target \
enumerated the keyboard/mouse), keyboard layout and LEDs, virtual media, firmware version and the \
access tier of this token.";

pub const GET_PROPERTY: &str = "\
Read one device property in ProtoJSON, e.g. video_input_state, usb_config, jiggler, system_metrics, \
network_config. Without a name, list all properties with their tier, read_only and lazy flags.";

pub const PRESS_KEYS: &str = "\
Press key combinations on the target, one after another: shortcuts (ctrl+c, alt+tab, cmd+space), \
navigation (enter, esc, tab, arrows, F-keys) and chords like ctrl+alt+delete. A single-character key \
is located through the target's keyboard layout, so \"ctrl+z\" is the key that types z on the target.";

pub const TYPE_TEXT: &str = "\
Type text on the target as keystrokes, through the target's keyboard layout. Fails before typing \
anything if a character cannot be typed in that layout. Newlines press Enter.";

pub const MOUSE: &str = "\
Move, click, double-click, right/middle-click, drag or scroll the target's mouse at pixel positions \
of the most recent screenshot. Needs the absolute mouse enabled on the device (the default).";

pub const RUN_MACRO: &str = "\
Run a Rhai macro on the device for precise input sequences. API: keyboard::tap/press/release([Key::A, \
Key::LEFT_CTRL, ...]), keyboard::release_all(), keyboard::set_tap_speed(down_ms, up_ms), \
keyboard::type(text), keyboard::shortcut(\"ctrl+s\"), keyboard::set_layout(\"de-DE\"), \
keyboard::set_type_delay(ms), mouse::move_to(x, y) with 0..32767 spanning the frame, \
mouse::move_by(dx, dy), mouse::click/press/release(Mouse::LEFT|RIGHT|MIDDLE), mouse::scroll(x, y), \
wait_ms(n), wait_s(n), print(msg). Key::* are physical key positions (US names). Returns print \
output; the device passes on at most 3 prints per second and drops the rest, so collect results \
and print them once.";

pub const VIRTUAL_MEDIA: &str = "\
Manage the virtual USB drive the device presents to the target: show its state, mount an ISO/IMG \
from an http(s) URL or from the device file store, eject it, or re-insert it. Also lists or clears \
recently mounted URLs and measures which of several mirror URLs answers fastest.";

pub const MACRO_CONTROL: &str = "\
Pause, resume or cancel the macro currently playing on the device, whichever client started it.";

pub const CALIBRATE_MOUSE: &str = "\
Detect where the target's picture lies inside the captured frame (black borders around a smaller \
or differently shaped picture), so absolute mouse positions line up with it. Returns the detected \
area.";

pub const FILES: &str = "\
Manage the device's file store (media/ for disk images, macros/ for Rhai scripts, edid/): list, \
read a text file, download a file to this machine, upload a local file, let the device download a \
URL (and check or cancel that), rename, delete, create a blank disk image. Local paths are on the \
machine running leafmcp.";

pub const WAKE_ON_LAN: &str = "\
Send a Wake-on-LAN magic packet from the device to power on a computer, by MAC address or by the \
name of a saved wake_on_lan_devices entry.";

pub const RECONNECT_USB: &str = "\
Detach and reattach the device's USB gadget (about a second) so the target re-enumerates the \
keyboard, mouse and drive. Use when the target ignores input.";

pub const SET_PROPERTY: &str = "\
Change a writable device property (administration). Pass the complete new value as returned by \
get_property; read-only properties are rejected.";

pub const REBOOT_KVM: &str = "\
Reboot the KVM device itself (not the target computer). The device is unreachable for about a minute.";

pub const NETWORK: &str = "\
The device's own network: show wired and Wi-Fi state and saved networks, renew the DHCP lease, \
scan for Wi-Fi networks, connect to, disconnect from or forget one. Changing the network can cut \
off this connection to the device.";

pub const TIMEZONES: &str = "\
List the time zones the device knows, to set its timezone_config property: IANA names only, or \
full entries (countries, aliases, notes) of the zones matching filter.";

pub const FIRMWARE_UPDATE: &str = "\
Update the KVM device's firmware: check for updates, install one (or an image from the file \
store), follow its progress, cancel it. Installing does not reboot the device; the new firmware \
runs after reboot_kvm.";

pub const TAILSCALE: &str = "\
Tailscale VPN on the KVM device: status, install or cancel installing it, run a `tailscale` \
command (e.g. [\"up\"] prints a login URL) and stop it.";

pub const RUSTDESK: &str = "\
RustDesk remote access on the KVM device: status, approve or reject a pending incoming connection.";

pub const DEVICE_GUI_SCREENSHOT: &str = "\
Capture the KVM device's own touchscreen (not the target computer) as an image.";

pub const RAW_REQUEST: &str = "\
Send any LeafKVM protocol request in ProtoJSON and return the response, for features without a \
dedicated tool.";

pub const FACTORY_RESET: &str = "\
Reset the KVM device to factory settings: erases its settings, stored files and every access \
token, including the one leafmcp uses. Irreversible.";

pub const SET_PASSWORD: &str = "\
Set, change or remove (no password) the login password of a privilege tier on the device.";

pub const SET_TLS_CERTIFICATE: &str = "\
Install a custom TLS certificate and private key (PEM) for the device's HTTPS. leafmcp pins the \
certificate seen at login, so it must log in again afterwards.";

pub const LOGOUT: &str = "\
Revoke the access token this leafmcp uses. Every later call fails until the user logs in again.";

pub const SIGN_NONCE: &str = "\
Device attestation: encrypt a 32-byte nonce with the device's hardware key and return the result.";

pub const SET_VIDEO_SOCKET: &str = "\
Send the device's raw video preview to a UNIX socket on the device, or stop it. A debugging aid.";

pub const DECIDE_LOGIN: &str = "\
Approve or reject a pending on-screen login request. The device accepts this only from its own \
screen, so remote calls are refused.";

pub const DEVICE_SHELL: &str = "\
Run a command on the KVM device itself (embedded Linux, as root) and return its output and exit \
code. For diagnosing the KVM, not the target computer.";
