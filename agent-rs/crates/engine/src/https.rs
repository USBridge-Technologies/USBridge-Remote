//! The certificate for clients that come by HTTPS. It is our own, so browsers
//! warn about it once; the files are those of the Go agent, for them not to
//! warn again.

use std::{fs, io, net::{IpAddr, Ipv4Addr}, path::PathBuf, sync::{Arc, Mutex}, time::Duration};

use chrono::{DateTime, Utc};
use rcgen::{BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose, SanType};
use rustls::{ServerConfig, crypto::aws_lc_rs, pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject}, server::{ClientHello, ResolvesServerCert}, sign::CertifiedKey};
use serde_json::json;
use tokio_rustls::TlsAcceptor;
use usbridge_agent_admin::types::Certificate;
use x509_parser::{extensions::GeneralName, prelude::{FromDer, X509Certificate}};

use crate::{Engine, config::apart, engine::lock, files, hwid, net};

const VALID: chrono::Duration = chrono::Duration::days(5 * 365);
const RENEW: chrono::Duration = chrono::Duration::days(30);
/// For a new address in the network to get into the certificate.
const LOOK: Duration = Duration::from_secs(10);

struct Own {
    key: Arc<CertifiedKey>,
    addresses: Vec<IpAddr>,
    until: DateTime<Utc>,
}

impl Own {
    fn read(certificate: &[u8], key: &[u8]) -> Option<Self> {
        let certificate = CertificateDer::from_pem_slice(certificate).ok()?;
        let key = aws_lc_rs::sign::any_supported_type(&PrivateKeyDer::from_pem_slice(key).ok()?).ok()?;
        let (addresses, until) = {
            let (_, seen) = X509Certificate::from_der(&certificate).ok()?;
            let names = seen.subject_alternative_name().ok()?.map(|n| n.value.general_names.as_slice()).unwrap_or_default();
            let address = |name: &GeneralName| match name {
                GeneralName::IPAddress(ip) => <[u8; 4]>::try_from(*ip).map(IpAddr::from).or_else(|_| <[u8; 16]>::try_from(*ip).map(IpAddr::from)).ok(),
                _ => None,
            };
            (names.iter().filter_map(address).collect(), DateTime::from_timestamp(seen.validity().not_after.timestamp(), 0)?)
        };
        let key = CertifiedKey::new(vec![certificate], key);
        key.keys_match().ok()?;
        Some(Self { key: Arc::new(key), addresses, until })
    }

    fn serves(&self, addresses: &[IpAddr]) -> bool {
        self.until - Utc::now() > RENEW && addresses.iter().all(|a| self.addresses.contains(a))
    }
}

fn make(addresses: &[IpAddr]) -> Result<(String, String), rcgen::Error> {
    let mut form = CertificateParams::default();
    form.distinguished_name.push(DnType::CommonName, "usbridge-agent");
    form.distinguished_name.push(DnType::OrganizationName, "USBridge");
    let now = std::time::SystemTime::now();
    form.not_before = (now - Duration::from_secs(3600)).into();
    form.not_after = (now + VALID.to_std().expect("in the future")).into();
    form.key_usages = vec![KeyUsagePurpose::DigitalSignature, KeyUsagePurpose::KeyCertSign];
    form.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    form.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    form.subject_alt_names = addresses.iter().copied().map(SanType::IpAddress).collect();
    let key = KeyPair::generate()?;
    Ok((form.self_signed(&key)?.pem(), key.serialize_pem()))
}

#[derive(Default)]
pub struct Certificates {
    folder: PathBuf,
    own: Mutex<Option<Own>>,
}

impl std::fmt::Debug for Certificates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Certificates")
    }
}

impl ResolvesServerCert for Certificates {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        lock(&self.own).as_ref().map(|own| own.key.clone())
    }
}

impl Certificates {
    pub fn new(folder: PathBuf) -> Self {
        let read = |name: &str| fs::read(folder.join(name)).unwrap_or_default();
        let own = Own::read(&read("self-cert.pem"), &read("self-key.pem"));
        Self { own: Mutex::new(own), folder }
    }

