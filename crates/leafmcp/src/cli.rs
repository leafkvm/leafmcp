use std::io::IsTerminal as _;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use color_eyre::eyre::{self, WrapErr as _, eyre};
use leafmcp_client::proto::{self, request::Req};
use leafmcp_client::{
    CertCheck, CredentialStore, DeviceAddress, DeviceHttp, RpcClient, TlsSetup, WsConnector,
};
use leafmcp_server::{LeafMcp, LeafMcpServer, ProgressSink, ToolCall};
use leafmcp_types::{AccessArgs, Credential, LoginArgs, ServeArgs, ToolArgs};
use tokio_util::sync::CancellationToken;

/// MCP server for LeafKVM devices.
#[derive(clap::Parser, Debug)]
#[command(version, about)]
pub struct ProgramCommand {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(clap::Subcommand, Debug)]
pub enum Command {
    /// Get an access token from the device (password or on-screen approval)
    /// and store it with the device's certificate fingerprint.
    Login(LoginArgs),
    /// Revoke the stored token on the device and forget it.
    Logout(AccessArgs),
    /// Run the MCP server (stdio, or HTTP with --listen).
    Serve(ServeArgs),
    /// Print the device status.
    Status(ServeArgs),
    /// Call one tool and print its result.
    Tool(ToolArgs),
}

impl ProgramCommand {
    pub async fn run(self) -> eyre::Result<()> {
        match self.command {
            Command::Login(args) => Self::login(args).await,
            Command::Logout(args) => Self::logout(args).await,
            Command::Serve(args) => {
                let listen = args.listen;
                let core = Arc::new(LeafMcp::new(args)?);
                match listen {
                    Some(addr) => LeafMcpServer::serve_http(core, addr).await?,
                    None => LeafMcpServer::new(core).serve_stdio().await?,
                }
                Ok(())
            }
            Command::Status(args) => {
                Self::tool(ToolArgs {
                    serve: args,
                    tool: "device_status".to_owned(),
                    args: "{}".to_owned(),
                    image_out: None,
                })
                .await
            }
            Command::Tool(args) => Self::tool(args).await,
        }
    }

    async fn login(args: LoginArgs) -> eyre::Result<()> {
        let mut store = CredentialStore::open(args.device.credentials_file.clone())?;
        let address = DeviceAddress::parse(&args.device.url)?;
        // Trust on first use: the fingerprint seen now is pinned for later.
        let check = match (&args.device.ca_cert, args.device.insecure) {
            (Some(ca), false) => CertCheck::CaBundle(ca.clone()),
            _ => CertCheck::AcceptAny,
        };
        let tls = TlsSetup::new(check)?;
        let http = DeviceHttp::new(
            address.clone(),
            &tls,
            Duration::from_secs(args.device.connect_timeout_secs),
        )?;
        let status = http
            .status()
            .await
            .wrap_err_with(|| format!("{} is not reachable as a LeafKVM device", address.origin))?;
        let name = args.name.clone().unwrap_or_else(|| {
            let host = std::env::var("HOSTNAME")
                .or_else(|_| std::env::var("COMPUTERNAME"))
                .ok()
                .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
                .map(|h| h.trim().to_owned())
                .filter(|h| !h.is_empty())
                .unwrap_or_else(|| "unknown".to_owned());
            format!("leafmcp@{host}")
        });

        let password = match args.password.clone() {
            Some(password) => Some(password),
            None if status.password_auth && std::io::stdin().is_terminal() => {
                let prompt = if status.manual_auth {
                    "Device password (empty: approve on the device screen): "
                } else {
                    "Device password: "
                };
                Some(rpassword::prompt_password(prompt).wrap_err("reading the password")?)
            }
            None => None,
        }
        .filter(|p| !p.is_empty());

        let grant = match password {
            Some(password) => http.login_password(&password, &name).await?,
            None if status.manual_auth => {
                eprintln!(
                    "Approve the access request from \"{name}\" on the device screen (waiting up to {}s)...",
                    args.approval_timeout_secs
                );
                http.login_manual(&name, Duration::from_secs(args.approval_timeout_secs))
                    .await
                    .map_err(|e| match e {
                        leafmcp_types::Error::Timeout(_) => eyre!(
                            "nobody approved the request on the device screen within {}s",
                            args.approval_timeout_secs
                        ),
                        other => other.into(),
                    })?
            }
            None if status.password_auth => {
                return Err(eyre!(
                    "the device needs a password: pass --password or set LEAFKVM_PASSWORD"
                ));
            }
            None => {
                return Err(eyre!(
                    "the device has no password and no screen to approve on; set a password on the device first"
                ));
            }
        };

        let fingerprint = tls
            .seen
            .lock()
            .ok()
            .and_then(|seen| *seen)
            .filter(|_| address.tls)
            .map(|digest| {
                digest
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            });
        if let Some(fingerprint) = &fingerprint {
            eprintln!("Device certificate SHA-256: {fingerprint}");
        }
        if args.print {
            println!("{}", grant.token);
            return Ok(());
        }
        store.entries.insert(
            address.origin.clone(),
            Credential {
                token: grant.token,
                tier: grant.tier.clone(),
                name,
                cert_sha256: fingerprint,
            },
        );
        store.save()?;
        println!(
            "Logged in to {} with {} access; token saved to {}",
            address.origin,
            grant.tier,
            store.path.display()
        );
        Ok(())
    }

