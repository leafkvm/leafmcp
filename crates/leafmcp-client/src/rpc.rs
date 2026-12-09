use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use leafkvm_common::proto::{self, client_message, request, response, server_message};
use leafmcp_types::{Error, Result};
use prost::Message as _;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_util::sync::CancellationToken;

use crate::ws::{DeviceSocket, WsConnector};

/// The persistent RPC WebSocket (`/api/ws`), reconnected on demand.
///
/// The device pushes every non-lazy property it lets this token see right
/// after connecting and broadcasts every later change, so `properties`
/// mirrors the device; events (macro progress, file changes, ...) fan out
/// through `events`. Both outlive individual connections.
pub struct RpcClient {
    pub connector: WsConnector,
    pub request_timeout: Duration,
    pub properties: Arc<RwLock<BTreeMap<u32, proto::property::Prop>>>,
    pub events: broadcast::Sender<proto::Event>,
    /// Field numbers of properties as their pushed values change.
    pub property_changes: broadcast::Sender<u32>,
    current: tokio::sync::Mutex<Option<Arc<Connection>>>,
}

/// One live socket. Requests are matched to responses by id.
pub struct Connection {
    outgoing: mpsc::Sender<Vec<u8>>,
    pending: Mutex<BTreeMap<u32, oneshot::Sender<proto::Response>>>,
    next_id: AtomicU32,
    /// Cancelled when the socket is gone; cancels macros tied to it too.
    pub closed: CancellationToken,
    /// Why the socket closed: (access problem?, message).
    close_reason: Mutex<Option<(bool, String)>>,
}

impl RpcClient {
    pub fn new(connector: WsConnector, request_timeout: Duration) -> Self {
        Self {
            connector,
            request_timeout,
            properties: Arc::new(RwLock::new(BTreeMap::new())),
            events: broadcast::channel(1024).0,
            property_changes: broadcast::channel(1024).0,
            current: tokio::sync::Mutex::new(None),
        }
    }

    /// The live connection, connecting first if there is none.
    pub async fn connection(&self) -> Result<Arc<Connection>> {
        let mut current = self.current.lock().await;
        if let Some(connection) = current.as_ref().filter(|c| !c.closed.is_cancelled()) {
            return Ok(connection.clone());
        }
        *current = None;
        let socket = self.connector.open("/api/ws").await?;
        if let Ok(mut properties) = self.properties.write() {
            properties.clear();
        }
        let connection = Connection::start(
            socket,
            self.properties.clone(),
            self.events.clone(),
            self.property_changes.clone(),
        );
        // The device sends its property burst before it reads any request,
        // so once this answer is in, the cache is complete.
        connection
            .request(
                request::Req::RequestProperty(proto::RequestProperty {
                    property: Some(proto::request_property::Property::Name(
                        "device_info".to_owned(),
                    )),
                }),
                self.request_timeout,
            )
            .await?;
        tracing::info!(origin = %self.connector.address.origin, "connected");
        *current = Some(connection.clone());
        Ok(connection)
    }

    /// Sends one request; `Ok(None)` is a success without a payload.
    pub async fn request(&self, req: request::Req) -> Result<Option<response::Resp>> {
        let connection = self.connection().await?;
        connection.request(req, self.request_timeout).await
    }

    /// The current value of a property: from the pushed cache when it is
    /// there, otherwise (lazy or not visible yet) asked for explicitly.
    pub async fn property(&self, name: &str) -> Result<proto::property::Prop> {
        let number = proto::property::Prop::number_of(name)
            .ok_or_else(|| Error::InvalidArgument(format!("unknown property {name:?}")))?;
        self.connection().await?;
        if let Some(prop) = self
            .properties
            .read()
            .ok()
            .and_then(|properties| properties.get(&number).cloned())
        {
            return Ok(prop);
        }
        let reply = self
            .request(request::Req::RequestProperty(proto::RequestProperty {
                property: Some(proto::request_property::Property::Number(number)),
            }))
            .await?;
        match reply {
            Some(response::Resp::RequestProperty(proto::Property { prop: Some(prop) })) => Ok(prop),
            _ => Err(Error::Other(format!("device returned no value for {name}"))),
        }
    }

    /// Field numbers of properties as they change from now on. Connects
    /// first: the burst of every property that opens a connection is not
    /// a change.
    pub async fn changes(&self) -> Result<broadcast::Receiver<u32>> {
        self.connection().await?;
        Ok(self.property_changes.subscribe())
    }

    /// A snapshot of the pushed properties.
    pub async fn cached_properties(&self) -> Result<BTreeMap<u32, proto::property::Prop>> {
        self.connection().await?;
        self.properties
            .read()
            .map(|properties| properties.clone())
            .map_err(|_| Error::Other("property cache poisoned".to_owned()))
    }
}

