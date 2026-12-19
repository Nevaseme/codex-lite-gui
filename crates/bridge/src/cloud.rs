use super::{Backend, Bridge, Incoming, Sink};
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use async_channel::{Receiver, Sender, TryRecvError};
use polling::{Event as Ready, Events, Poller};
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::{HeaderValue, Request, Response};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error, HandshakeError, Message, WebSocket, client_tls_with_config};

fn tls_connector() -> Result<tungstenite::Connector> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let _ = roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(tungstenite::Connector::Rustls(Arc::new(config)))
}

pub const CLOUD_ENDPOINT: &str = "wss://codex-cloud-backend.chatgpt.com/";
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const PING_INTERVAL: Duration = Duration::from_secs(10);
const PONG_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_MESSAGE_BYTES: usize = 100 * 1024 * 1024;

pub(crate) type Socket = WebSocket<MaybeTlsStream<HandshakeStream>>;

impl Bridge {
    /// Connects to a trusted durable app-server endpoint using the current ChatGPT token.
    /// Call this off the UI thread, then call `initialize` before sending RPC requests.
    /// Authentication, TLS, and handshake failures return errors without exposing the token.
    /// Account changes and reconnection remain the caller's responsibility.
    /// Non-local endpoints require TLS; plain WebSocket is limited to loopback fixtures.
    ///
    /// ```no_run
    /// # fn open(token: &str, account: &str) -> anyhow::Result<()> {
    /// let (bridge, events) = bridge::Bridge::connect_cloud(bridge::CLOUD_ENDPOINT, token, Some(account))?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn connect_cloud(
        endpoint: &str,
        token: &str,
        account_id: Option<&str>,
    ) -> Result<(Self, Receiver<super::Event>)> {
        connect(endpoint, token, account_id)
    }

    /// Starts an onboarding thread for a saved environment on this cloud account.
    /// Pass the expected account, configuration ID, and ordinary `thread/start` parameters.
    /// Local connections, account mismatches, empty IDs, and non-object parameters fail before sending.
    /// Call `initialize` first. This does not send a model turn or complete environment setup.
    /// Returns the server JSON unchanged, including cloud-only fields and nullable local fields.
    pub async fn start_cloud_environment_onboarding(
        &self,
        account_id: &str,
        config_id: &str,
        mut params: Value,
    ) -> Result<Value> {
        ensure!(
            !account_id.is_empty() && self.cloud_account_id.as_deref() == Some(account_id),
            "the saved environment account or cloud connection changed"
        );
        ensure!(
            !config_id.is_empty(),
            "empty cloud environment configuration ID"
        );
        let params = params
            .as_object_mut()
            .context("cloud thread parameters must be an object")?;
        params.remove("cwd");
        params.remove("runtimeWorkspaceRoots");
        params.insert(
            "environments".into(),
            json!([{"onboardingConfigId":config_id}]),
        );
        params.insert("deferredEnvironment".into(), true.into());
        self.request("thread/start", params).await
    }
}

fn handshake_request(endpoint: &str, token: &str, account_id: Option<&str>) -> Result<Request<()>> {
    ensure!(
        !token.is_empty()
            && token
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)),
        "invalid cloud authentication token"
    );
    let mut request = endpoint.into_client_request()?;
    let headers = request.headers_mut();
    headers.insert("x-openai-product-sku", HeaderValue::from_static("codex"));
    headers.insert(
        "x-openai-allow-environmentless-fallback",
        HeaderValue::from_static("true"),
    );
    headers.insert("originator", HeaderValue::from_static("Codex Desktop"));
    let os = match std::env::consts::OS {
        "macos" => "Mac OS",
        "windows" => "Windows",
        _ => "Linux",
    };
    let user_agent = format!(
        "Codex Desktop/{} ({os}; {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH
    );
    headers.insert("user-agent", HeaderValue::from_str(&user_agent)?);
    let mut protocols = HeaderValue::from_str(&format!(
        "codex-app-server, codex-client.desktop, openai-bearer.{token}"
    ))
    .map_err(|_| anyhow!("invalid cloud authentication token"))?;
    protocols.set_sensitive(true);
    headers.insert("sec-websocket-protocol", protocols);
    if let Some(account_id) = account_id {
        headers.insert(
            "chatgpt-account-id",
            HeaderValue::from_str(account_id)
                .map_err(|_| anyhow!("invalid cloud account identifier"))?,
        );
    }
    Ok(request)
}

fn connect(
    endpoint: &str,
    token: &str,
    account_id: Option<&str>,
) -> Result<(Bridge, Receiver<super::Event>)> {
    let (socket, response) = open(handshake_request(endpoint, token, account_id)?)?;
    ensure!(
        response
            .headers()
            .get("sec-websocket-protocol")
            .is_some_and(|value| value == "codex-app-server"),
        "cloud app-server selected an unsupported protocol"
    );
    let (sink, events) = Sink::new();
    let text_sink = sink.clone();
    let close_sink = sink.clone();
    let outgoing = spawn(
        socket,
        "codex-cloud",
        move |text| incoming(text, &text_sink),
        move || close_sink.close(),
    )?;
    let mut bridge = Bridge::new(Box::new(CloudBackend(outgoing)), sink, None, false);
    bridge.cloud_account_id = account_id.map(str::to_owned);
    Ok((bridge, events))
}