    async fn logout(args: AccessArgs) -> eyre::Result<()> {
        let mut store = CredentialStore::open(args.device.credentials_file.clone())?;
        let access = store.access(&args)?;
        let rpc = RpcClient::new(
            WsConnector {
                address: access.address.clone(),
                token: access.token.clone(),
                tls: access.tls.config.clone(),
                connect_timeout: Duration::from_secs(args.device.connect_timeout_secs),
                max_message_bytes: 16 << 20,
            },
            Duration::from_secs(args.device.request_timeout_secs),
        );
        match rpc.request(Req::Logout(proto::LogoutRequest {})).await {
            Ok(_) => println!("Token revoked on {}", access.address.origin),
            Err(e) => {
                eprintln!("Could not revoke the token on the device ({e}); forgetting it anyway")
            }
        }
        if store.entries.remove(&access.address.origin).is_some() {
            store.save()?;
        }
        Ok(())
    }

    async fn tool(args: ToolArgs) -> eyre::Result<()> {
        let arguments: serde_json::Value =
            serde_json::from_str(&args.args).wrap_err("--args is not valid JSON")?;
        let serde_json::Value::Object(arguments) = arguments else {
            return Err(eyre!("--args must be a JSON object"));
        };
        let call = ToolCall::parse(&args.tool, Some(arguments))?;
        let core = LeafMcp::new(args.serve)?;
        let output = core
            .call(call, &CancellationToken::new(), &ProgressSink::Log)
            .await;
        let mut images = 0usize;
        for block in &output.content {
            if let Some(text) = block.as_text() {
                println!("{}", text.text);
            } else if let Some(image) = block.as_image() {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(&image.data)
                    .wrap_err("tool returned bad base64")?;
                match &args.image_out {
                    Some(path) => {
                        let path = if images == 0 {
                            path.clone()
                        } else {
                            path.with_file_name(format!(
                                "{}-{images}.{}",
                                path.file_stem().and_then(|s| s.to_str()).unwrap_or("image"),
                                path.extension().and_then(|s| s.to_str()).unwrap_or("img")
                            ))
                        };
                        std::fs::write(&path, &bytes)
                            .wrap_err_with(|| format!("writing {}", path.display()))?;
                        println!(
                            "[image {} {} bytes -> {}]",
                            image.mime_type,
                            bytes.len(),
                            path.display()
                        );
                    }
                    None => println!("[image {} {} bytes]", image.mime_type, bytes.len()),
                }
                images += 1;
            }
        }
        if output.is_error {
            return Err(eyre!("{} reported an error", args.tool));
        }
        Ok(())
    }
}