impl Connection {
    fn start(
        socket: DeviceSocket,
        properties: Arc<RwLock<BTreeMap<u32, proto::property::Prop>>>,
        events: broadcast::Sender<proto::Event>,
        changes: broadcast::Sender<u32>,
    ) -> Arc<Self> {
        let (outgoing, mut queue) = mpsc::channel::<Vec<u8>>(64);
        let connection = Arc::new(Self {
            outgoing,
            pending: Mutex::new(BTreeMap::new()),
            next_id: AtomicU32::new(1),
            closed: CancellationToken::new(),
            close_reason: Mutex::new(None),
        });
        let (mut sink, mut stream) = socket.split();

        let writer = connection.clone();
        tokio::spawn(async move {
            // Pings keep NAT and proxies from timing out an idle socket.
            let mut ping = tokio::time::interval(Duration::from_secs(20));
            ping.tick().await;
            loop {
                let message = tokio::select! {
                    _ = writer.closed.cancelled() => break,
                    frame = queue.recv() => match frame {
                        Some(frame) => Message::Binary(frame.into()),
                        None => break,
                    },
                    _ = ping.tick() => Message::Ping(Vec::new().into()),
                };
                if let Err(e) = sink.send(message).await {
                    writer.close(Error::Unavailable(format!("send failed: {e}")));
                    break;
                }
            }
            let _ = sink.close().await;
        });

        let reader = connection.clone();
        tokio::spawn(async move {
            let reason = loop {
                let frame = tokio::select! {
                    _ = reader.closed.cancelled() => break None,
                    frame = stream.next() => frame,
                };
                match frame {
                    Some(Ok(Message::Binary(bytes))) => {
                        match proto::ServerMessage::decode(bytes.as_ref()) {
                            Ok(message) => reader.dispatch(message, &properties, &events, &changes),
                            Err(e) => tracing::warn!("undecodable server message: {e}"),
                        }
                    }
                    Some(Ok(Message::Close(frame))) => {
                        break Some(match frame {
                            Some(f) if matches!(f.code, CloseCode::Library(4401)) => {
                                Error::Access(format!(
                                    "the device rejected the access token ({}); run `leafmcp login`",
                                    f.reason
                                ))
                            }
                            Some(f) => Error::Unavailable(format!(
                                "device closed the connection: {} {}",
                                u16::from(f.code),
                                f.reason
                            )),
                            None => Error::Unavailable("device closed the connection".to_owned()),
                        });
                    }
                    Some(Ok(_)) => {}
                    Some(Err(e)) => break Some(Error::Unavailable(format!("receive failed: {e}"))),
                    None => break Some(Error::Unavailable("connection lost".to_owned())),
                }
            };
            reader.close(
                reason.unwrap_or_else(|| Error::Unavailable("connection closed".to_owned())),
            );
        });
        connection
    }

    fn dispatch(
        &self,
        message: proto::ServerMessage,
        properties: &RwLock<BTreeMap<u32, proto::property::Prop>>,
        events: &broadcast::Sender<proto::Event>,
        changes: &broadcast::Sender<u32>,
    ) {
        match message.msg {
            Some(server_message::Msg::Response(response)) => {
                let waiter = self
                    .pending
                    .lock()
                    .ok()
                    .and_then(|mut pending| pending.remove(&response.id));
                if let Some(waiter) = waiter {
                    let _ = waiter.send(response);
                }
            }
            Some(server_message::Msg::PropertyUpdate(proto::Property { prop: Some(prop) })) => {
                let number = prop.number();
                if let Ok(mut properties) = properties.write() {
                    properties.insert(number, prop);
                }
                let _ = changes.send(number);
            }
            Some(server_message::Msg::Event(event)) => {
                let _ = events.send(event);
            }
            _ => {}
        }
    }

    /// Marks the connection dead and fails every waiting request.
    fn close(&self, reason: Error) {
        let reason = match reason {
            Error::Access(message) => (true, message),
            other => (false, other.to_string()),
        };
        if let Ok(mut slot) = self.close_reason.lock() {
            slot.get_or_insert(reason);
        }
        self.closed.cancel();
        if let Ok(mut pending) = self.pending.lock() {
            pending.clear();
        }
    }

    fn closed_error(&self) -> Error {
        match self
            .close_reason
            .lock()
            .ok()
            .and_then(|reason| reason.clone())
        {
            Some((true, message)) => Error::Access(message),
            Some((false, message)) => Error::Unavailable(message),
            None => Error::Unavailable("connection closed".to_owned()),
        }
    }

    pub async fn request(
        &self,
        req: request::Req,
        timeout: Duration,
    ) -> Result<Option<response::Resp>> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .map_err(|_| Error::Other("request table poisoned".to_owned()))?
            .insert(id, tx);
        let frame = proto::ClientMessage {
            msg: Some(client_message::Msg::Request(proto::Request {
                id,
                req: Some(req),
            })),
        }
        .encode_to_vec();
        if self.outgoing.send(frame).await.is_err() {
            return Err(self.closed_error());
        }
        let response = tokio::select! {
            response = rx => response.map_err(|_| self.closed_error())?,
            _ = tokio::time::sleep(timeout) => {
                if let Ok(mut pending) = self.pending.lock() {
                    pending.remove(&id);
                }
                // A silent socket is as good as dead; reconnect next time.
                self.close(Error::Timeout("no response from the device".to_owned()));
                return Err(Error::Timeout(format!("no response within {}s", timeout.as_secs())));
            }
        };
        match response.resp {
            Some(response::Resp::Error(error)) => Err(Error::Device {
                code: proto::ErrorCode::try_from(error.code)
                    .map(|c| c.as_str_name().to_owned())
                    .unwrap_or_default(),
                message: error.message,
                detail: error.detail,
            }),
            other => Ok(other),
        }
    }
}
