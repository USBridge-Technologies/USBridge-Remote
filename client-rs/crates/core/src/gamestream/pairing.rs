use std::time::Duration;

use aes::{Aes128, cipher::{BlockDecrypt, BlockEncrypt, KeyInit, generic_array::GenericArray}};
use rand::{Rng, RngCore};
use rsa::{RsaPublicKey, pkcs1v15::{Signature, VerifyingKey}, pkcs8::DecodePublicKey, signature::Verifier};
use sha2::{Digest, Sha256};
use x509_parser::prelude::FromDer;

use super::{GameStreamClient, GameStreamError};

/// The first request stays open until someone types the PIN on the host.
const PIN_TIMEOUT: Duration = Duration::from_secs(120);

pub fn generate_pin() -> String {
    format!("{:04}", rand::thread_rng().gen_range(0..10_000))
}

/// AES-128-ECB with zero padding, as GameStream pairing defines it.
struct PairCipher(Aes128);

impl PairCipher {
    fn new(salt: &[u8; 16], pin: &str) -> Self {
        let digest = Sha256::new().chain_update(salt).chain_update(pin).finalize();
        Self(Aes128::new(GenericArray::from_slice(&digest[..16])))
    }

    fn encrypt(&self, data: &[u8]) -> Vec<u8> {
        let mut out = data.to_vec();
        out.resize(data.len().next_multiple_of(16), 0);
        out.as_chunks_mut::<16>().0.iter_mut().for_each(|b| self.0.encrypt_block(GenericArray::from_mut_slice(b)));
        out
    }

    fn decrypt(&self, data: &[u8]) -> Vec<u8> {
        let mut out = data.to_vec();
        out.as_chunks_mut::<16>().0.iter_mut().for_each(|b| self.0.decrypt_block(GenericArray::from_mut_slice(b)));
        out
    }
}

fn random() -> [u8; 16] {
    let mut bytes = [0; 16];
    rand::thread_rng().fill_bytes(&mut bytes);
    bytes
}

struct ServerCert {
    key: RsaPublicKey,
    signature: Vec<u8>,
    fingerprint: [u8; 32],
}

impl ServerCert {
    fn parse(pem: &[u8]) -> Option<Self> {
        let (_, pem) = x509_parser::pem::parse_x509_pem(pem).ok()?;
        let (_, cert) = x509_parser::certificate::X509Certificate::from_der(&pem.contents).ok()?;
        Some(Self { key: RsaPublicKey::from_public_key_der(cert.public_key().raw).ok()?, signature: cert.signature_value.data.to_vec(), fingerprint: Sha256::digest(&pem.contents).into() })
    }

    /// Whether the server that signed knows the PIN: `secret` must hash to
    /// what it committed to, and be signed by this certificate's key.
    fn proves(&self, pairing_secret: &[u8], challenge: &[u8; 16], committed: &[u8]) -> bool {
        let Some((secret, signature)) = pairing_secret.split_at_checked(16) else { return false };
        let hash = Sha256::new().chain_update(challenge).chain_update(&self.signature).chain_update(secret).finalize();
        hash.as_slice() == committed
            && Signature::try_from(signature).is_ok_and(|s| VerifyingKey::<Sha256>::new(self.key.clone()).verify(secret, &s).is_ok())
    }
}

impl GameStreamClient {
    async fn pair_step(&self, params: &[(&str, &str)], answer: &str, failure: &'static str) -> Result<Vec<u8>, GameStreamError> {
        let mut all = vec![("devicename", "roth"), ("updateState", "1")];
        all.extend_from_slice(params);
        let xml = self.call(false, "/pair", &all, PIN_TIMEOUT).await?;
        if xml.text("paired")? != "1" {
            return Err(GameStreamError::Pairing(failure));
        }
        if answer.is_empty() {
            return Ok(Vec::new());
        }
        hex::decode(xml.text(answer)?).ok().filter(|b| !b.is_empty()).ok_or(GameStreamError::Pairing("the streamer is already pairing with another device"))
    }

    /// Pairs with a streamer that is being given the same PIN.
    pub async fn pair(&self, pin: &str) -> Result<(), GameStreamError> {
        let result = self.pair_steps(pin).await;
        if result.is_err() {
            self.forget().await;
        }
        result
    }

    /// Otherwise the streamer waits on this attempt and refuses the next.
    pub(super) async fn forget(&self) {
        let _ = self.call(false, "/unpair", &[], Duration::from_secs(5)).await;
    }