/// Connects `request` over TLS (plain only to loopback) and leaves the socket non-blocking.
/// Errors never carry the request URL or headers, which may hold credentials.
pub(crate) fn open(request: Request<()>) -> Result<(Socket, Response<Option<Vec<u8>>>)> {
    let uri = request.uri();
    let host = uri.host().context("WebSocket endpoint has no host")?;
    let host = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    let secure = uri.scheme_str() == Some("wss");
    let loopback = host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback());
    ensure!(
        secure || uri.scheme_str() == Some("ws") && loopback,
        "WebSocket endpoint requires TLS or loopback"
    );
    ensure!(
        uri.authority()
            .is_none_or(|authority| !authority.as_str().contains('@')),
        "WebSocket endpoint must not contain credentials"
    );
    let port = uri
        .port_u16()
        .unwrap_or(if uri.scheme_str() == Some("wss") {
            443
        } else {
            80
        });
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let mut connected = None;
    for address in (host, port)
        .to_socket_addrs()
        .context("resolve WebSocket endpoint")?
    {
        ensure!(
            secure || address.ip().is_loopback(),
            "plain WebSocket endpoint resolved outside loopback"
        );
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        if let Ok(stream) = TcpStream::connect_timeout(&address, remaining) {
            connected = Some(stream);
            break;
        }
    }
    let stream = connected.context("connect to WebSocket endpoint")?;
    stream.set_nodelay(true)?;
    let stream = HandshakeStream {
        stream,
        deadline: Some(deadline),
    };
    let config = tungstenite::protocol::WebSocketConfig::default()
        .write_buffer_size(0)
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES));
    let connector = if secure { Some(tls_connector()?) } else { None };
    let (mut socket, response) = client_tls_with_config(request, stream, Some(config), connector)
        .map_err(|error| match error {
        HandshakeError::Failure(Error::Http(response)) => anyhow!(
            "cloud WebSocket handshake rejected (HTTP {})",
            response.status()
        ),
        _ => anyhow!("cloud WebSocket handshake failed"),
    })?;
    let stream = stream_mut(&mut socket)?;
    stream.deadline = None;
    stream.stream.set_read_timeout(None)?;
    stream.stream.set_write_timeout(None)?;
    stream.stream.set_nonblocking(true)?;
    Ok((socket, response))
}

/// Runs `socket` on its own thread: `on_text` gets each text frame, `on_close` runs once the
/// socket ends. Dropping the returned [`Outgoing`] closes the socket.
pub(crate) fn spawn(
    mut socket: Socket,
    name: &str,
    mut on_text: impl FnMut(&str) -> Result<()> + Send + 'static,
    on_close: impl FnOnce() + Send + 'static,
) -> Result<Outgoing> {
    let poller = Arc::new(Poller::new()?);
    let (sender, receiver) = async_channel::unbounded();
    let worker_poller = poller.clone();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            if let Ok(stream) = tcp(&socket) {
                // SAFETY: The worker removes the socket before it closes or drops it.
                let registered = unsafe { worker_poller.add(stream, Ready::readable(0)) };
                if registered.is_ok() {
                    let _ = run(&mut socket, &receiver, &worker_poller, &mut on_text);
                    if let Ok(stream) = tcp(&socket) {
                        let _ = worker_poller.delete(stream);
                    }
                }
            }
            on_close();
        })
        .context("start WebSocket transport")?;
    Ok(Outgoing { sender, poller })
}

/// The sending half of a [`spawn`]ed socket.
pub(crate) struct Outgoing {
    sender: Sender<String>,
    poller: Arc<Poller>,
}

impl Outgoing {
    /// Queues one text frame; fails once the socket has closed.
    pub(crate) fn send(&self, text: String) -> Result<()> {
        self.sender
            .try_send(text)
            .map_err(|_| anyhow!("WebSocket closed"))?;
        if self.poller.notify().is_err() {
            self.sender.close();
            bail!("WebSocket transport notification failed");
        }
        Ok(())
    }
}

impl Drop for Outgoing {
    fn drop(&mut self) {
        self.sender.close();
        let _ = self.poller.notify();
    }
}

struct CloudBackend(Outgoing);

fn normalize_request(message: &mut Value) {
    let method = message["method"].as_str().unwrap_or_default();
    let start = method == "thread/start";
    if !matches!(
        method,
        "thread/start"
            | "thread/startAeon"
            | "thread/resume"
            | "turn/start"
            | "turn/addUserMessage"
    ) {
        return;
    }
    let Some(params) = message.get_mut("params").and_then(Value::as_object_mut) else {
        return;
    };
    params.remove("personality");
    match params.get("serviceTier") {
        Some(Value::String(tier)) if tier == "priority" => {
            params.insert("serviceTier".into(), "fast".into());
        }
        None | Some(Value::Null) => {}
        Some(Value::String(tier)) if matches!(tier.as_str(), "fast" | "flex" | "ultrafast") => {}
        Some(_) => {
            params.remove("serviceTier");
        }
    }
    if start {
        params.insert("pluginsMcp".into(), json!({"productSku":"codex"}));
    }
}

