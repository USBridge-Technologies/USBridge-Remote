use std::{fs, io::Write, path::{Path, PathBuf}, sync::{Arc, Mutex, PoisonError}};

use rcgen::{CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose, SerialNumber};
use rsa::{RsaPrivateKey, pkcs1::{DecodeRsaPrivateKey, EncodeRsaPrivateKey, LineEnding}, pkcs1v15::SigningKey, pkcs8::EncodePrivateKey, signature::{SignatureEncoding, Signer}};
use rustls::{
    ClientConfig, DigitallySignedStruct, SignatureScheme,
    client::{Resumption, danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier}},
    crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime, pem::PemObject},
};
use sha2::{Digest, Sha256};
use x509_parser::prelude::FromDer;

use super::GameStreamError;

/// The certificate streamers pair with. Kept in the same place and format as
/// the Go client's, so machines paired with it stay paired.
pub struct Identity {
    key: RsaPrivateKey,
    key_pem: String,
    pub(super) cert_pem: String,
    pub(super) cert_signature: Vec<u8>,
    pub(super) client_id: String,
    fingerprint: [u8; 32],
}

fn bad(error: impl std::fmt::Display) -> GameStreamError {
    GameStreamError::Identity(error.to_string())
}

impl Identity {
    /// Shared with the Go client, unless this one has a data folder of its own.
    pub fn shared_dir() -> Option<PathBuf> {
        if std::env::var_os("USBRIDGE_DATA_DIR").is_some() {
            return None;
        }
        Some(dirs::config_dir()?.join("usbridge-client").join("moonlight"))
    }

    /// An existing identity is only ever read: replacing it would unpair
    /// every machine.
    pub fn load_or_create(dir: &Path) -> Result<Self, GameStreamError> {
        let (key_path, cert_path) = (dir.join("client.key"), dir.join("client.pem"));
        if key_path.exists() && cert_path.exists() {
            return Self::from_pem(fs::read_to_string(key_path).map_err(bad)?, fs::read_to_string(cert_path).map_err(bad)?);
        }
        let identity = Self::generate()?;
        fs::create_dir_all(dir).map_err(bad)?;
        for (path, text) in [(key_path, &identity.key_pem), (cert_path, &identity.cert_pem)] {
            let mut options = fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            options.open(path).and_then(|mut f| f.write_all(text.as_bytes())).map_err(bad)?;
        }
        Ok(identity)
    }

    pub fn generate() -> Result<Self, GameStreamError> {
        let key = RsaPrivateKey::new(&mut rand::thread_rng(), 2048).map_err(bad)?;
        let pair = KeyPair::from_pem(&key.to_pkcs8_pem(LineEnding::LF).map_err(bad)?).map_err(bad)?;
        let mut params = CertificateParams::default();
        params.distinguished_name.push(DnType::CommonName, "NVIDIA GameStream Client");
        let now = chrono::Utc::now();
        params.serial_number = Some(SerialNumber::from(now.timestamp_micros().unsigned_abs()));
        let year = chrono::Datelike::year(&now);
        params.not_before = rcgen::date_time_ymd(year - 1, 1, 1);
        params.not_after = rcgen::date_time_ymd(year + 20, 1, 1);
        params.is_ca = IsCa::ExplicitNoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature, KeyUsagePurpose::KeyEncipherment];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
        let cert = params.self_signed(&pair).map_err(bad)?;
        Self::from_pem(key.to_pkcs1_pem(LineEnding::LF).map_err(bad)?.to_string(), cert.pem())
    }

    fn from_pem(key_pem: String, cert_pem: String) -> Result<Self, GameStreamError> {
        let key = RsaPrivateKey::from_pkcs1_pem(&key_pem).map_err(bad)?;
        let (_, pem) = x509_parser::pem::parse_x509_pem(cert_pem.as_bytes()).map_err(bad)?;
        let (_, cert) = x509_parser::certificate::X509Certificate::from_der(&pem.contents).map_err(bad)?;
        Ok(Self {
            key,
            key_pem,
            cert_signature: cert.signature_value.data.to_vec(),
            // Unique per certificate; some streamers refuse duplicate ids.
            client_id: hex::encode(&Sha256::digest(&pem.contents)[..16]),
            fingerprint: Sha256::digest(&pem.contents).into(),
            cert_pem,
        })
    }

    /// What an agent knows this client's certificate by.
    pub fn fingerprint(&self) -> String {
        hex::encode(self.fingerprint)
    }

    pub(super) fn sign(&self, data: &[u8]) -> Vec<u8> {
        SigningKey::<Sha256>::new(self.key.clone()).sign(data).to_vec()
    }

    pub(super) fn tls(&self, expected: Arc<Expected>) -> Result<ClientConfig, GameStreamError> {
        let cert = CertificateDer::from_pem_slice(self.cert_pem.as_bytes()).map_err(bad)?;
        let key = PrivateKeyDer::from_pem_slice(self.key_pem.as_bytes()).map_err(bad)?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut config = ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(bad)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned { provider, expected }))
            .with_client_auth_cert(vec![cert], key)
            .map_err(bad)?;
        // Sunshine answers a resumed session with a fatal alert.
        config.resumption = Resumption::disabled();
        Ok(config)
    }
}

/// The certificate a streamer has to show, and whether it showed another.
#[derive(Debug, Default)]
pub(super) struct Expected(Mutex<(Option<[u8; 32]>, bool)>);

impl Expected {
    pub(super) fn new(certificate: Option<[u8; 32]>) -> Self {
        Self(Mutex::new((certificate, false)))
    }

    pub(super) fn get(&self) -> Option<[u8; 32]> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    pub(super) fn set(&self, certificate: Option<[u8; 32]>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = (certificate, false);
    }

    /// Since the last time somebody asked.
    pub(super) fn met_a_stranger(&self) -> bool {
        std::mem::take(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner).1)
    }

    fn check(&self, certificate: &[u8]) -> bool {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_it = state.0 == Some(Sha256::digest(certificate).into());
        state.1 |= !is_it;
        is_it
    }
}

/// Streamers sign their own certificates, so there is no authority to ask:
/// it has to be the one that the PIN has proven.
#[derive(Debug)]
struct Pinned {
    provider: Arc<CryptoProvider>,
    expected: Arc<Expected>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(&self, shown: &CertificateDer, _: &[CertificateDer], _: &ServerName, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        if self.expected.check(shown) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::CertificateError::ApplicationVerificationFailure.into())
        }
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_persists() {
        crate::init_tls();
        let dir = tempfile::tempdir().unwrap();
        let first = Identity::load_or_create(dir.path()).unwrap();
        let second = Identity::load_or_create(dir.path()).unwrap();
        assert_eq!(first.client_id, second.client_id);
        assert_eq!((first.client_id.len(), first.cert_signature.len()), (32, 256));
        assert!(first.key_pem.starts_with("-----BEGIN RSA PRIVATE KEY-----"), "PKCS#1, as the Go client reads it");
        second.tls(Arc::default()).unwrap();
    }

    #[test]
    fn damaged_identity_is_an_error_not_a_replacement() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("client.key"), "x").unwrap();
        fs::write(dir.path().join("client.pem"), "y").unwrap();
        assert!(Identity::load_or_create(dir.path()).is_err());
        assert_eq!(fs::read_to_string(dir.path().join("client.key")).unwrap(), "x");
    }
}
