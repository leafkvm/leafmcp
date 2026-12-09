use std::net::SocketAddr;
use std::path::PathBuf;

/// Where the device is and how to reach it.
#[derive(clap::Args, Debug, Clone)]
pub struct DeviceArgs {
    /// Device URL, e.g. https://192.168.1.50 (https:// is assumed without a scheme).
    #[arg(long, env = "LEAFKVM_URL")]
    pub url: String,

    /// Credential cache file [default: <config dir>/leafmcp/credentials.json].
    #[arg(long, env = "LEAFMCP_CREDENTIALS")]
    pub credentials_file: Option<PathBuf>,

    /// Accept any TLS certificate. Without it the certificate pinned at
    /// login is required.
    #[arg(long, env = "LEAFMCP_INSECURE")]
    pub insecure: bool,

    /// Verify the device certificate against this PEM CA bundle instead of
    /// the pinned fingerprint.
    #[arg(long, env = "LEAFMCP_CA_CERT")]
    pub ca_cert: Option<PathBuf>,

    /// TCP + TLS + WebSocket handshake timeout, in seconds.
    #[arg(long, default_value_t = 10)]
    pub connect_timeout_secs: u64,

    /// Timeout of one protocol request, in seconds.
    #[arg(long, default_value_t = 30)]
    pub request_timeout_secs: u64,
}

/// A device plus the access token to use with it.
#[derive(clap::Args, Debug, Clone)]
pub struct AccessArgs {
    #[command(flatten)]
    pub device: DeviceArgs,

    /// Access token; overrides the credential cache.
    #[arg(long, env = "LEAFKVM_TOKEN", hide_env_values = true)]
    pub token: Option<String>,
}

#[derive(clap::Args, Debug, Clone)]
pub struct LoginArgs {
    #[command(flatten)]
    pub device: DeviceArgs,

    /// Label the device stores with the token [default: leafmcp@<hostname>].
    #[arg(long)]
    pub name: Option<String>,

    /// Password of a privilege tier. Without it (and without a TTY prompt)
    /// the request waits for approval on the device screen.
    #[arg(long, env = "LEAFKVM_PASSWORD", hide_env_values = true)]
    pub password: Option<String>,

    /// Print the token instead of saving it to the credential cache.
    #[arg(long)]
    pub print: bool,

    /// How long to wait for the on-screen approval, in seconds.
    #[arg(long, default_value_t = 200)]
    pub approval_timeout_secs: u64,
}

/// Limits of the device's Rhai macro sandbox, which input tools must stay
/// within when they generate scripts.
#[derive(clap::Args, Debug, Clone)]
pub struct MacroLimits {
    /// Maximum bytes of one Rhai string literal.
    #[arg(long, default_value_t = 4096, hide = true)]
    pub rhai_string_bytes: usize,

    /// Maximum bytes of one macro's source.
    #[arg(long, default_value_t = 16 * 1024, hide = true)]
    pub macro_source_bytes: usize,

    /// Maximum items of one Rhai array.
    #[arg(long, default_value_t = 256, hide = true)]
    pub rhai_array_len: usize,
}

/// Groups of MCP tools; `serve --tools` picks the ones a session gets.
#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ToolGroup {
    /// Operate the target computer: screen, keyboard, mouse, macros,
    /// virtual media, Wake-on-LAN, USB reconnect.
    Target,
    /// The device's file store: read, download, upload, rename, delete,
    /// create disk images.
    Files,
    /// Device settings: properties, wired and Wi-Fi network, time zones.
    Settings,
    /// The KVM device itself: reboot, firmware update, Tailscale,
    /// RustDesk, its own screen.
    Maintenance,
    /// Root shell and raw protocol access on the device, factory reset,
    /// passwords, TLS certificate, token and device-key operations.
    Dangerous,
    /// Every group.
    All,
}

impl ToolGroup {
    /// The name `--tools` takes.
    pub fn name(self) -> &'static str {
        match self {
            Self::Target => "target",
            Self::Files => "files",
            Self::Settings => "settings",
            Self::Maintenance => "maintenance",
            Self::Dangerous => "dangerous",
            Self::All => "all",
        }
    }
}

#[derive(clap::Args, Debug, Clone)]
pub struct ServeArgs {
    #[command(flatten)]
    pub access: AccessArgs,

    /// Serve MCP over streamable HTTP at http://<addr>/mcp instead of stdio.
    #[arg(long, env = "LEAFMCP_LISTEN")]
    pub listen: Option<SocketAddr>,

    /// Host header values the HTTP server accepts (repeatable); defaults to
    /// loopback names only, which guards against DNS rebinding. Add the
    /// address clients use when serving on a LAN.
    #[arg(long)]
    pub allowed_host: Vec<String>,

    /// Longest edge of screenshots handed to the model, in pixels. Larger
    /// captures are scaled down; mouse coordinates use the scaled image.
    #[arg(long, default_value_t = 1280)]
    pub max_image_edge: u32,

    /// JPEG quality of screenshots (1-99).
    #[arg(long, default_value_t = 80)]
    pub jpeg_quality: u8,

    /// Default pause between typed characters, in milliseconds.
    #[arg(long, default_value_t = 10)]
    pub type_delay_ms: u32,

    /// Key press and release duration used by typing and shortcuts, in milliseconds.
    #[arg(long, default_value_t = 20)]
    pub tap_ms: u32,

    /// Default limit for one macro run, in seconds.
    #[arg(long, default_value_t = 120)]
    pub macro_timeout_secs: u64,

    /// Tool groups to expose, comma-separated. The device still checks
    /// every request against the access token's tier.
    #[arg(
        long,
        value_enum,
        value_delimiter = ',',
        default_value = "target",
        env = "LEAFMCP_TOOLS"
    )]
    pub tools: Vec<ToolGroup>,

    /// Largest device_shell output kept, in bytes.
    #[arg(long, default_value_t = 256 * 1024)]
    pub shell_output_bytes: usize,

    /// Largest file the `files` read action returns as text, in bytes.
    #[arg(long, default_value_t = 256 * 1024)]
    pub file_read_bytes: u64,

    /// Chunk size of file uploads, in bytes.
    #[arg(long, default_value_t = 4 * 1024 * 1024)]
    pub upload_chunk_bytes: usize,

    #[command(flatten)]
    pub limits: MacroLimits,
}

/// Run one tool without an MCP client, for scripting and debugging. Each
/// run is a fresh process: mouse coordinates are in pixels of the
/// captured frame unless `screenshot` ran in the same process.
#[derive(clap::Args, Debug, Clone)]
pub struct ToolArgs {
    #[command(flatten)]
    pub serve: ServeArgs,

    /// Tool name, e.g. screenshot.
    pub tool: String,

    /// Tool arguments as a JSON object.
    #[arg(long, default_value = "{}")]
    pub args: String,

    /// Write returned images here (numbered when there are several).
    #[arg(long)]
    pub image_out: Option<PathBuf>,
}
