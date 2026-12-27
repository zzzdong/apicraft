//! rustls configuration with native root certificates, plus an explicit opt-in verifier that
//! ignores certificate chain and hostname errors, and optional mutual TLS (mTLS) client
//! certificates.

use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, Error as TlsError, SignatureScheme};

#[derive(Debug)]
struct NoVerify;

impl ServerCertVerifier for NoVerify {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        #[allow(deprecated)]
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Loads a PEM file containing one or more certificates (DER-encoded).
fn load_certs(path: &Path) -> Result<Vec<CertificateDer<'static>>, String> {
    let pem =
        fs::read_to_string(path).map_err(|err| format!("Read client cert '{path:?}': {err}"))?;
    let mut certs = Vec::new();
    for item in rustls_pemfile::certs(&mut Cursor::new(pem.as_bytes())) {
        certs.push(item.map_err(|err| format!("Parse client cert '{path:?}': {err}"))?);
    }
    if certs.is_empty() {
        return Err(format!("No certificates found in '{path:?}'"));
    }
    Ok(certs)
}

/// Loads a PEM file containing a private key (PKCS#1 RSA, PKCS#8, or SEC#1 EC).
fn load_private_key(path: &Path) -> Result<PrivateKeyDer<'static>, String> {
    let pem =
        fs::read_to_string(path).map_err(|err| format!("Read client key '{path:?}': {err}"))?;
    let mut keys: Vec<PrivateKeyDer<'static>> =
        rustls_pemfile::private_key(&mut Cursor::new(pem.as_bytes()))
            .map_err(|err| format!("Parse client key '{path:?}': {err}"))?
            .into_iter()
            .collect();
    keys.pop()
        .ok_or_else(|| format!("No private key found in '{path:?}'"))
}

pub(crate) fn client_config(
    ignore_ssl_errors: bool,
    client_cert_path: Option<&Path>,
    client_key_path: Option<&Path>,
) -> Result<Arc<ClientConfig>, String> {
    // ring is chosen over aws-lc-rs for a small, offline-friendly build.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|err| format!("TLS configuration: {err}"))?;

    // Build the certificate verifier (native roots or no-verify).
    let builder = if ignore_ssl_errors {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoVerify))
    } else {
        let loaded = rustls_native_certs::load_native_certs();
        let mut roots = rustls::RootCertStore::empty();
        for cert in loaded.certs {
            roots.add(cert).ok();
        }
        if roots.is_empty() && !loaded.errors.is_empty() {
            return Err(format!(
                "No native root certificates could be loaded: {:?}",
                loaded.errors
            ));
        }
        builder.with_root_certificates(roots)
    };

    // Optional mTLS: present a client certificate to servers that request one.
    let mut config = match (client_cert_path, client_key_path) {
        (Some(cert_path), Some(key_path)) => {
            let certs = load_certs(cert_path)?;
            let key = load_private_key(key_path)?;
            builder
                .with_client_auth_cert(certs, key)
                .map_err(|err| format!("TLS client certificate '{cert_path:?}': {err}"))?
        }
        (None, None) => builder.with_no_client_auth(),
        (Some(_), None) => {
            return Err(
                "Client certificate path is set but no private key path is provided.".to_owned(),
            );
        }
        (None, Some(_)) => {
            return Err(
                "Client private key path is set but no certificate path is provided.".to_owned(),
            );
        }
    };

    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}
