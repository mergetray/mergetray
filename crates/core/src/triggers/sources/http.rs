//! HTTP sources: a service posts to the loopback endpoint,
//! `POST /hooks/<source id>` on 127.0.0.1, on the configured port and
//! shown in Settings. Only this Mac can reach it; a service elsewhere
//! reaches it through a tunnel the person runs (ngrok, cloudflared,
//! Tailscale Funnel). MergeTray ships no relay and no tunnel.
//!
//! This is the only source kind with a signature header, a delivery ID
//! setting, and a URL. The server is deliberately small: one request per
//! connection, `Content-Length` or `Transfer-Encoding: chunked` bodies, and
//! every delivery goes through `Core::deliver_external`, as links and
//! `mergetray hook` do.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ts_rs::TS;

use crate::Core;
use crate::actions::ActionOutcome;
use crate::error::CoreError;
use crate::ids::TriggerSourceId;
use crate::triggers::{
    DeliveryStatus, MAX_BODY_BYTES, body_hash, clean_field, clean_path, path, signature,
};

/// How a delivery proves it came from the service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum HttpAuth {
    /// HMAC-SHA256 of the raw body with the shared secret, as hex in
    /// `header`. A `sha256=` prefix is accepted.
    Hmac { header: String },
    /// `Authorization: Bearer <secret>`.
    Bearer,
}

/// What identifies a delivery, so a repeat is recorded once. When the
/// header or path is missing, the body's hash is used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum DeliveryId {
    Header { name: String },
    BodyPath { path: String },
    BodyHash,
}

// RFC 9110, section 5.6.2: field names are nonempty ASCII tokens.
fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}

fn clean_header_name(name: &str, what: &str) -> Result<String, CoreError> {
    let name = clean_field(name, what)?;
    if !valid_header_name(&name) {
        return Err(CoreError::invalid(format!(
            "{what} must be an HTTP header name without spaces or separators."
        )));
    }
    Ok(name)
}

pub(crate) fn validate_auth(auth: &HttpAuth) -> Result<HttpAuth, CoreError> {
    Ok(match auth {
        HttpAuth::Hmac { header } => HttpAuth::Hmac {
            header: clean_header_name(header, "The signature header")?,
        },
        HttpAuth::Bearer => HttpAuth::Bearer,
    })
}

pub(crate) fn validate_delivery_id(delivery_id: &DeliveryId) -> Result<DeliveryId, CoreError> {
    Ok(match delivery_id {
        DeliveryId::Header { name } => DeliveryId::Header {
            name: clean_header_name(name, "The delivery ID header")?,
        },
        DeliveryId::BodyPath { path } => DeliveryId::BodyPath {
            path: clean_path(path, "The delivery ID path")?,
        },
        DeliveryId::BodyHash => DeliveryId::BodyHash,
    })
}

/// Header lookup by name, ignoring case.
fn header<'a>(headers: &'a BTreeMap<String, String>, name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim())
        .filter(|value| !value.is_empty())
}

/// Why a delivery fails authentication, if it does.
pub(crate) fn authenticate(
    auth: &HttpAuth,
    secret: &str,
    headers: &BTreeMap<String, String>,
    body: &str,
) -> Option<String> {
    match auth {
        HttpAuth::Hmac { header: name } => {
            let Some(value) = header(headers, name) else {
                return Some(format!("The {name} header is missing."));
            };
            let value = value.to_ascii_lowercase();
            let given = value.strip_prefix("sha256=").unwrap_or(&value);
            (!signature::verify(secret.as_bytes(), body.as_bytes(), given))
                .then(|| format!("The {name} signature doesn't match the body."))
        }
        HttpAuth::Bearer => {
            let Some(value) = header(headers, "authorization") else {
                return Some("The Authorization header is missing.".to_owned());
            };
            let token = value
                .split_once(' ')
                .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
                .map(|(_, token)| token.trim());
            match token {
                Some(token) if signature::same(token.as_bytes(), secret.as_bytes()) => None,
                Some(_) => Some("The token doesn't match.".to_owned()),
                None => Some("The Authorization header needs a bearer token.".to_owned()),
            }
        }
    }
}

