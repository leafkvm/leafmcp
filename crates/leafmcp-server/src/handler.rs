use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use leafmcp_client::proto::property::Prop;
use leafmcp_types::{Error, Result, ScreenshotArgs};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListResourcesResult,
    ListToolsResult, PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse,
    ReadResourceResult, Resource, ResourceContents, ResourceUpdatedNotificationParam,
    ServerCapabilities, ServerConfig, SubscribeRequestParams, UnsubscribeRequestParams,
};
use rmcp::service::{Peer, RequestContext};
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler, ServiceExt as _};
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::catalog::{ToolCall, ToolSpec};
use crate::{LeafMcp, ProgressSink};

const SCREENSHOT_URI: &str = "leafkvm://screenshot";
const STATUS_URI: &str = "leafkvm://status";
const PROPERTY_URI_PREFIX: &str = "leafkvm://property/";

/// One MCP session: a handle on the shared [`LeafMcp`] plus the session's
/// resource subscriptions.
#[derive(Clone)]
pub struct LeafMcpServer {
    pub core: Arc<LeafMcp>,
    subscriptions: Arc<Mutex<BTreeSet<String>>>,
    /// Whether this session's subscription forwarder runs.
    forwarding: Arc<AtomicBool>,
}

impl LeafMcpServer {
    pub fn new(core: Arc<LeafMcp>) -> Self {
        Self {
            core,
            subscriptions: Arc::new(Mutex::new(BTreeSet::new())),
            forwarding: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Serves one session over stdin/stdout until the client goes away.
    pub async fn serve_stdio(self) -> Result<()> {
        let running = self
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| Error::Other(format!("MCP initialization failed: {e}")))?;
        running
            .waiting()
            .await
            .map_err(|e| Error::Other(format!("MCP session ended abnormally: {e}")))?;
        Ok(())
    }

    /// Serves streamable HTTP at `/mcp` on `listen` until Ctrl-C.
    pub async fn serve_http(core: Arc<LeafMcp>, listen: std::net::SocketAddr) -> Result<()> {
        use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
        use rmcp::transport::streamable_http_server::{
            StreamableHttpServerConfig, StreamableHttpService,
        };
        let shutdown = CancellationToken::new();
        let mut config =
            StreamableHttpServerConfig::default().with_cancellation_token(shutdown.child_token());
        if !core.args.allowed_host.is_empty() {
            config = config.with_allowed_hosts(core.args.allowed_host.clone());
        }
        let service = StreamableHttpService::new(
            move || Ok(LeafMcpServer::new(core.clone())),
            Arc::new(LocalSessionManager::default()),
            config,
        );
        let router = axum::Router::new().nest_service("/mcp", service);
        let listener = tokio::net::TcpListener::bind(listen)
            .await
            .map_err(|source| Error::Io {
                context: format!("binding {listen}"),
                source,
            })?;
        tracing::info!("serving MCP at http://{listen}/mcp");
        axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = tokio::signal::ctrl_c().await;
                shutdown.cancel();
            })
            .await
            .map_err(|source| Error::Io {
                context: "HTTP server".to_owned(),
                source,
            })
    }

    /// Forwards property changes of subscribed resources to `peer`, until
    /// a notification fails because the session is gone.
    fn forward_updates(&self, peer: Peer<RoleServer>) {
        let mut changes = self.core.rpc.property_changes.subscribe();
        let subscriptions = self.subscriptions.clone();
        let forwarding = self.forwarding.clone();
        tokio::spawn(async move {
            'session: loop {
                let number = match changes.recv().await {
                    Ok(number) => number,
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => break,
                };
                let Some(name) = Prop::name_of(number) else {
                    continue;
                };
                let uri = format!("{PROPERTY_URI_PREFIX}{name}");
                let mut updated = Vec::new();
                if let Ok(subscribed) = subscriptions.lock() {
                    for candidate in [uri.as_str(), STATUS_URI] {
                        if subscribed.contains(candidate) {
                            updated.push(candidate.to_owned());
                        }
                    }
                }
                for uri in updated {
                    if let Err(e) = peer
                        .notify_resource_updated(ResourceUpdatedNotificationParam::new(uri))
                        .await
                    {
                        tracing::debug!("resource update notification failed: {e}");
                        break 'session;
                    }
                }
            }
            forwarding.store(false, Ordering::SeqCst);
        });
    }

    async fn read(&self, uri: &str) -> Result<ResourceContents> {
        if uri == SCREENSHOT_URI {
            let capture = self.core.capture(&ScreenshotArgs::default()).await?;
            return Ok(ResourceContents::BlobResourceContents {
                uri: uri.to_owned(),
                mime_type: Some(capture.mime.to_owned()),
                blob: base64::engine::general_purpose::STANDARD.encode(&capture.bytes),
                meta: None,
            });
        }
        let text = if uri == STATUS_URI {
            self.core
                .call(
                    ToolCall::DeviceStatus(Default::default()),
                    &CancellationToken::new(),
                    &ProgressSink::Silent,
                )
                .await
        } else if let Some(name) = uri.strip_prefix(PROPERTY_URI_PREFIX) {
            // `call` refuses get_property unless its group is exposed.
            let call = ToolCall::GetProperty(leafmcp_types::GetPropertyArgs {
                name: Some(name.to_owned()),
            });
            self.core
                .call(call, &CancellationToken::new(), &ProgressSink::Silent)
                .await
        } else {
            return Err(Error::InvalidArgument(format!("unknown resource {uri}")));
        };
        let body = text
            .content
            .iter()
            .filter_map(|block| block.as_text().map(|t| t.text.clone()))
            .collect::<Vec<_>>()
            .join("\n");
        if text.is_error {
            return Err(Error::Other(format!("reading {uri} failed: {body}")));
        }
        Ok(ResourceContents::TextResourceContents {
            uri: uri.to_owned(),
            mime_type: Some("application/json".to_owned()),
            text: body,
            meta: None,
        })
    }
}