    async fn pair_steps(&self, pin: &str) -> Result<(), GameStreamError> {
        const WRONG_PIN: &str = "the PIN did not match";
        let salt = random();
        let cipher = PairCipher::new(&salt, pin);

        let (salt, cert) = (hex::encode(salt), hex::encode(&self.identity.cert_pem));
        let params = [("phrase", "getservercert"), ("salt", salt.as_str()), ("clientcert", &cert)];
        let server_pem = self.pair_step(&params, "plaincert", "the streamer refused to pair").await?;
        let server = ServerCert::parse(&server_pem).ok_or(GameStreamError::Pairing("the streamer's certificate is unreadable"))?;

        let challenge = random();
        let sent = hex::encode(cipher.encrypt(&challenge));
        let answer = cipher.decrypt(&self.pair_step(&[("clientchallenge", &sent)], "challengeresponse", WRONG_PIN).await?);
        let (Some(committed), Some(server_challenge)) = (answer.get(..32), answer.get(32..48)) else {
            return Err(GameStreamError::Malformed);
        };

        let secret = random();
        let hash = Sha256::new().chain_update(server_challenge).chain_update(&self.identity.cert_signature).chain_update(secret).finalize();
        let sent = hex::encode(cipher.encrypt(&hash));
        let proof = self.pair_step(&[("serverchallengeresp", &sent)], "pairingsecret", WRONG_PIN).await?;
        if !server.proves(&proof, &challenge, committed) {
            return Err(GameStreamError::Pairing(WRONG_PIN));
        }

        let sent = hex::encode([&secret[..], &self.identity.sign(&secret)].concat());
        self.pair_step(&[("clientpairingsecret", &sent)], "", WRONG_PIN).await?;

        // It knows the PIN, so this certificate is its own.
        let before = self.expected.get();
        self.expected.set(Some(server.fingerprint));
        let params = [("devicename", "roth"), ("updateState", "1"), ("phrase", "pairchallenge")];
        let done = self.call(true, "/pair", &params, Duration::from_secs(10)).await.and_then(|xml| xml.text("paired"));
        if !done.as_ref().is_ok_and(|paired| paired == "1") {
            self.expected.set(before);
            return Err(done.err().unwrap_or(GameStreamError::NotPaired));
        }
        self.machine.has(server.fingerprint);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::{gamestream::{Identity, Machine, Pins}, testing::{Reply, serve}};

    #[test]
    fn cipher_pads_with_zeros() {
        let cipher = PairCipher::new(&[1; 16], "1234");
        let sealed = cipher.encrypt(b"twenty bytes of text");
        assert_eq!(sealed.len(), 32);
        assert_eq!(cipher.decrypt(&sealed), b"twenty bytes of text\0\0\0\0\0\0\0\0\0\0\0\0");
    }

    #[test]
    fn pins_have_four_digits() {
        assert!((0..200).all(|_| generate_pin().len() == 4));
    }

    /// The streamer's side of the HTTP steps, with its own PIN.
    async fn pair_against(server_pin: &'static str) -> (Result<(), GameStreamError>, bool) {
        crate::init_tls();
        let server = Identity::generate().unwrap();
        let state = Mutex::new((None::<PairCipher>, [0u8; 16]));
        let client_proved = Arc::new(Mutex::new(false));
        let proved = client_proved.clone();
        let base = serve(move |r| {
            let url = url::Url::parse(&format!("http://x{}", r.path)).unwrap();
            let get = |n: &str| url.query_pairs().find(|(k, _)| k == n).map(|(_, v)| hex::decode(v.as_bytes()).unwrap_or_default());
            let mut state = state.lock().unwrap();
            let secret = [9u8; 16];
            let body = if let Some(salt) = get("salt") {
                state.0 = Some(PairCipher::new(&salt.try_into().unwrap(), server_pin));
                format!("<plaincert>{}</plaincert>", hex::encode(&server.cert_pem))
            } else if let Some(c) = get("clientchallenge") {
                let cipher = state.0.as_ref().unwrap();
                let hash = Sha256::new().chain_update(cipher.decrypt(&c)).chain_update(&server.cert_signature).chain_update(secret).finalize();
                format!("<challengeresponse>{}</challengeresponse>", hex::encode(cipher.encrypt(&[&hash[..], &[7u8; 16]].concat())))
            } else if get("serverchallengeresp").is_some() {
                format!("<pairingsecret>{}</pairingsecret>", hex::encode([&secret[..], &server.sign(&secret)].concat()))
            } else {
                *proved.lock().unwrap() |= get("clientpairingsecret").is_some_and(|s| s.len() == 16 + 256);
                String::new()
            };
            Reply::text(200, format!("<root status_code=\"200\"><paired>1</paired>{body}</root>"))
        })
        .await;
        let port = base.rsplit(':').next().unwrap().parse().unwrap();
        let client = GameStreamClient::new("127.0.0.1", crate::gamestream::Ports { http: port, https: 1 }, Arc::new(Identity::generate().unwrap()), Machine::new(Pins::in_memory(), None, "x")).unwrap();
        let result = client.pair("1234").await;
        let proved = *client_proved.lock().unwrap();
        (result, proved)
    }

    #[tokio::test]
    async fn right_pin_gets_through_to_the_tls_step() {
        // The test server has no TLS, so the last step cannot succeed.
        let (result, proved) = pair_against("1234").await;
        assert!(proved && matches!(result, Err(GameStreamError::Unreachable(_))), "{result:?}");
    }

    #[tokio::test]
    async fn a_server_that_does_not_know_the_pin_is_rejected() {
        let (result, proved) = pair_against("9999").await;
        assert!(!proved && matches!(result, Err(GameStreamError::Pairing(_))), "{result:?}");
    }
}