/// The hex HMAC-SHA256 signature a sender puts in the signature header.
pub fn signature(secret: &str, body: &str) -> String {
    signature::hmac_sha256(secret.as_bytes(), body.as_bytes())
        .map_or_default(|mac| signature::hex(&mac))
}

/// Whether the configured delivery ID is outside the HMAC-signed body.
/// HMAC-SHA256 only authenticates the raw body, so an attacker who captures
/// one valid delivery could replay it with a forged header unless the body
/// hash is deduplicated as well.
pub(crate) const fn uses_unsigned_delivery_id(auth: &HttpAuth, delivery_id: &DeliveryId) -> bool {
    matches!(auth, HttpAuth::Hmac { .. }) && matches!(delivery_id, DeliveryId::Header { .. })
}

/// The delivery's identity: the configured header or path, else the body's hash.
pub(crate) fn identity(
    delivery_id: &DeliveryId,
    headers: &BTreeMap<String, String>,
    payload: &Value,
    body: &str,
) -> String {
    let found = match delivery_id {
        DeliveryId::Header { name } => header(headers, name).map(ToOwned::to_owned),
        DeliveryId::BodyPath { path } => path::text(payload, path),
        DeliveryId::BodyHash => None,
    }
    .filter(|value| !value.trim().is_empty());
    found.unwrap_or_else(|| body_hash(body))
}

const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_LINE: u64 = 8 * 1024;
const MAX_HEADERS: usize = 100;
const MAX_CONCURRENT_CONNECTIONS: usize = 32;
const BUSY_RESPONSE: &[u8] = concat!(
    "HTTP/1.1 503 Service Unavailable\r\n",
    "Content-Type: application/json\r\n",
    "Content-Length: 50\r\n",
    "Connection: close\r\n",
    "\r\n",
    "{\"error\":\"Too many concurrent webhook requests.\"}\n"
)
.as_bytes();

/// Accepts deliveries while it lives. Dropping it stops listening.
#[derive(Debug)]
pub struct HttpServer {
    address: SocketAddr,
    stopping: Arc<AtomicBool>,
    core: Arc<Core>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl HttpServer {
    /// Listens on 127.0.0.1. Zero requests a temporary port.
    pub fn start(core: Arc<Core>, port: u16) -> std::io::Result<Self> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))?;
        let address = listener.local_addr()?;
        let stopping = Arc::new(AtomicBool::new(false));
        let limiter = crate::local_socket::ConnectionLimiter::new(MAX_CONCURRENT_CONNECTIONS);
        let serving_core = Arc::clone(&core);
        let serving_stopping = Arc::clone(&stopping);
        let thread = std::thread::Builder::new()
            .name("http-sources".to_owned())
            .spawn(move || {
                let mut workers: Vec<(TcpStream, std::thread::JoinHandle<()>)> = Vec::new();
                for connection in listener.incoming() {
                    if serving_stopping.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Ok(mut stream) = connection {
                        workers.retain(|(_, worker)| !worker.is_finished());
                        let Some(permit) = limiter.try_acquire() else {
                            tracing::warn!(
                                limit = MAX_CONCURRENT_CONNECTIONS,
                                "rejected HTTP delivery: too many concurrent connections"
                            );
                            let _nonblocking = stream.set_nonblocking(true);
                            let _written = stream.write_all(BUSY_RESPONSE);
                            let _closed = stream.shutdown(std::net::Shutdown::Both);
                            continue;
                        };
                        let core = Arc::clone(&serving_core);
                        let spawned = stream.try_clone().and_then(|connection| {
                            std::thread::Builder::new()
                                .name("http-delivery".to_owned())
                                .spawn(move || {
                                    let _permit = permit;
                                    serve(stream, &core);
                                })
                                .map(|worker| (connection, worker))
                        });
                        match spawned {
                            Ok(worker) => workers.push(worker),
                            Err(error) => tracing::error!(%error, "could not start HTTP delivery"),
                        }
                    }
                }
                for (connection, worker) in workers {
                    let _closed = connection.shutdown(std::net::Shutdown::Both);
                    let _joined = worker.join();
                }
            })?;
        core.set_http_address(Some(address));
        tracing::info!(%address, "accepting HTTP deliveries");
        Ok(Self {
            address,
            stopping,
            core,
            thread: Some(thread),
        })
    }

    pub const fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.core.set_http_address(None);
        let _woken = TcpStream::connect(self.address);
        if let Some(thread) = self.thread.take() {
            let _joined = thread.join();
        }
    }
}

