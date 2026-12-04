use std::io::Read;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use rustls::{ClientConfig, RootCertStore};

/// Builds the rustls configuration used by every HTTPS request in the app.
///
/// Android does not ship the `rustls-platform-verifier` Kotlin component that
/// reqwest's default TLS backend expects, and Steam itself relies on the
/// bundled webpki roots (see `steam-vent`). Using the same root store keeps the
/// Linux and Android network behaviour identical.
pub fn tls_config() -> ClientConfig {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());

    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("aws-lc-rs supports the default TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    config
}

/// Shared blocking HTTP client for Steam Web API and store requests.
pub fn http_client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("SupBoost-Android-POC/0.1")
        .tls_backend_preconfigured(tls_config())
        .build()
        .map_err(|e| format!("HTTP client: {e}"))
}

/// Async HTTP client used by `steam-vent` server discovery.
fn async_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("SupBoost-Android-POC/0.1")
        .tls_backend_preconfigured(tls_config())
        .build()
        .map_err(|e| format!("Async HTTP client: {e}"))
}

/// Opens a TCP connection to a Steam CM host. This exercises DNS,
/// IPv4/IPv6 resolution and outbound TCP without pulling in the whole Steam
/// client yet.
pub fn tcp_probe(host: &str, port: u16) -> Result<String, String> {
    let target = format!("{host}:{port}");
    let addrs = target
        .to_socket_addrs()
        .map_err(|e| format!("DNS failed for {target}: {e}"))?;

    let mut last_error = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, Duration::from_secs(10)) {
            Ok(mut stream) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = [0_u8; 1];
                let read = stream.read(&mut buf);
                return Ok(format!(
                    "TCP connected to {addr} (read: {:?})",
                    read.map(|n| n)
                ));
            }
            Err(e) => last_error = Some(e),
        }
    }

    Err(format!(
        "TCP failed for {target}: {}",
        last_error
            .map(|e| e.to_string())
            .unwrap_or_else(|| "no address".to_string())
    ))
}

/// Discovers Steam CM servers and opens an anonymous WebSocket session.
///
/// This is the same transport path the real app uses: HTTPS discovery through
/// the Steam Web API, then `wss://<cm>/cmsocket/` with rustls/webpki roots and
/// the Steam protocol hello exchange.
pub fn steam_cm_probe() -> Result<String, String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Tokio runtime: {e}"))?;

    runtime.block_on(async {
        let web_client = async_http_client()?;
        let options =
            steam_vent::DiscoverOptions::default().with_web_client(web_client);
        let server_list = tokio::time::timeout(
            Duration::from_secs(20),
            steam_vent::ServerList::discover_with(options),
        )
        .await
        .map_err(|_| "Steam server discovery timed out".to_string())?
        .map_err(|e| format!("Steam server discovery: {e}"))?;

        let ws_servers = server_list.ws_servers();
        let first_server = ws_servers.first().cloned().unwrap_or_default();

        let connection = tokio::time::timeout(
            Duration::from_secs(20),
            steam_vent::Connection::anonymous(&server_list),
        )
        .await
        .map_err(|_| "Steam CM connection timed out".to_string())?
        .map_err(|e| format!("Steam CM connection: {e}"))?;

        let result = format!(
            "CM WebSocket OK: {} sunucu, ilk={}, cell={}, session={}",
            ws_servers.len(),
            first_server,
            connection.cell_id(),
            connection.session_id()
        );
        drop(connection);
        Ok(result)
    })
}

/// HTTPS smoke test using the same rustls/webpki stack that the Linux build
/// will use. Android must complete a real TLS handshake before we wire up
/// Steam login.
pub fn https_probe() -> Result<String, String> {
    let client = http_client()?;

    let response = client
        .get("https://api.steampowered.com/ISteamWebAPIUtil/GetServerInfo/v1/")
        .send()
        .map_err(|e| format!("HTTPS request: {e}"))?;

    let status = response.status();
    let body = response
        .text()
        .map_err(|e| format!("HTTPS body: {e}"))?;
    let preview: String = body.chars().take(160).collect();
    Ok(format!("HTTPS {status}: {preview}"))
}
