//! Bounded MCP 2025-06-18 JSON-RPC. A request never follows a redirect or retries.
use super::*;
use axum::{
    body::Body,
    http::{Request, Uri},
};
use http_body_util::BodyExt;
use hyper_util::rt::TokioIo;
use std::process::Stdio;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdout, Command},
};

const MAX: usize = 1 << 20;
pub const VERSION: &str = "2025-06-18";

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    pub url: Option<String>,
    #[serde(default = "timeout")]
    pub timeout_ms: u64,
}
fn timeout() -> u64 {
    5000
}
impl Spec {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (100..=30000).contains(&self.timeout_ms),
            "timeout 100..30000 ms"
        );
        if let Some(url) = &self.url {
            ensure!(
                self.command.is_none() && self.args.is_empty(),
                "choose one transport"
            );
            let uri = url
                .parse::<Uri>()
                .map_err(|_| anyhow::anyhow!("invalid endpoint"))?;
            ensure!(
                uri.scheme_str() == Some("http")
                    && uri.host() == Some("127.0.0.1")
                    && uri.port_u16().is_some()
                    && uri.query().is_none()
                    && !url.contains(['@', '#']),
                "only numeric IPv4 loopback HTTP, explicit port, no credentials or query"
            );
        } else {
            let command = self.command.as_ref().context("missing command")?;
            ensure!(
                Path::new(command).canonicalize()?.starts_with("/usr/bin")
                    && command.starts_with("/usr/bin/"),
                "require a system executable under /usr/bin"
            );
            ensure!(
                self.args.len() <= 32
                    && self
                        .args
                        .iter()
                        .all(|a| a.len() <= 4096 && !a.chars().any(char::is_control)),
                "invalid arguments"
            );
        }
        safe_text(&serde_json::to_string(self)?).context("credential-bearing config refused")
    }
    pub fn open(&self) -> Result<Transport> {
        self.validate()?;
        if let Some(url) = &self.url {
            return Ok(Transport::Http {
                uri: url.parse()?,
                session: None,
            });
        }
        // No project, home, inherited secrets, GPU or network in the child namespace.
        let mut child = Command::new("/usr/bin/bwrap")
            .env_clear()
            .env("PATH", "/usr/bin")
            .args([
                "--unshare-all",
                "--unshare-user",
                "--disable-userns",
                "--die-with-parent",
                "--new-session",
            ])
            .args(check::SYSTEM)
            .args([
                "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp", "--chdir", "/tmp", "--",
            ])
            .arg(self.command.as_ref().unwrap())
            .args(&self.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let reader = BufReader::new(child.stdout.take().unwrap());
        Ok(Transport::Stdio { child, reader })
    }
}
pub enum Transport {
    Http {
        uri: Uri,
        session: Option<String>,
    },
    Stdio {
        child: Child,
        reader: BufReader<ChildStdout>,
    },
}
fn response(v: Value, id: &Value) -> Result<Option<Value>> {
    ensure!(v["jsonrpc"] == "2.0", "invalid MCP envelope");
    if v["id"] != *id {
        return Ok(None);
    }
    ensure!(
        v.get("error").is_some() || v.get("result").is_some(),
        "missing MCP result"
    );
    Ok(Some(v))
}
impl Transport {
    pub(super) fn alive(&mut self) -> bool {
        match self {
            Self::Stdio { child, .. } => matches!(child.try_wait(), Ok(None)),
            Self::Http { .. } => true,
        }
    }

    // Only probe an already authorized HTTP session on an explicit
    // status request. A TCP connection sends no tool call or session data.
    pub(super) async fn listening(&self) -> bool {
        let Self::Http { uri, .. } = self else {
            return true;
        };
        let addr = (std::net::Ipv4Addr::LOCALHOST, uri.port_u16().unwrap());
        matches!(
            tokio::time::timeout(
                Duration::from_millis(250),
                tokio::net::TcpStream::connect(addr)
            )
            .await,
            Ok(Ok(_))
        )
    }

    pub async fn send(&mut self, v: Value) -> Result<Value> {
        let id = &v["id"];
        let mut body = serde_json::to_vec(&v)?;
        ensure!(body.len() <= MAX, "oversize request");
        let mut buf = Vec::new();
        match self {
            Self::Stdio { child, reader } => {
                body.push(b'\n');
                child
                    .stdin
                    .as_mut()
                    .context("closed")?
                    .write_all(&body)
                    .await?;
                if id.is_null() {
                    return Ok(Value::Null);
                }
                let mut total = 0;
                loop {
                    let bytes = reader.fill_buf().await?;
                    ensure!(!bytes.is_empty(), "MCP disconnected");
                    let n = bytes
                        .iter()
                        .position(|&b| b == b'\n')
                        .map_or(bytes.len(), |i| i + 1);
                    total += n;
                    ensure!(total <= MAX, "MCP response too large");
                    buf.extend(&bytes[..n]);
                    reader.consume(n);
                    if buf.last() == Some(&b'\n') {
                        if let Some(result) = response(serde_json::from_slice(&buf)?, id)? {
                            return Ok(result);
                        }
                        buf.clear();
                    }
                }
            }
            Self::Http { uri, session } => {
                let socket = tokio::net::TcpStream::connect((
                    std::net::Ipv4Addr::LOCALHOST,
                    uri.port_u16().unwrap(),
                ))
                .await?;
                let (mut client, conn) =
                    hyper::client::conn::http1::handshake(TokioIo::new(socket)).await?;
                tokio::spawn(conn);
                let mut req = Request::post(uri.path())
                    .header("host", uri.authority().unwrap().as_str())
                    .header("content-type", "application/json")
                    .header("accept", "application/json, text/event-stream")
                    .header("MCP-Protocol-Version", VERSION);
                if let Some(key) = session.as_ref() {
                    req = req.header("Mcp-Session-Id", key);
                }
                let res = client.send_request(req.body(Body::from(body))?).await?;
                ensure!(res.status().is_success(), "MCP HTTP error");
                if let Some(key) = res.headers().get("Mcp-Session-Id") {
                    let key = key.to_str()?;
                    ensure!(
                        key.len() <= 256 && session.as_ref().is_none_or(|s| s == key),
                        "MCP session changed"
                    );
                    *session = Some(key.to_owned());
                }
                if id.is_null() {
                    return Ok(Value::Null);
                }
                let sse = res
                    .headers()
                    .get("content-type")
                    .is_some_and(|s| s.as_bytes().starts_with(b"text/event-stream"));
                let mut incoming = res.into_body();
                let mut total = 0;
                let mut data = String::new();
                while let Some(frame) = incoming.frame().await {
                    let Ok(bytes) = frame?.into_data() else {
                        continue;
                    };
                    total += bytes.len();
                    ensure!(total <= MAX, "MCP response too large");
                    if !sse {
                        buf.extend(bytes);
                        continue;
                    }
                    for byte in bytes {
                        if byte != b'\n' {
                            buf.push(byte);
                            continue;
                        }
                        let line = std::str::from_utf8(&buf)?.trim_end();
                        if line.is_empty() && !data.is_empty() {
                            if let Some(result) = response(serde_json::from_str(&data)?, id)? {
                                return Ok(result);
                            }
                            data.clear();
                        } else if let Some(s) = line.strip_prefix("data:") {
                            data.push_str(s);
                            data.push('\n');
                        }
                        buf.clear();
                    }
                }
                response(serde_json::from_slice(&buf)?, id)?.context("missing response")
            }
        }
    }
}
