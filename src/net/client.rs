//! hyper client with proxy routing (HTTP absolute-form and HTTPS CONNECT), HTTP/2 ALPN,
//! configurable timeouts and rustls TLS.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http::Uri;
use http_body_util::Full;
use hyper_rustls::{DefaultServerNameResolver, HttpsConnector};
use hyper_util::client::legacy::Client as HyperClient;
use hyper_util::client::legacy::connect::{Connected, Connection};
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tower_service::Service;

use crate::state::{AppSettings, ProxyMode};
use crate::util::base64_encode;

type BoxError = Box<dyn std::error::Error + Send + Sync>;
trait Io: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}

pub(crate) struct ProxyStream {
    io: Box<dyn Io>,
    proxied: bool,
}

impl Connection for ProxyStream {
    fn connected(&self) -> Connected {
        Connected::new().proxy(self.proxied)
    }
}

impl AsyncRead for ProxyStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.io).poll_read(cx, buf)
    }
}

impl AsyncWrite for ProxyStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut *self.io).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.io).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.io).poll_shutdown(cx)
    }
}

pub(crate) type Client = HyperClient<HttpsConnector<RoutingConnector>, Full<Bytes>>;

#[derive(Clone, Debug)]
struct ProxyEndpoint {
    host: String,
    port: u16,
    auth: Option<String>,
}

/// Resolves the proxy for a target, honoring explicit settings or environment variables and a
/// `NO_PROXY` bypass list.
fn resolve_proxy(
    settings: &AppSettings,
    host: &str,
    port: u16,
    https: bool,
) -> Result<Option<ProxyEndpoint>, String> {
    let (proxy, no_proxy) = match settings.proxy_mode {
        ProxyMode::None => return Ok(None),
        ProxyMode::Custom => {
            let url = settings.proxy_url.trim();
            if url.is_empty() {
                return Ok(None);
            }
            (url.to_owned(), settings.no_proxy.clone())
        }
        ProxyMode::FromEnv => {
            let proxy = protocol_proxy_from_env(https, |key| std::env::var(key).ok());
            let env_no_proxy = std::env::var("NO_PROXY")
                .or_else(|_| std::env::var("no_proxy"))
                .unwrap_or_default();
            let settings_no_proxy = settings.no_proxy.trim();
            let no_proxy = match (env_no_proxy.trim().is_empty(), settings_no_proxy.is_empty()) {
                (true, _) => settings_no_proxy.to_owned(),
                (false, true) => env_no_proxy,
                (false, false) => format!("{env_no_proxy},{settings_no_proxy}"),
            };
            match proxy {
                Some(proxy) => (proxy, no_proxy),
                None => return Ok(None),
            }
        }
    };

    if matches_no_proxy(&no_proxy, host, port) {
        return Ok(None);
    }
    let uri: Uri = proxy
        .parse()
        .map_err(|err| format!("Invalid proxy URL '{proxy}': {err}"))?;
    let scheme = uri.scheme().map(|s| s.as_str()).unwrap_or("http");
    if scheme != "http" {
        return Err(format!(
            "Proxy scheme '{scheme}' is not supported; use http://host:port"
        ));
    }
    let proxy_host = uri
        .host()
        .ok_or_else(|| format!("Proxy URL '{proxy}' has no host"))?
        .to_owned();
    let proxy_port = uri.port_u16().unwrap_or(80);
    let auth = uri.authority().and_then(|authority| {
        let userinfo = authority.as_str().split_once('@')?.0;
        let (user, pass) = userinfo.split_once(':').unwrap_or((userinfo, ""));
        Some(format!(
            "Basic {}",
            base64_encode(format!("{user}:{pass}").as_bytes())
        ))
    });
    Ok(Some(ProxyEndpoint {
        host: proxy_host,
        port: proxy_port,
        auth,
    }))
}

