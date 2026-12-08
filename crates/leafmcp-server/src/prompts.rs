//! Everything the model reads: server instructions and tool descriptions.

pub const INSTRUCTIONS: &str = "\
leafmcp controls one LeafKVM device, an IP-KVM attached to a target computer: it captures the \
target's screen over HDMI and acts as the target's USB keyboard, mouse and drive.

Working loop: call `screenshot` to see the target, act with `mouse`, `press_keys` or `type_text`, \
then look again (or pass `screenshot_after_ms` to get a screenshot back from the action itself).

- Mouse coordinates are pixels of the most recent screenshot image as you received it.
- Text and character shortcuts are converted to key positions with the target's keyboard layout \
  (the device's keyboard_layout setting, shown by `device_status`). If typed characters come out \
  wrong, that setting does not match the target operating system's layout.
- `type_text` does not press Enter unless the text contains \"\\n\".
- Keystrokes reach the target as if typed on a physical keyboard: if an input method (Chinese, \
  Japanese, ...) is active in native mode, typed letters become candidates instead of text. Check \
  with a screenshot and switch the input method to English first (often Shift or win+space).
- The target may be off, asleep or showing no signal: `device_status` tells. Keyboard input often \
  wakes a sleeping target; `wake_on_lan` can power one on.
- Errors such as \"requires control access\" mean the access token's tier is too low for that tool.";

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
wait_ms(n), wait_s(n), print(msg). Key::* are physical key positions (US names). Returns print output.";

pub const VIRTUAL_MEDIA: &str = "\
Manage the virtual USB drive the device presents to the target: show its state, mount an ISO/IMG \
from an http(s) URL or from the device file store, eject it, or re-insert it.";

pub const FILES: &str = "\
Manage the device's file store (media/ for disk images, macros/ for Rhai scripts, edid/): list, \
upload a local file, let the device download a URL, check or cancel that download, delete.";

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

pub const RAW_REQUEST: &str = "\
Send any LeafKVM protocol request in ProtoJSON and return the response, for features without a \
dedicated tool. Account-, key- and reset-related requests are refused.";

pub const DEVICE_SHELL: &str = "\
Run a command on the KVM device itself (embedded Linux, as root) and return its output and exit \
code. For diagnosing the KVM, not the target computer.";