    pub fn acceptor(self: &Arc<Self>) -> TlsAcceptor {
        let mut config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider())).with_safe_default_protocol_versions().expect("the library's own").with_no_client_auth().with_cert_resolver(self.clone());
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        TlsAcceptor::from(Arc::new(config))
    }

    /// Makes another one if this computer has got an address that is not in it.
    fn cover(&self, addresses: &[IpAddr]) -> io::Result<()> {
        if lock(&self.own).as_ref().is_some_and(|own| own.serves(addresses)) {
            return Ok(());
        }
        let (certificate, key) = make(addresses).map_err(io::Error::other)?;
        let own = Own::read(certificate.as_bytes(), key.as_bytes()).ok_or_else(|| io::Error::other("the new certificate cannot be read"))?;
        // It serves also if it could not be kept.
        *lock(&self.own) = Some(own);
        tracing::info!(target: "https", ?addresses, "a new certificate");
        files::replace(&self.folder.join("self-key.pem"), key.as_bytes())?;
        files::replace(&self.folder.join("self-cert.pem"), certificate.as_bytes())
    }
}

impl Engine {
    /// What browsers are shown. Nothing without HTTPS.
    pub fn certificate(&self) -> Certificate {
        let expires_at = lock(&self.certificates.own).as_ref().map(|own| own.until).filter(|_| self.config().https());
        Certificate { expires_at, device_names_off: true, ..Certificate::default() }
    }

    pub(crate) fn renew_certificate(&self) {
        let addresses: Vec<IpAddr> = [Some(Ipv4Addr::LOCALHOST), net::lan_address(), self.tailnet_address()].into_iter().flatten().map(IpAddr::V4).collect();
        if let Err(error) = self.certificates.cover(&addresses) {
            tracing::warn!(target: "https", %error, "the certificate is not kept");
        }
    }

    pub(crate) async fn look_after_certificate(&self) {
        // Older versions gave this computer a name of ours in the DNS.
        let mut named = apart().is_none() && !hwid::get().is_empty();
        let mut looks = 0_u32;
        loop {
            if self.config().https() {
                self.renew_certificate();
            }
            if named && looks.is_multiple_of(30) {
                named = self.cloud.forget_name(hwid::get()).await.is_err();
            }
            looks = looks.wrapping_add(1);
            tokio::time::sleep(LOOK).await;
        }
    }
}

impl crate::cloud::Cloud {
    async fn forget_name(&self, machine: &str) -> Result<serde_json::Value, crate::cloud::CloudError> {
        self.ask(reqwest::Method::POST, "/v1/device/dns", "", Some(json!({ "hw_id": machine, "release": true }))).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_certificate_stays_until_an_address_is_missing() {
        let folder = tempfile::tempdir().unwrap();
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        let shown = |c: &Certificates| lock(&c.own).as_ref().unwrap().key.cert[0].clone();
        let certificates = Certificates::new(folder.path().into());
        certificates.cover(&[ip("127.0.0.1"), ip("192.168.1.4")]).unwrap();
        let first = shown(&certificates);

        let again = Certificates::new(folder.path().into());
        again.cover(&[ip("192.168.1.4")]).unwrap();
        assert_eq!(shown(&again), first);
        again.cover(&[ip("127.0.0.1"), ip("10.0.0.2")]).unwrap();
        assert_ne!(shown(&again), first);
        assert_eq!(lock(&again.own).as_ref().unwrap().addresses, [ip("127.0.0.1"), ip("10.0.0.2")]);

        // Half of a pair is no pair.
        fs::write(folder.path().join("self-key.pem"), make(&[]).unwrap().1).unwrap();
        assert!(lock(&Certificates::new(folder.path().into()).own).is_none());
    }

    #[tokio::test]
    async fn clients_come_by_https_until_it_is_off() {
        let folder = tempfile::tempdir().unwrap();
        let engine = crate::engine::tests::engine(folder.path());
        engine.renew_certificate();
        tokio::spawn(crate::serve::api(engine.clone()));
        let address = engine.secure_bound().wait_for(Option::is_some).await.unwrap().unwrap();
        // It is our own certificate: nobody vouches for it.
        let client = reqwest::Client::builder().danger_accept_invalid_certs(true).build().unwrap();
        let ask = async || client.get(format!("https://{address}/api/scripts/list")).send().await;
        assert_eq!(ask().await.unwrap().status(), 401);
        assert!(engine.certificate().expires_at.is_some());

        engine.listen_securely(address.port(), false).unwrap();
        engine.secure_bound().wait_for(Option::is_none).await.unwrap();
        assert!(engine.certificate().expires_at.is_none());
        assert!(reqwest::Client::builder().danger_accept_invalid_certs(true).build().unwrap().get(format!("https://{address}/")).send().await.is_err());
    }
}