struct Reply {
    code: u16,
    reason: &'static str,
    body: Value,
}

fn error(code: u16, reason: &'static str, message: impl Into<String>) -> Reply {
    Reply {
        code,
        reason,
        body: json!({ "error": message.into() }),
    }
}

fn read_error(failure: &std::io::Error) -> Reply {
    if matches!(failure.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) {
        error(408, "Request Timeout", "Request timed out.")
    } else {
        error(400, "Bad Request", failure.to_string())
    }
}

/// Bounds every read on a connection by one total request deadline so a
/// Slowloris sender trickling bytes cannot keep resetting a per-read timeout.
struct DeadlineReader {
    stream: TcpStream,
    deadline: Instant,
}

impl Read for DeadlineReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(remaining) = self.deadline.checked_duration_since(Instant::now()) else {
            return Err(std::io::Error::new(
                ErrorKind::TimedOut,
                "Request timed out.",
            ));
        };
        if remaining.is_zero() {
            return Err(std::io::Error::new(
                ErrorKind::TimedOut,
                "Request timed out.",
            ));
        }
        self.stream
            .set_read_timeout(Some(remaining.max(Duration::from_millis(1))))?;
        self.stream.read(buf)
    }
}

fn read_line(reader: &mut impl BufRead) -> Result<String, Reply> {
    let mut line = Vec::new();
    let _read = reader
        .by_ref()
        .take(MAX_LINE)
        .read_until(b'\n', &mut line)
        .map_err(|failure| read_error(&failure))?;
    if !line.ends_with(b"\n") {
        if u64::try_from(line.len()).unwrap_or(u64::MAX) >= MAX_LINE {
            return Err(error(
                431,
                "Request Header Fields Too Large",
                "Line too long.",
            ));
        }
        return Err(error(400, "Bad Request", "Unexpected end of request."));
    }
    String::from_utf8(line)
        .map(|line| line.trim_end_matches(['\r', '\n']).to_owned())
        .map_err(|_not_utf8| error(400, "Bad Request", "Headers must be UTF-8."))
}

fn payload_too_large() -> Reply {
    error(
        413,
        "Payload Too Large",
        format!("Bodies are limited to {} KB.", MAX_BODY_BYTES / 1024),
    )
}

fn read_chunked_body(reader: &mut impl BufRead) -> Result<Vec<u8>, Reply> {
    let mut body = Vec::new();
    loop {
        let size_line = read_line(reader)?;
        let size_hex = size_line
            .split(';')
            .next()
            .unwrap_or_default()
            .trim_matches([' ', '\t']);
        if size_hex.is_empty() || !size_hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(error(400, "Bad Request", "Invalid chunk size."));
        }
        let chunk_size = usize::from_str_radix(size_hex, 16).map_err(|_overflow| {
            // `size_hex` is non-empty ASCII hex digits, so parse failure means overflow.
            payload_too_large()
        })?;
        if chunk_size == 0 {
            for count in 0..=MAX_HEADERS {
                let trailer = read_line(reader)?;
                if trailer.is_empty() {
                    break;
                }
                if count == MAX_HEADERS {
                    return Err(error(
                        431,
                        "Request Header Fields Too Large",
                        "Too many trailer headers.",
                    ));
                }
            }
            return Ok(body);
        }
        let new_len = body
            .len()
            .checked_add(chunk_size)
            .filter(|&len| len <= MAX_BODY_BYTES)
            .ok_or_else(payload_too_large)?;
        let start = body.len();
        body.resize(new_len, 0);
        let Some(slice) = body.get_mut(start..) else {
            return Err(error(
                500,
                "Internal Server Error",
                "Failed to allocate chunk buffer.",
            ));
        };
        reader
            .read_exact(slice)
            .map_err(|failure| read_error(&failure))?;
        let mut crlf = [0_u8; 2];
        reader
            .read_exact(&mut crlf)
            .map_err(|failure| read_error(&failure))?;
        if crlf != *b"\r\n" {
            return Err(error(400, "Bad Request", "Malformed chunk terminator."));
        }
    }
}

struct Request {
    source_id: TriggerSourceId,
    headers: BTreeMap<String, String>,
    body: String,
}

