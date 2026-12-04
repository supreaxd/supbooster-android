use std::sync::{Arc, OnceLock};
use std::time::Duration;

use reqwest::{Client, ClientBuilder};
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

/// A reqwest builder with the Android-compatible rustls backend installed.
pub fn builder() -> ClientBuilder {
    Client::builder().tls_backend_preconfigured(tls_config())
}

/// A blocking reqwest builder with the Android-compatible rustls backend.
pub fn blocking_builder() -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder().tls_backend_preconfigured(tls_config())
}

static CLIENT: OnceLock<Client> = OnceLock::new();
static BLOCKING_CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();

/// Shared async client with connection pooling.
pub fn get_client() -> &'static Client {
    CLIENT.get_or_init(|| {
        builder()
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(5))
            .pool_max_idle_per_host(10)
            .user_agent("SupBoost/0.1 (Android)")
            .build()
            .expect("failed to build the shared HTTP client")
    })
}

/// Shared blocking client used by notification webhooks and probes.
pub fn get_blocking_client() -> &'static reqwest::blocking::Client {
    BLOCKING_CLIENT.get_or_init(|| {
        blocking_builder()
            .timeout(Duration::from_secs(20))
            .user_agent("SupBoost/0.1 (Android)")
            .build()
            .expect("failed to build the shared blocking HTTP client")
    })
}