impl Backend for CloudBackend {
    fn send(&mut self, mut message: Value) -> Result<()> {
        normalize_request(&mut message);
        self.0
            .send(serde_json::to_string(&message)?)
            .map_err(|_| anyhow!("cloud app-server closed"))
    }
}

fn run(
    socket: &mut Socket,
    outgoing: &Receiver<String>,
    poller: &Poller,
    on_text: &mut impl FnMut(&str) -> Result<()>,
) -> Result<()> {
    let mut events = Events::new();
    let mut last_ping = Instant::now();
    let mut last_pong = last_ping;
    loop {
        if outgoing.is_closed() {
            let _ = socket.close(None);
            return Ok(());
        }
        let mut write_blocked = !flush(socket)?;
        if !write_blocked {
            match outgoing.try_recv() {
                Ok(message) => match socket.write(Message::Text(message.into())) {
                    Ok(()) => {}
                    Err(error) if would_block(&error) => write_blocked = true,
                    Err(error) => return Err(error.into()),
                },
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Closed) => {
                    let _ = socket.close(None);
                    return Ok(());
                }
            }
        }
        loop {
            match socket.read() {
                Ok(Message::Text(text)) => on_text(&text)?,
                Ok(Message::Binary(bytes)) => on_text(std::str::from_utf8(&bytes)?)?,
                Ok(Message::Pong(_)) => last_pong = Instant::now(),
                Ok(Message::Close(_)) => {
                    let _ = socket.flush();
                    return Ok(());
                }
                Ok(_) => {}
                Err(error) if would_block(&error) => break,
                Err(error) => return Err(error.into()),
            }
        }
        let now = Instant::now();
        ensure!(
            now.duration_since(last_pong) < PONG_TIMEOUT,
            "WebSocket pong timeout"
        );
        if !write_blocked && now.duration_since(last_ping) >= PING_INTERVAL {
            last_ping = now;
            match socket.write(Message::Ping(Vec::new().into())) {
                Ok(()) => {}
                Err(error) if would_block(&error) => {}
                Err(error) => return Err(error.into()),
            }
        }
        write_blocked = !flush(socket)?;
        if !write_blocked && !outgoing.is_empty() {
            continue;
        }
        let interest = if write_blocked {
            Ready::all(0)
        } else {
            Ready::readable(0)
        };
        poller.modify(tcp(socket)?, interest)?;
        events.clear();
        let wake = if write_blocked {
            now + PING_INTERVAL
        } else {
            last_ping + PING_INTERVAL
        };
        poller.wait(
            &mut events,
            Some(wake.saturating_duration_since(Instant::now())),
        )?;
    }
}

fn flush(socket: &mut Socket) -> Result<bool> {
    match socket.flush() {
        Ok(()) => Ok(true),
        Err(error) if would_block(&error) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn incoming(text: &str, sink: &Sink) -> Result<()> {
    for message in serde_json::Deserializer::from_str(text).into_iter::<Incoming>() {
        sink.incoming(message.context("invalid cloud JSON-RPC message")?);
    }
    Ok(())
}

fn would_block(error: &Error) -> bool {
    matches!(error, Error::Io(error) if error.kind() == io::ErrorKind::WouldBlock)
}

fn stream_mut(socket: &mut Socket) -> Result<&mut HandshakeStream> {
    match socket.get_mut() {
        MaybeTlsStream::Plain(stream) => Ok(stream),
        MaybeTlsStream::Rustls(stream) => Ok(&mut stream.sock),
        _ => bail!("unsupported cloud TLS stream"),
    }
}

fn tcp(socket: &Socket) -> Result<&TcpStream> {
    match socket.get_ref() {
        MaybeTlsStream::Plain(stream) => Ok(&stream.stream),
        MaybeTlsStream::Rustls(stream) => Ok(&stream.sock.stream),
        _ => bail!("unsupported cloud TLS stream"),
    }
}

pub(crate) struct HandshakeStream {
    stream: TcpStream,
    deadline: Option<Instant>,
}

impl HandshakeStream {
    fn remaining(&self) -> io::Result<Option<Duration>> {
        self.deadline
            .map(|deadline| {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    Err(io::ErrorKind::TimedOut.into())
                } else {
                    Ok(remaining)
                }
            })
            .transpose()
    }
}

impl Read for HandshakeStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Some(remaining) = self.remaining()? {
            self.stream.set_read_timeout(Some(remaining))?;
        }
        self.stream.read(buffer)
    }
}

impl Write for HandshakeStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if let Some(remaining) = self.remaining()? {
            self.stream.set_write_timeout(Some(remaining))?;
        }
        self.stream.write(buffer)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

#[cfg(test)]
mod tests;