/// Picks the proxy for the target protocol: `HTTP(S)_PROXY` first, then `ALL_PROXY`.
fn protocol_proxy_from_env(https: bool, lookup: impl Fn(&str) -> Option<String>) -> Option<String> {
    let protocol = if https {
        ["HTTPS_PROXY", "https_proxy"]
    } else {
        ["HTTP_PROXY", "http_proxy"]
    };
    [protocol[0], protocol[1], "ALL_PROXY", "all_proxy"]
        .into_iter()
        .find_map(|key| lookup(key).filter(|value| !value.trim().is_empty()))
}

fn matches_no_proxy(list: &str, host: &str, port: u16) -> bool {
    let host_lc = host.to_ascii_lowercase();
    let host_cmp = host_lc.trim_start_matches('[').trim_end_matches(']');
    for entry in list.split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        if entry == "*" {
            return true;
        }
        let (host_rule, port_rule) = if let Some(rest) = entry.strip_prefix('[')
            && let Some((bracketed, tail)) = rest.split_once(']')
        {
            (
                bracketed,
                tail.strip_prefix(':').and_then(|p| p.parse::<u16>().ok()),
            )
        } else {
            match entry.rsplit_once(':') {
                Some((h, p)) if !h.contains(':') && p.parse::<u16>().is_ok() => {
                    (h, p.parse::<u16>().ok())
                }
                _ => (entry, None),
            }
        };
        if port_rule.is_some_and(|rule| rule != port) {
            continue;
        }
        let rule = host_rule.trim_start_matches('.').to_ascii_lowercase();
        let rule_cmp = rule.trim_start_matches('[').trim_end_matches(']');
        if host_cmp == rule_cmp || host_cmp.ends_with(&format!(".{rule_cmp}")) {
            return true;
        }
    }
    false
}

async fn connect_proxy_tunnel(
    mut stream: TcpStream,
    host: &str,
    port: u16,
    auth: Option<&str>,
) -> io::Result<TcpStream> {
    let mut head = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n");
    if let Some(auth) = auth {
        head.push_str("Proxy-Authorization: ");
        head.push_str(auth);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    stream.flush().await?;

    // Read byte-by-byte so no TLS handshake bytes already sent by the proxy are buffered and lost.
    let mut total = 0usize;
    let mut status = String::new();
    let mut line = String::new();
    loop {
        let mut byte = [0u8; 1];
        let read = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut byte))
            .await
            .map_err(|_| io::Error::other("proxy CONNECT read timeout"))??;
        if read == 0 {
            return Err(io::Error::other("proxy closed the CONNECT tunnel"));
        }
        total += 1;
        if total > 16 * 1024 {
            return Err(io::Error::other("proxy CONNECT response headers too large"));
        }
        line.push(byte[0] as char);
        if byte[0] == b'\n' {
            let trimmed = line.trim();
            if status.is_empty() {
                status = trimmed.to_owned();
                if !status.starts_with("HTTP/1.1 200")
                    && !status.starts_with("HTTP/1.0 200")
                    && !status.starts_with("HTTP/2 200")
                {
                    return Err(io::Error::other(format!("proxy CONNECT failed: {status}")));
                }
            }
            let end_of_headers = trimmed.is_empty();
            line.clear();
            if end_of_headers {
                break;
            }
        }
    }
    Ok(stream)
}

async fn connect(settings: &AppSettings, uri: Uri) -> Result<TokioIo<ProxyStream>, BoxError> {
    let host = uri
        .host()
        .ok_or_else(|| io::Error::other("URL has no host"))?
        .to_owned();
    let https = uri.scheme() == Some(&http::uri::Scheme::HTTPS);
    let port = uri.port_u16().unwrap_or(if https { 443 } else { 80 });
    let proxy = resolve_proxy(settings, &host, port, https)?;
    let timeout = Duration::from_secs(settings.connect_timeout_secs.max(1));

    let proxied = proxy.is_some() && !https;
    let stream = tokio::time::timeout(timeout, async {
        match proxy {
            None => TcpStream::connect((host.as_str(), port)).await,
            Some(ep) => {
                let mut stream = TcpStream::connect((ep.host.as_str(), ep.port)).await?;
                if https {
                    stream = connect_proxy_tunnel(stream, &host, port, ep.auth.as_deref()).await?;
                }
                Ok(stream)
            }
        }
    })
    .await
    .map_err(|_| io::Error::other("connect timeout"))??;

    Ok(TokioIo::new(ProxyStream {
        io: Box::new(stream),
        proxied,
    }))
}

