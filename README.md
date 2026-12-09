# leafmcp

[MCP](https://modelcontextprotocol.io) server that lets an AI agent operate a computer through a [LeafKVM](https://www.crowdsupply.com/leafkvm/leafkvm): it sees the screen, types, moves the mouse and plugs in disk images, like a person at the keyboard. Works with BIOS screens, installers and machines that are not on the network.

## Download

Get the binary for your system from [Releases](https://github.com/leafkvm/leafmcp/releases/latest), for example on Linux:

```sh
curl -L -o leafmcp https://github.com/leafkvm/leafmcp/releases/latest/download/leafmcp-linux-amd64
chmod +x leafmcp
```

## Set up

1. Log in to the device once. Approve the request on the device screen, or pass `--password`:

   ```sh
   leafmcp login --url https://192.168.1.50
   ```

2. Add it to your MCP client, for example Claude Code:

   ```sh
   claude mcp add leafkvm -- leafmcp serve --url https://192.168.1.50
   ```

   Other clients run the same `leafmcp serve` command. To serve over HTTP instead of stdio, add `--listen 127.0.0.1:8080` and point the client at `http://127.0.0.1:8080/mcp`.

3. In the device's web UI (Settings > Keyboard), pick the keyboard layout and operating system of the target computer, so typed text comes out right.

## What the agent can do

By default the agent gets the tools to operate the target computer:

- **See the screen**: `screenshot`, `device_status` (video signal, USB, keyboard layout).
- **Keyboard**: `press_keys` for shortcuts and chords like Ctrl+Alt+Del; `type_text` types text through the target's keyboard layout (23 layouts, for Windows, Linux and macOS).
- **Mouse**: `mouse` moves, clicks, drags and scrolls at positions on the screenshot.
- **Macros**: `run_macro` runs a script on the device for exact, timed input; `macro_control` pauses or stops it.
- **Install media**: `virtual_media` plugs an ISO or disk image into the target as a USB drive, from a URL or from the device's storage.
- **Power and USB**: `wake_on_lan` turns a computer on; `reconnect_usb` replugs the keyboard and mouse.

More groups of tools can be added with `--tools`, for example `--tools target,files` or `--tools all`:

- `files`: read, download, upload, rename and delete files on the device; create blank disk images.
- `settings`: device settings, wired and Wi-Fi network, time zones.
- `maintenance`: reboot the KVM, update its firmware, Tailscale, RustDesk, a screenshot of its own screen.
- `dangerous`: a root shell and raw protocol access on the KVM, factory reset, passwords, TLS certificate, token and device-key operations.

The agent is told which groups it has. The device also checks every request against the access level of the login (read-only, control or full), and the agent is told when it is refused.

## Other commands

- `leafmcp status --url ...` prints the device status.
- `leafmcp tool --url ... screenshot --image-out shot.jpg` calls one tool from the shell; pass arguments with `--args '{...}'`.
- `leafmcp logout --url ...` revokes the token on the device.

`leafmcp --help` and `leafmcp <command> --help` list everything else.

## Build

Needs [protoc](https://protobuf.dev/installation/) and the [controller](https://github.com/leafkvm/controller) repository checked out next to this one:

```sh
cargo build --release
```