fn read_headers(reader: &mut impl BufRead) -> Result<BTreeMap<String, String>, Reply> {
    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    for count in 0..=MAX_HEADERS {
        let line = read_line(reader)?;
        if line.is_empty() {
            break;
        }
        if count == MAX_HEADERS {
            return Err(error(
                431,
                "Request Header Fields Too Large",
                "Too many headers.",
            ));
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| error(400, "Bad Request", "Malformed header."))?;
        if !valid_header_name(name) {
            return Err(error(400, "Bad Request", "Invalid HTTP header name."));
        }
        let _merged = headers
            .entry(name.to_ascii_lowercase())
            .and_modify(|existing| {
                existing.push_str(", ");
                existing.push_str(value.trim());
            })
            .or_insert_with(|| value.trim().to_owned());
    }
    Ok(headers)
}

fn read_body(
    stream: &mut TcpStream,
    reader: &mut impl BufRead,
    headers: &BTreeMap<String, String>,
) -> Result<String, Reply> {
    let chunked = if let Some(encoding) = headers.get("transfer-encoding") {
        if headers.contains_key("content-length") {
            return Err(error(
                400,
                "Bad Request",
                "Do not send both Transfer-Encoding and Content-Length.",
            ));
        }
        let trimmed = encoding.trim();
        if trimmed.is_empty() {
            return Err(error(400, "Bad Request", "Invalid Transfer-Encoding."));
        }
        if !trimmed.eq_ignore_ascii_case("chunked") {
            return Err(error(
                501,
                "Not Implemented",
                "Only chunked Transfer-Encoding is supported.",
            ));
        }
        true
    } else {
        false
    };
    let length = if chunked {
        0
    } else {
        let length = headers
            .get("content-length")
            .map_or(Ok(0), |value| value.parse::<usize>())
            .map_err(|_invalid| error(400, "Bad Request", "Invalid Content-Length."))?;
        if length > MAX_BODY_BYTES {
            return Err(payload_too_large());
        }
        length
    };
    if headers
        .get("expect")
        .is_some_and(|value| value.eq_ignore_ascii_case("100-continue"))
    {
        let _continued = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
    }
    let body = if chunked {
        read_chunked_body(reader)?
    } else {
        let mut body = vec![0_u8; length];
        reader
            .read_exact(&mut body)
            .map_err(|failure| read_error(&failure))?;
        body
    };
    String::from_utf8(body)
        .map_err(|_not_utf8| error(400, "Bad Request", "The body must be UTF-8."))
}

fn read_request(stream: &mut TcpStream, timeout: Duration) -> Result<Request, Reply> {
    let deadline = Instant::now() + timeout;
    let mut reader = BufReader::new(DeadlineReader {
        stream: stream
            .try_clone()
            .map_err(|failure| error(500, "Internal Server Error", failure.to_string()))?,
        deadline,
    });
    let request_line = read_line(&mut reader)?;
    let mut parts = request_line.split_whitespace();
    let (Some(method), Some(target), Some("HTTP/1.0" | "HTTP/1.1"), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(error(400, "Bad Request", "Malformed HTTP request line."));
    };
    let source_id = target
        .split('?')
        .next()
        .and_then(|path| path.strip_prefix("/hooks/"))
        .map(|id| TriggerSourceId::parse(id.trim_end_matches('/')))
        .ok_or_else(|| error(404, "Not Found", "Post to /hooks/<source id>."))?
        .map_err(|_invalid| error(404, "Not Found", "No source has that ID."))?;
    if method != "POST" {
        return Err(error(405, "Method Not Allowed", "Deliveries use POST."));
    }
    let headers = read_headers(&mut reader)?;
    let body = read_body(stream, &mut reader, &headers)?;
    Ok(Request {
        source_id,
        headers,
        body,
    })
}

fn deliver(core: &Core, request: Request) -> Reply {
    let result = core.deliver_external(
        crate::triggers::Transport::Http,
        request.source_id,
        request.headers,
        request.body,
    );
    match result {
        Ok(ActionOutcome::ExternalEventReceived {
            status,
            external_id,
            detail,
            ..
        }) => Reply {
            code: if status == DeliveryStatus::Rejected {
                401
            } else {
                200
            },
            reason: if status == DeliveryStatus::Rejected {
                "Unauthorized"
            } else {
                "OK"
            },
            body: json!({ "status": status, "externalId": external_id, "detail": detail }),
        },
        Ok(_) => error(500, "Internal Server Error", "Unexpected result."),
        Err(CoreError::NotFound { .. }) => error(404, "Not Found", "No source has that ID."),
        Err(failure) => error(500, "Internal Server Error", failure.to_string()),
    }
}