impl ServerHandler for LeafMcpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_resources_subscribe()
                .build(),
        )
        .with_server_info(Implementation::new("leafmcp", env!("CARGO_PKG_VERSION")))
        .with_instructions(ToolSpec::instructions(&self.core.args))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(
            ToolSpec::catalog()
                .iter()
                .filter(|spec| spec.enabled(&self.core.args))
                .map(ToolSpec::tool)
                .collect(),
        ))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let call = ToolCall::parse(&request.name, request.arguments)
            .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
        let (progress, forwarder) = match context.meta.get_progress_token() {
            Some(token) => {
                let (sink, forwarder) = ProgressSink::mcp(context.peer.clone(), token);
                (sink, Some(forwarder))
            }
            None => (ProgressSink::Silent, None),
        };
        let output = self.core.call(call, &context.ct, &progress).await;
        drop(progress);
        if let Some(forwarder) = forwarder {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), forwarder).await;
        }
        let result = if output.is_error {
            CallToolResult::error(output.content)
        } else {
            CallToolResult::success(output.content)
        };
        Ok(CallToolResponse::Complete(result))
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        let mut resources = vec![
            Resource::new(SCREENSHOT_URI, "screenshot")
                .with_description("The target's screen, captured on read")
                .with_mime_type("image/jpeg"),
            Resource::new(STATUS_URI, "status")
                .with_description("Summary of the device and the target (device_status)")
                .with_mime_type("application/json"),
        ];
        // Property resources are get_property in another form.
        let properties = ToolSpec::catalog()
            .iter()
            .any(|spec| spec.name == "get_property" && spec.enabled(&self.core.args));
        resources.extend(
            (1..=u32::from(u8::MAX))
                .filter(|_| properties)
                .filter_map(Prop::name_of)
                .map(|name| {
                    Resource::new(format!("{PROPERTY_URI_PREFIX}{name}"), name)
                        .with_description(format!("Device property {name} (ProtoJSON)"))
                        .with_mime_type("application/json")
                }),
        );
        Ok(ListResourcesResult::with_all_items(resources))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        let contents = self
            .read(&request.uri)
            .await
            .map_err(|e| McpError::resource_not_found(e.to_string(), None))?;
        Ok(ReadResourceResponse::Complete(ReadResourceResult::new(
            vec![contents],
        )))
    }

    async fn subscribe(
        &self,
        request: SubscribeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<(), McpError> {
        self.subscriptions
            .lock()
            .map_err(|_| McpError::internal_error("subscription table poisoned", None))?
            .insert(request.uri);
        if !self.forwarding.swap(true, Ordering::SeqCst) {
            self.forward_updates(context.peer.clone());
        }
        Ok(())
    }

    async fn unsubscribe(
        &self,
        request: UnsubscribeRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<(), McpError> {
        if let Ok(mut subscribed) = self.subscriptions.lock() {
            subscribed.remove(&request.uri);
        }
        Ok(())
    }
}
