//! TLS client with SHA-256 certificate pinning for the phone -> PC client.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream as RustlsStream;
use tokio_rustls::TlsConnector;

use super::PcError;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);

pub type TlsStream = RustlsStream<TcpStream>;

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn normalize_fingerprint(fingerprint: &str) -> String {
    fingerprint
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn err(code: &str, message: impl Into<String>) -> PcError {
    PcError::new(code, message)
}

#[derive(Debug)]
struct PinnedVerifier {
    expected: Option<String>,
    captured: Arc<Mutex<Option<String>>>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl ServerCertVerifier for PinnedVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let fingerprint = sha256_hex(end_entity.as_ref());
        if let Ok(mut slot) = self.captured.lock() {
            *slot = Some(fingerprint.clone());
        }
        match &self.expected {
            None => Ok(ServerCertVerified::assertion()),
            Some(expected) if normalize_fingerprint(expected) == fingerprint => {
                Ok(ServerCertVerified::assertion())
            }
            Some(_) => Err(rustls::Error::General(
                "SupBoost: certificate fingerprint mismatch (possible MITM)".to_string(),
            )),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

pub async fn connect(
    host: &str,
    port: u16,
    expected: Option<String>,
) -> Result<(TlsStream, String), PcError> {
    let address = format!("{host}:{port}");
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(&address))
        .await
        .map_err(|_| err("timeout", format!("Connecting to {address} timed out")))?
        .map_err(|e| err("io", format!("Cannot connect to {address}: {e}")))?;
    let _ = tcp.set_nodelay(true);

    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let captured = Arc::new(Mutex::new(None::<String>));
    let verifier = Arc::new(PinnedVerifier {
        expected,
        captured: captured.clone(),
        provider: provider.clone(),
    });

    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| err("tls", format!("TLS configuration failed: {e}")))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    let connector = TlsConnector::from(Arc::new(config));
    let server_name = ServerName::try_from(host.to_string())
        .map_err(|e| err("tls", format!("Invalid host name {host}: {e}")))?;

    let stream = tokio::time::timeout(CONNECT_TIMEOUT, connector.connect(server_name, tcp))
        .await
        .map_err(|_| err("timeout", "TLS handshake timed out"))?
        .map_err(|e| {
            let text = format!("TLS handshake failed: {e}");
            if text.contains("fingerprint mismatch") {
                err("fingerprint", text)
            } else {
                err("tls", text)
            }
        })?;

    let fingerprint = captured
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .unwrap_or_default();
    if fingerprint.is_empty() {
        return Err(err("tls", "The server did not present a certificate"));
    }
    Ok((stream, fingerprint))
}
