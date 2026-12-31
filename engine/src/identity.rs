//! This computer's cryptographic identity, and the TLS setup for Beam-to-Beam transfers.
//!
//! Every install makes one self-signed certificate. Its SHA-256 is the device's id: the
//! discovery broadcast only *claims* an id, and the TLS handshake proves it. Trust is
//! stored against that id, never against a name, because anyone can pick any name.

use std::io;
use std::path::Path;
use std::sync::Arc;

use ring::digest;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    ClientConfig, DigitallySignedStruct, DistinguishedName, ServerConfig, SignatureScheme,
};

const CERT_FILE: &str = "identity-cert.der";
const KEY_FILE: &str = "identity-key.der";

pub struct Identity {
    cert: CertificateDer<'static>,
    key: PrivatePkcs8KeyDer<'static>,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn fingerprint(cert: &CertificateDer<'_>) -> String {
    hex(digest::digest(&digest::SHA256, cert.as_ref()).as_ref())
}

/// Whether `id` has the shape of a fingerprint made by [`fingerprint`].
pub fn is_fingerprint(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Writes a file that only its owner can read. Whoever reads it meanwhile, or after a power
/// cut, finds the old content or the new, never half of it.
pub fn write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Someone may keep the real file elsewhere, with a link to it here.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut mark = [0u8; 6];
    getrandom::fill(&mut mark).map_err(|e| io::Error::other(e.to_string()))?;
    let part = path.with_extension(format!("{}.part", hex(&mark)));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&part)?;
    let mut done = file.write_all(data).and_then(|()| file.sync_all());
    drop(file);
    if done.is_ok() {
        done = std::fs::rename(&part, &path);
        // Windows refuses while another program has the file open, for a virus check perhaps.
        for _ in 0..20 {
            if !cfg!(windows) || done.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
            done = std::fs::rename(&part, &path);
        }
    }
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

impl Identity {
    pub fn generate() -> io::Result<Self> {
        let key = rcgen::KeyPair::generate().map_err(io::Error::other)?;
        let mut params = rcgen::CertificateParams::new(Vec::new()).map_err(io::Error::other)?;
        params.distinguished_name = rcgen::DistinguishedName::new();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Beam");
        let cert = params.self_signed(&key).map_err(io::Error::other)?;
        Ok(Self {
            cert: cert.der().clone(),
            key: PrivatePkcs8KeyDer::from(key.serialize_der()),
        })
    }

    pub fn load_or_generate(dir: &Path) -> io::Result<Self> {
        let (cert_path, key_path) = (dir.join(CERT_FILE), dir.join(KEY_FILE));
        if let (Ok(cert), Ok(key)) = (std::fs::read(&cert_path), std::fs::read(&key_path)) {
            let id = Self {
                cert: CertificateDer::from(cert),
                key: PrivatePkcs8KeyDer::from(key),
            };
            // A damaged or mismatched pair would otherwise break every transfer for good.
            if id.server_config().is_ok() {
                return Ok(id);
            }
        }
        let id = Self::generate()?;
        write_private(&key_path, id.key.secret_pkcs8_der())?;
        write_private(&cert_path, id.cert.as_ref())?;
        Ok(id)
    }

    pub fn fingerprint(&self) -> String {
        fingerprint(&self.cert)
    }

    fn key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(self.key.clone_key())
    }

    pub fn server_config(&self) -> io::Result<Arc<ServerConfig>> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ServerConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(io::Error::other)?
            .with_client_cert_verifier(Arc::new(AnyKey(provider)))
            .with_single_cert(vec![self.cert.clone()], self.key())
            .map_err(io::Error::other)?;
        Ok(Arc::new(config))
    }

    pub fn client_config(&self) -> io::Result<Arc<ClientConfig>> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(io::Error::other)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyKey(provider)))
            .with_client_auth_cert(vec![self.cert.clone()], self.key())
            .map_err(io::Error::other)?;
        Ok(Arc::new(config))
    }
}

/// Accepts any certificate, but still requires proof that the peer holds its key. The
/// caller then compares the fingerprint with the device it meant to talk to.
#[derive(Debug)]
struct AnyKey(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyKey {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

impl ClientCertVerifier for AnyKey {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// The sender commits to its random number before it sees the receiver's, so nobody
/// sitting between the two can search for numbers that give both screens the same code.
pub fn commitment(nonce: &str) -> String {
    hex(digest::digest(&digest::SHA256, format!("beam3-commit|{nonce}").as_bytes()).as_ref())
}

/// The six digits both screens show the first time two computers meet.
pub fn pairing_code(
    sender_id: &str,
    receiver_id: &str,
    sender_nonce: &str,
    receiver_nonce: &str,
) -> String {
    let d = digest::digest(
        &digest::SHA256,
        format!("beam3-code|{sender_id}|{receiver_id}|{sender_nonce}|{receiver_nonce}").as_bytes(),
    );
    let mut n = [0u8; 8];
    n.copy_from_slice(&d.as_ref()[..8]);
    format!("{:06}", u64::from_be_bytes(n) % 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_survives_a_restart_and_replaces_a_damaged_one() {
        let dir = tempfile::tempdir().unwrap();
        let a = Identity::load_or_generate(dir.path()).unwrap().fingerprint();
        assert!(is_fingerprint(&a));
        assert_eq!(a, Identity::load_or_generate(dir.path()).unwrap().fingerprint());
        std::fs::write(dir.path().join(KEY_FILE), b"junk").unwrap();
        let b = Identity::load_or_generate(dir.path()).unwrap();
        assert_ne!(a, b.fingerprint());
        assert!(b.client_config().is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn the_private_key_is_readable_by_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        Identity::load_or_generate(dir.path()).unwrap();
        let mode = std::fs::metadata(dir.path().join(KEY_FILE)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn pairing_code_depends_on_every_input() {
        let base = pairing_code("a", "b", "1", "2");
        assert_eq!(base.len(), 6);
        assert_eq!(base, pairing_code("a", "b", "1", "2"));
        for other in [
            pairing_code("x", "b", "1", "2"),
            pairing_code("a", "x", "1", "2"),
            pairing_code("a", "b", "x", "2"),
            pairing_code("a", "b", "1", "x"),
        ] {
            assert_ne!(base, other);
        }
    }
}