fn serve(mut stream: TcpStream, core: &Core) {
    let _write = stream.set_write_timeout(Some(TIMEOUT));
    let reply = match read_request(&mut stream, TIMEOUT) {
        Ok(request) => deliver(core, request),
        Err(reply) => reply,
    };
    let body = format!("{}\n", reply.body);
    let response = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        reply.code,
        reply.reason,
        body.len()
    );
    let _written = stream.write_all(response.as_bytes());
    // Close the response even while the listener retains its cancellation handle.
    let _closed = stream.shutdown(std::net::Shutdown::Write);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn signatures_accept_a_prefix_and_reject_changes() {
        let secret = "it's a secret to everybody";
        let body = r#"{"action":"labeled"}"#;
        let signature = signature(secret, body);
        let auth = HttpAuth::Hmac {
            header: "X-Hub-Signature-256".to_owned(),
        };
        let prefixed = format!("sha256={signature}");
        let signed = |value: &str| headers(&[("x-hub-signature-256", value)]);
        assert_eq!(authenticate(&auth, secret, &signed(&prefixed), body), None);
        assert_eq!(authenticate(&auth, secret, &signed(&signature), body), None);
        assert!(authenticate(&auth, secret, &signed(&signature), "{}").is_some());
        assert!(authenticate(&auth, secret, &headers(&[]), body).is_some());
        let bearer = |value: &str| headers(&[("authorization", value)]);
        let token = format!("Bearer {secret}");
        assert_eq!(
            authenticate(&HttpAuth::Bearer, secret, &bearer(&token), body),
            None
        );
        assert!(authenticate(&HttpAuth::Bearer, secret, &bearer("Bearer nope"), body).is_some());
        assert!(authenticate(&HttpAuth::Bearer, secret, &bearer(secret), body).is_some());
    }

    #[test]
    fn slowloris_trickle_hits_total_request_deadline() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let source_id = TriggerSourceId::generate();

        // 1. Trickling headers one byte every 35ms must still trip a 120ms total deadline.
        let header_client = std::thread::spawn(move || {
            let mut client = TcpStream::connect(address).unwrap();
            let request = format!("POST /hooks/{source_id} HTTP/1.1\r\nX-Slow: ");
            for byte in request.as_bytes() {
                if client.write_all(&[*byte]).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(35));
            }
            for _ in 0..20 {
                if client.write_all(b"a").is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(35));
            }
        });
        let (mut server_stream, _) = listener.accept().unwrap();
        let started = Instant::now();
        let reply = read_request(&mut server_stream, Duration::from_millis(120))
            .err()
            .expect("trickled headers should time out");
        let elapsed = started.elapsed();
        drop(server_stream);
        header_client.join().unwrap();
        assert_eq!(reply.code, 408, "expected 408 Request Timeout");
        assert!(
            elapsed < Duration::from_millis(350),
            "header trickle exceeded total deadline: {elapsed:?}"
        );

        // 2. Trickling the body after fast headers must also trip the total deadline.
        let body_client = std::thread::spawn(move || {
            let mut client = TcpStream::connect(address).unwrap();
            let headers = format!("POST /hooks/{source_id} HTTP/1.1\r\nContent-Length: 30\r\n\r\n");
            client.write_all(headers.as_bytes()).unwrap();
            for _ in 0..30 {
                if client.write_all(b"x").is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(35));
            }
        });
        let (mut server_stream, _) = listener.accept().unwrap();
        let started = Instant::now();
        let reply = read_request(&mut server_stream, Duration::from_millis(120))
            .err()
            .expect("trickled body should time out");
        let elapsed = started.elapsed();
        drop(server_stream);
        body_client.join().unwrap();
        assert_eq!(reply.code, 408, "expected 408 Request Timeout");
        assert!(
            elapsed < Duration::from_millis(350),
            "body trickle exceeded total deadline: {elapsed:?}"
        );
    }

    fn parse_raw_request(raw: &[u8]) -> Result<Request, Reply> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let bytes = raw.to_vec();
        let client = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            let _written = stream.write_all(&bytes);
        });
        let (mut server_stream, _) = listener.accept().unwrap();
        let result = read_request(&mut server_stream, Duration::from_secs(2));
        drop(server_stream);
        client.join().unwrap();
        result
    }

    #[test]
    fn chunked_requests_decode_bodies_and_enforce_limits() {
        let source_id = TriggerSourceId::generate();

        // 1. Multi-chunk body with uppercase hex, chunk extension, and trailers.
        let chunked = format!(
            "POST /hooks/{source_id} HTTP/1.1\r\n\
             Host: localhost\r\n\
             Transfer-Encoding: Chunked\r\n\
             X-GitHub-Delivery: d-chunk\r\n\
             \r\n\
             a;ext=1\r\n\
             {{\"action\":\r\n\
             A\r\n\
             \"labeled\"}}\r\n\
             0\r\n\
             X-Trailer: ignored\r\n\
             \r\n"
        );
        let parsed = parse_raw_request(chunked.as_bytes())
            .ok()
            .expect("chunked request should parse");
        assert_eq!(parsed.source_id, source_id);
        assert_eq!(parsed.body, r#"{"action":"labeled"}"#);
        assert!(
            !parsed.headers.contains_key("x-trailer"),
            "trailers must not be merged into request headers"
        );

        // 2. Reject conflicting Content-Length + Transfer-Encoding (request smuggling guard).
        let both = format!(
            "POST /hooks/{source_id} HTTP/1.1\r\n\
             Transfer-Encoding: chunked\r\n\
             Content-Length: 2\r\n\
             \r\n\
             2\r\n\
             {{}}\r\n\
             0\r\n\
             \r\n"
        );
        let reply = parse_raw_request(both.as_bytes()).err().unwrap();
        assert_eq!(reply.code, 400);

        // 3. Reject unsupported Transfer-Encoding values.
        let gzip = format!(
            "POST /hooks/{source_id} HTTP/1.1\r\n\
             Transfer-Encoding: gzip, chunked\r\n\
             \r\n\
             0\r\n\
             \r\n"
        );
        let reply = parse_raw_request(gzip.as_bytes()).err().unwrap();
        assert_eq!(reply.code, 501);

        // 4. Reject declared chunk larger than MAX_BODY_BYTES before allocating.
        let huge_chunk = format!(
            "POST /hooks/{source_id} HTTP/1.1\r\n\
             Transfer-Encoding: chunked\r\n\
             \r\n\
             {:x}\r\n",
            MAX_BODY_BYTES + 1
        );
        let reply = parse_raw_request(huge_chunk.as_bytes()).err().unwrap();
        assert_eq!(reply.code, 413);

        // 5. Reject cumulative chunks exceeding MAX_BODY_BYTES.
        let half = "a".repeat(MAX_BODY_BYTES / 2 + 1);
        let cumulative = format!(
            "POST /hooks/{source_id} HTTP/1.1\r\n\
             Transfer-Encoding: chunked\r\n\
             \r\n\
             {:x}\r\n{half}\r\n\
             {:x}\r\n{half}\r\n\
             0\r\n\r\n",
            half.len(),
            half.len()
        );
        let reply = parse_raw_request(cumulative.as_bytes()).err().unwrap();
        assert_eq!(reply.code, 413);

        // 6. Reject malformed chunk size and malformed chunk terminator.
        let bad_hex = format!(
            "POST /hooks/{source_id} HTTP/1.1\r\n\
             Transfer-Encoding: chunked\r\n\
             \r\n\
             +2\r\n\
             {{}}\r\n\
             0\r\n\r\n"
        );
        assert_eq!(
            parse_raw_request(bad_hex.as_bytes()).err().unwrap().code,
            400
        );

        let bad_crlf = format!(
            "POST /hooks/{source_id} HTTP/1.1\r\n\
             Transfer-Encoding: chunked\r\n\
             \r\n\
             2\r\n\
             {{}}XX\
             0\r\n\r\n"
        );
        assert_eq!(
            parse_raw_request(bad_crlf.as_bytes()).err().unwrap().code,
            400
        );
    }
}