/// Routes `http://` (absolute-form through an HTTP proxy) and `https://` (CONNECT tunnel or
/// direct) before hyper-rustls wraps TLS around HTTPS streams.
#[derive(Clone)]
pub(crate) struct RoutingConnector {
    settings: AppSettings,
}

impl Service<Uri> for RoutingConnector {
    type Response = TokioIo<ProxyStream>;
    type Error = BoxError;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, uri: Uri) -> Self::Future {
        let settings = self.settings.clone();
        Box::pin(async move { connect(&settings, uri).await })
    }
}

pub(crate) fn build_client(settings: &AppSettings) -> Result<Client, String> {
    // Reuse a pooled client across requests until connection-relevant settings change.
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<(String, Client)>>> =
        std::sync::OnceLock::new();
    let key = format!(
        "{:?}|{}|{}|{}|{}|{}|{}",
        settings.proxy_mode,
        settings.proxy_url,
        settings.no_proxy,
        settings.ignore_ssl_errors,
        settings.client_cert_path,
        settings.client_key_path,
        settings.connect_timeout_secs,
    );
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(guard) = cache.lock()
        && let Some((cached_key, client)) = guard.as_ref()
        && *cached_key == key
    {
        return Ok(client.clone());
    }
    let cert_path = if settings.client_cert_path.is_empty() {
        None
    } else {
        Some(std::path::Path::new(&settings.client_cert_path))
    };
    let key_path = if settings.client_key_path.is_empty() {
        None
    } else {
        Some(std::path::Path::new(&settings.client_key_path))
    };
    let tls = crate::net::tls::client_config(settings.ignore_ssl_errors, cert_path, key_path)?;
    let resolver = Arc::new(DefaultServerNameResolver::default());
    let connector = HttpsConnector::new(
        RoutingConnector {
            settings: settings.clone(),
        },
        tls,
        false,
        resolver,
    );
    let mut builder = HyperClient::builder(TokioExecutor::new());
    builder.pool_idle_timeout(Duration::from_secs(10));
    let client = builder.build(connector);
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((key, client.clone()));
    }
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_specific_proxy_takes_precedence_over_all_proxy() {
        let lookup = |key: &str| match key {
            "ALL_PROXY" => Some("socks5://127.0.0.1:1080".to_owned()),
            "HTTP_PROXY" => Some("http://127.0.0.1:8080".to_owned()),
            _ => None,
        };
        assert_eq!(
            protocol_proxy_from_env(false, lookup).as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(
            protocol_proxy_from_env(true, lookup).as_deref(),
            Some("socks5://127.0.0.1:1080")
        );
    }

    #[test]
    fn no_proxy_matches_hosts_and_ports() {
        assert!(matches_no_proxy(
            "localhost, .internal, 127.0.0.1:8080",
            "localhost",
            80
        ));
        assert!(matches_no_proxy(
            "localhost, .internal",
            "api.internal",
            443
        ));
        assert!(!matches_no_proxy(
            "localhost, .internal",
            "notinternal",
            443
        ));
        assert!(matches_no_proxy("127.0.0.1:8080", "127.0.0.1", 8080));
        assert!(!matches_no_proxy("127.0.0.1:8080", "127.0.0.1", 80));
        assert!(matches_no_proxy("*", "example.com", 443));
        assert!(matches_no_proxy("[::1]:8080, .internal", "[::1]", 8080));
        assert!(matches_no_proxy("[::1]", "[::1]", 443));
        assert!(!matches_no_proxy("[::1]:8080", "[::1]", 80));
    }
}
