//! One identity and one list of paired clients for every streamer, so a
//! client paired with one needs nothing new when the owner takes another.

use std::{collections::HashSet, fs, io, path::{Path, PathBuf}, sync::Mutex};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use rand::RngCore;
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, KeyUsagePurpose, PKCS_RSA_SHA256, RsaKeySize};
use rustls::{crypto::aws_lc_rs, pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject}, sign::CertifiedKey};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::{StreamerError, kind::{Family, Places}};
use crate::{engine::lock, files};

const LONGEST_NAME: usize = 64;
const FAMILIES: [Family; 3] = [Family::Sunshine, Family::Usbridge, Family::Punktfunk];

fn to_base64<S: Serializer>(der: &[u8], to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(&BASE64_STANDARD.encode(der))
}

fn from_base64<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
    BASE64_STANDARD.decode(Option::<String>::deserialize(from)?.unwrap_or_default()).map_err(serde::de::Error::custom)
}

/// A client that may connect. The hash of its certificate is what it is known by.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Client {
    pub fingerprint: String,
    #[serde(rename = "uniqueid", skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Sunshine's "true" or "false".
    #[serde(skip_serializing_if = "String::is_empty")]
    enabled: String,
    #[serde(rename = "cert_der", serialize_with = "to_base64", deserialize_with = "from_base64")]
    certificate: Vec<u8>,
    /// What Sunshine calls it.
    #[serde(skip)]
    pub uuid: String,
}

impl Client {
    fn new(certificate: Vec<u8>) -> Self {
        Self { fingerprint: hex::encode(Sha256::digest(&certificate)), certificate, ..Default::default() }
    }

    /// When it made its certificate. Ours of this version are dated a year
    /// back, and have the time in microseconds as their number.
    pub fn since(&self) -> i64 {
        let Ok((_, certificate)) = x509_parser::parse_x509_certificate(&self.certificate) else { return 0 };
        let dated = certificate.validity().not_before.timestamp();
        let number = certificate.serial.to_string().parse::<i64>().unwrap_or_default() / 1_000_000;
        if (dated..=chrono::Utc::now().timestamp()).contains(&number) { number } else { dated }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    #[serde(deserialize_with = "list")]
    clients: Vec<Client>,
    /// Unpaired ones must not come back from the file of a streamer that did
    /// not run at the time.
    #[serde(deserialize_with = "list", skip_serializing_if = "Vec::is_empty")]
    removed: Vec<String>,
}

/// Go writes an empty list as `null`.
fn list<'de, D: Deserializer<'de>, T: Deserialize<'de>>(from: D) -> Result<Vec<T>, D::Error> {
    Ok(Option::deserialize(from)?.unwrap_or_default())
}

impl Book {
    /// Adds a client, or what was not known of it.
    fn learn(&mut self, new: Client) {
        let Some(known) = self.clients.iter_mut().find(|c| c.fingerprint == new.fingerprint) else { return self.clients.push(new) };
        for (have, new) in [(&mut known.id, new.id), (&mut known.name, new.name), (&mut known.enabled, new.enabled)] {
            if have.is_empty() {
                *have = new;
            }
        }
        if known.certificate.is_empty() {
            known.certificate = new.certificate;
        }
    }
}

struct Identity {
    certificate: String,
    key: String,
    /// Clients tell machines apart by it.
    uuid: String,
}

pub struct Trust {
    places: Places,
    lock: Mutex<()>,
}

impl Trust {
    pub fn new(places: Places) -> Self {
        Self { places, lock: Mutex::new(()) }
    }

    fn folder(&self) -> PathBuf {
        self.places.state.join("identity")
    }

    fn book(&self) -> Book {
        let Ok(text) = fs::read(self.folder().join("trusted_clients.json")) else { return Book::default() };
        serde_json::from_slice(&text).unwrap_or_else(|error| {
            tracing::warn!(target: "streamer", %error, "the list of paired clients is damaged; it is read from the streamers again");
            Book::default()
        })
    }

    fn save(&self, book: &mut Book) -> io::Result<()> {
        book.clients.sort_by(|a, b| a.fingerprint.cmp(&b.fingerprint));
        book.removed.sort();
        write(&self.folder().join("trusted_clients.json"), &serde_json::to_vec_pretty(book)?)
    }

    /// The identity clients know this computer by: an earlier streamer's, if
    /// there is one, or they would have to pair again.
    fn identity(&self) -> Result<Identity, StreamerError> {
        let folder = self.folder();
        let id = folder.join("server_uuid.txt");
        if let Some((certificate, key)) = pair(&folder.join("cert.pem"), &folder.join("key.pem")) {
            let mut uuid = text(&id);
            if uuid.is_empty() {
                uuid = new_uuid();
                write(&id, uuid.as_bytes())?;
            }
            return Ok(Identity { certificate, key, uuid });
        }
        let earlier = FAMILIES.into_iter().find_map(|family| {
            let (certificate, key) = identity_files(&self.places, family);
            let (certificate, key) = pair(&certificate, &key)?;
            let uuid = uuid_of(&self.places, family);
            Some(Identity { certificate, key, uuid: if uuid.is_empty() { new_uuid() } else { uuid } })
        });
        let identity = match earlier {
            Some(identity) => identity,
            None => new_identity()?,
        };
        write(&folder.join("cert.pem"), identity.certificate.as_bytes())?;
        write(&folder.join("key.pem"), identity.key.as_bytes())?;
        write(&id, identity.uuid.as_bytes())?;
        Ok(identity)
    }

    /// Gives every streamer the same identity and clients. Those paired while
    /// the agent did not look are taken over. Before a streamer starts, as it
    /// reads its files only then.
    pub fn reconcile(&self) -> Result<(), StreamerError> {
        let _lock = lock(&self.lock);
        let identity = self.identity()?;
        for family in FAMILIES {
            let (certificate, key) = identity_files(&self.places, family);
            write(&certificate, identity.certificate.as_bytes())?;
            write(&key, identity.key.as_bytes())?;
            match family {
                Family::Usbridge => write(&self.places.data(family).join("server_uuid.txt"), identity.uuid.as_bytes())?,
                Family::Punktfunk => write(&self.places.data(family).join("uniqueid"), identity.uuid.as_bytes())?,
                // It is in the file with the clients.
                Family::Sunshine => {}
            }
        }
        let mut book = self.book();
        for client in FAMILIES.into_iter().flat_map(|f| paired(&self.places, f)) {
            if !book.removed.contains(&client.fingerprint) {
                book.learn(client);
            }
        }
        self.hand_out(&mut book, &identity.uuid, None)
    }

    fn hand_out(&self, book: &mut Book, uuid: &str, except: Option<Family>) -> Result<(), StreamerError> {
        self.save(book)?;
        for family in FAMILIES.into_iter().filter(|f| Some(*f) != except) {
            write_paired(&self.places, family, uuid, &book.clients)?;
        }
        Ok(())
    }

    pub fn clients(&self, family: Family) -> Vec<Client> {
        let named = self.book().clients;
        let name = |c: &Client| named.iter().find(|n| n.fingerprint == c.fingerprint && !n.name.is_empty()).map(|n| n.name.clone());
        paired(&self.places, family).into_iter().map(|c| Client { name: name(&c).unwrap_or_else(|| c.name.clone()), ..c }).collect()
    }

    /// Takes the name a client has for its device. False while it is not paired.
    pub fn call(&self, fingerprint: &str, name: &str) -> io::Result<bool> {
        let name: String = name.chars().filter(|c| !c.is_control()).take(LONGEST_NAME).collect();
        let _lock = lock(&self.lock);
        let mut book = self.book();
        let Some(client) = book.clients.iter_mut().find(|c| c.fingerprint.eq_ignore_ascii_case(fingerprint)) else { return Ok(false) };
        if client.name != name.trim() {
            client.name = name.trim().to_owned();
            self.save(&mut book)?;
        }
        Ok(true)
    }

    pub fn fingerprints(&self, family: Family) -> HashSet<String> {
        self.clients(family).into_iter().map(|c| c.fingerprint).collect()
    }

    /// Hands a client that has just paired with one streamer to the others.
    /// False while there is none that was not there `before`.
    pub fn take_new(&self, family: Family, before: &HashSet<String>) -> Result<bool, StreamerError> {
        let _lock = lock(&self.lock);
        let new: Vec<_> = paired(&self.places, family).into_iter().filter(|c| !before.contains(&c.fingerprint)).collect();
        if new.is_empty() {
            return Ok(false);
        }
        let mut book = self.book();
        for client in new {
            book.removed.retain(|f| *f != client.fingerprint);
            book.learn(client);
        }
        self.hand_out(&mut book, &self.identity()?.uuid, Some(family))?;
        Ok(true)
    }

    /// Finds a client by whatever a streamer or the owner calls it.
    pub fn find(&self, family: Family, name: &str) -> Option<Client> {
        let is_it = |c: &Client| c.fingerprint.eq_ignore_ascii_case(name) || same_id(&c.id, name) || same_id(&c.uuid, name);
        self.clients(family).into_iter().find(is_it).or_else(|| self.book().clients.into_iter().find(is_it))
    }

    /// Unpairs for every streamer, also those that do not run.
    pub fn remove(&self, fingerprint: &str) -> Result<(), StreamerError> {
        let _lock = lock(&self.lock);
        let mut book = self.book();
        book.clients.retain(|c| c.fingerprint != fingerprint);
        if !book.removed.iter().any(|f| f == fingerprint) {
            book.removed.push(fingerprint.to_owned());
        }
        self.hand_out(&mut book, &self.identity()?.uuid, None)
    }
}

/// Streamers look at some files' times, so the same is not written again.
fn write(path: &Path, content: &[u8]) -> io::Result<()> {
    if fs::read(path).is_ok_and(|old| old == content) { Ok(()) } else { files::replace(path, content) }
}

fn text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default().trim().to_owned()
}

fn same_id(a: &str, b: &str) -> bool {
    let plain = |id: &str| id.replace('-', "").to_lowercase();
    !a.is_empty() && plain(a) == plain(b)
}

fn dashed(id: &str) -> String {
    if id.len() == 32 && id.is_ascii() { [&id[..8], &id[8..12], &id[12..16], &id[16..20], &id[20..]].join("-") } else { id.to_owned() }
}

fn is_uuid(id: &str) -> bool {
    id.len() == 36 && id.bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() })
}

fn new_uuid() -> String {
    let mut id = [0; 16];
    rand::thread_rng().fill_bytes(&mut id);
    id[6] = id[6] & 0x0f | 0x40;
    id[8] = id[8] & 0x3f | 0x80;
    dashed(&hex::encode_upper(id))
}

fn new_identity() -> Result<Identity, StreamerError> {
    // Moonlight knows no other kind of key.
    let key = KeyPair::generate_rsa_for(&PKCS_RSA_SHA256, RsaKeySize::_2048).map_err(|e| StreamerError::Identity(e.to_string()))?;
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, "USBridge");
    let mut form = CertificateParams::default();
    form.distinguished_name = name;
    form.not_before = rcgen::date_time_ymd(2024, 1, 1);
    form.not_after = rcgen::date_time_ymd(2049, 1, 1);
    form.key_usages = vec![KeyUsagePurpose::DigitalSignature, KeyUsagePurpose::KeyEncipherment];
    let certificate = form.self_signed(&key).map_err(|e| StreamerError::Identity(e.to_string()))?;
    Ok(Identity { certificate: certificate.pem(), key: key.serialize_pem(), uuid: new_uuid() })
}

fn identity_files(places: &Places, family: Family) -> (PathBuf, PathBuf) {
    let (certificate, key) = match family {
        Family::Usbridge => ("server_cert.pem", "server_key.pem"),
        Family::Sunshine => ("cert.pem", "pkey.pem"),
        Family::Punktfunk => ("cert.pem", "key.pem"),
    };
    let folder = places.data(family);
    (folder.join(certificate), folder.join(key))
}

fn uuid_of(places: &Places, family: Family) -> String {
    let folder = places.data(family);
    match family {
        Family::Usbridge => text(&folder.join("server_uuid.txt")),
        Family::Sunshine => sunshine_state(places)["root"]["uniqueid"].as_str().unwrap_or_default().to_uppercase(),
        Family::Punktfunk => dashed(&text(&folder.join("uniqueid")).replace('-', "")).to_uppercase(),
    }
}

/// A certificate and its key, if they are whole and belong together.
fn pair(certificate: &Path, key: &Path) -> Option<(String, String)> {
    let (certificate, key) = (fs::read_to_string(certificate).ok()?, fs::read_to_string(key).ok()?);
    let chain = vec![CertificateDer::from_pem_slice(certificate.as_bytes()).ok()?];
    CertifiedKey::from_der(chain, PrivateKeyDer::from_pem_slice(key.as_bytes()).ok()?, &aws_lc_rs::default_provider()).ok()?;
    Some((certificate, key))
}

fn to_pem(der: &[u8]) -> String {
    let body = BASE64_STANDARD.encode(der);
    let lines: Vec<_> = body.as_bytes().chunks(64).map(|l| std::str::from_utf8(l).expect("base64")).collect();
    format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", lines.join("\n"))
}

fn from_pem(pem: &str) -> Option<Vec<u8>> {
    CertificateDer::from_pem_slice(pem.as_bytes()).ok().map(|c| c.to_vec())
}

fn sunshine_file(places: &Places) -> PathBuf {
    places.data(Family::Sunshine).join("sunshine_state.json")
}

fn sunshine_state(places: &Places) -> Value {
    fs::read(sunshine_file(places)).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
}

/// One client in Sunshine's file.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Device {
    name: String,
    cert: String,
    uuid: String,
    enabled: String,
    /// What the client called itself, if Sunshine could not take that.
    #[serde(rename = "usbridge_client_id", skip_serializing_if = "String::is_empty")]
    client_id: String,
    #[serde(flatten)]
    other: Map<String, Value>,
}

fn paired(places: &Places, family: Family) -> Vec<Client> {
    match family {
        Family::Sunshine => {
            let devices = sunshine_state(places)["root"]["named_devices"].take();
            let Value::Array(devices) = devices else { return Vec::new() };
            devices.into_iter().filter_map(|d| {
                let device: Device = serde_json::from_value(d).ok()?;
                let id = if device.client_id.is_empty() { &device.uuid } else { &device.client_id }.clone();
                Some(Client { id, uuid: device.uuid, name: device.name, enabled: device.enabled, ..Client::new(from_pem(&device.cert)?) })
            }).collect()
        }
        Family::Usbridge => {
            let text = fs::read_to_string(places.data(family).join("trusted_clients.pem")).unwrap_or_default();
            text.split_inclusive("-----END CERTIFICATE-----").filter_map(|block| {
                let id = block.lines().filter_map(|l| l.trim().strip_prefix("# uniqueid:")).next_back().unwrap_or_default();
                Some(Client { id: id.to_owned(), ..Client::new(from_pem(block)?) })
            }).collect()
        }
        Family::Punktfunk => {
            let read = |name: &str| fs::read(places.data(family).join(name)).unwrap_or_default();
            let certificates: Vec<Vec<u8>> = serde_json::from_slice(&read("paired.json")).unwrap_or_default();
            let names: Map<String, Value> = serde_json::from_slice(&read("client-labels.json")).unwrap_or_default();
            certificates.into_iter().map(|der| {
                let client = Client::new(der);
                Client { name: names.get(&client.fingerprint).and_then(Value::as_str).unwrap_or_default().to_owned(), ..client }
            }).collect()
        }
    }
}

/// Sunshine wants a UUID of its own for each client, and Moonlight gives all
/// of them the same one.
fn sunshine_uuids(clients: &[Client]) -> Vec<String> {
    let ids: Vec<_> = clients.iter().map(|c| dashed(&c.id)).collect();
    clients.iter().zip(&ids).map(|(client, id)| {
        let alone = ids.iter().filter(|other| other.eq_ignore_ascii_case(id)).count() == 1;
        if is_uuid(id) && alone { id.clone() } else { dashed(&client.fingerprint[..32]) }
    }).collect()
}

fn write_paired(places: &Places, family: Family, uuid: &str, clients: &[Client]) -> Result<(), StreamerError> {
    let folder = places.data(family);
    match family {
        Family::Sunshine => {
            let mut state = sunshine_state(places);
            if !state.is_object() {
                state = json!({ "username": "sunshine", "salt": "", "password": "" });
            }
            if !state["root"].is_object() {
                state["root"] = json!({});
            }
            let old: Vec<Device> = serde_json::from_value(state["root"]["named_devices"].take()).unwrap_or_default();
            // What only Sunshine knows of a client, such as its rights, stays.
            let mut known: Vec<_> = old.into_iter().filter_map(|d| Some((Client::new(from_pem(&d.cert)?).fingerprint, d.other))).collect();
            let mut devices: Vec<_> = clients.iter().zip(sunshine_uuids(clients)).map(|(client, uuid)| Device {
                name: client.name.clone(),
                cert: to_pem(&client.certificate),
                client_id: if same_id(&client.id, &uuid) { String::new() } else { client.id.clone() },
                uuid,
                enabled: if client.enabled.is_empty() { "true".into() } else { client.enabled.clone() },
                other: known.iter_mut().find(|(f, _)| *f == client.fingerprint).map(|(_, other)| std::mem::take(other)).unwrap_or_default(),
            }).collect();
            devices.sort_by(|a, b| a.uuid.cmp(&b.uuid));
            state["root"]["uniqueid"] = uuid.into();
            state["root"]["named_devices"] = serde_json::to_value(devices).map_err(io::Error::from)?;
            write(&sunshine_file(places), &serde_json::to_vec_pretty(&state).map_err(io::Error::from)?)?;
        }
        Family::Usbridge => {
            let text: String = clients.iter().map(|c| format!("# uniqueid:{}\n{}", c.id, to_pem(&c.certificate))).collect();
            write(&folder.join("trusted_clients.pem"), text.as_bytes())?;
        }
        Family::Punktfunk => {
            let certificates: Vec<_> = clients.iter().map(|c| &c.certificate).collect();
            let names: Map<_, _> = clients.iter().filter(|c| !c.name.is_empty()).map(|c| (c.fingerprint.clone(), c.name.clone().into())).collect();
            write(&folder.join("paired.json"), &serde_json::to_vec(&certificates).map_err(io::Error::from)?)?;
            write(&folder.join("client-labels.json"), &serde_json::to_vec(&names).map_err(io::Error::from)?)?;
        }
    }
    Ok(())
}

/// Sunshine does not start with a damaged file.
pub fn put_damaged_aside(places: &Places) {
    let file = sunshine_file(places);
    if file.exists() && !sunshine_state(places).is_object() {
        let _ = fs::rename(&file, file.with_extension(format!("json.corrupt-{}", chrono::Utc::now().timestamp())));
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn places(folder: &Path) -> Places {
        Places { state: folder.join("state"), program: folder.join("program"), settings: folder.join("settings"), signalling: 0 }
    }

    fn certificate() -> String {
        rcgen::generate_simple_self_signed(vec!["client".into()]).unwrap().cert.pem()
    }

    /// As the USBridge Streamer writes it.
    pub fn pair_with_streamer(places: &Places, id: &str) -> String {
        let pem = certificate();
        let file = places.data(Family::Usbridge).join("trusted_clients.pem");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, fs::read_to_string(&file).unwrap_or_default() + &format!("# uniqueid:{id}\r\n{pem}")).unwrap();
        Client::new(from_pem(&pem).unwrap()).fingerprint
    }

    #[test]
    fn a_client_of_one_streamer_is_known_to_all() {
        let folder = tempfile::tempdir().unwrap();
        let places = places(folder.path());
        let trust = Trust::new(places.clone());
        let first = pair_with_streamer(&places, "0123456789ABCDEF");
        trust.reconcile().unwrap();
        let before = trust.fingerprints(Family::Usbridge);
        assert!(!trust.take_new(Family::Usbridge, &before).unwrap());
        // Every Moonlight has this same id.
        let second = pair_with_streamer(&places, "0123456789ABCDEF");
        assert!(trust.take_new(Family::Usbridge, &before).unwrap());
        for family in FAMILIES {
            assert_eq!(trust.fingerprints(family), [first.clone(), second.clone()].into(), "{family:?}");
        }
        let sunshine = trust.clients(Family::Sunshine);
        assert!(sunshine.iter().all(|c| is_uuid(&c.uuid) && c.id == "0123456789ABCDEF") && sunshine[0].uuid != sunshine[1].uuid);
        assert_eq!(trust.find(Family::Sunshine, &sunshine[0].uuid).unwrap().fingerprint, sunshine[0].fingerprint);

        trust.remove(&first).unwrap();
        // The streamer that ran wrote its file once more.
        fs::write(places.data(Family::Usbridge).join("trusted_clients.pem"), sunshine.iter().map(|c| to_pem(&c.certificate)).collect::<String>()).unwrap();
        trust.reconcile().unwrap();
        for family in FAMILIES {
            assert_eq!(trust.fingerprints(family), [second.clone()].into(), "{family:?}");
        }
    }

    #[test]
    fn a_client_tells_its_name() {
        let folder = tempfile::tempdir().unwrap();
        let places = places(folder.path());
        let trust = Trust::new(places.clone());
        assert!(!trust.call("ab12", "Phone").unwrap(), "nobody is paired");
        let one = pair_with_streamer(&places, "0123456789ABCDEF");
        let other = pair_with_streamer(&places, "0123456789ABCDEF");
        trust.reconcile().unwrap();
        assert!(trust.call(&one, " Anna's\n phone ").unwrap());
        for family in FAMILIES {
            let name = |of: &str| trust.find(family, of).unwrap().name;
            assert_eq!((name(&one).as_str(), name(&other).as_str()), ("Anna's phone", ""), "{family:?}");
        }
    }

    #[test]
    fn a_certificate_tells_when_it_was_made() {
        let made = |serial: u64| {
            let key = KeyPair::generate().unwrap();
            let mut form = CertificateParams::default();
            form.not_before = rcgen::date_time_ymd(2025, 1, 1);
            form.serial_number = Some(serial.into());
            Client::new(form.self_signed(&key).unwrap().der().to_vec()).since()
        };
        assert_eq!((made(1_750_000_000_000_000), made(7)), (1_750_000_000, 1_735_689_600));
        assert_eq!(Client::default().since(), 0);
    }

    #[test]
    fn all_have_one_identity_and_it_is_the_old_one() {
        let folder = tempfile::tempdir().unwrap();
        let places = places(folder.path());
        let old = new_identity().unwrap();
        let sunshine = places.data(Family::Sunshine);
        fs::create_dir_all(&sunshine).unwrap();
        fs::write(sunshine.join("cert.pem"), &old.certificate).unwrap();
        fs::write(sunshine.join("pkey.pem"), &old.key).unwrap();
        fs::write(sunshine.join("sunshine_state.json"), json!({ "username": "me", "root": { "uniqueid": "abc", "named_devices": [{ "name": "TV", "cert": certificate(), "uuid": "x", "perm": 7 }] } }).to_string()).unwrap();
        let trust = Trust::new(places.clone());
        trust.reconcile().unwrap();
        assert_eq!(fs::read_to_string(places.data(Family::Usbridge).join("server_cert.pem")).unwrap(), old.certificate);
        assert_eq!(text(&places.data(Family::Punktfunk).join("uniqueid")), "ABC");
        let state = sunshine_state(&places);
        assert_eq!((&state["username"], &state["root"]["named_devices"][0]["perm"]), (&"me".into(), &7.into()));
        assert_eq!(trust.clients(Family::Punktfunk)[0].name, "TV");
    }

    #[test]
    fn a_new_identity_is_one_moonlight_accepts() {
        let folder = tempfile::tempdir().unwrap();
        let trust = Trust::new(places(folder.path()));
        trust.reconcile().unwrap();
        let (certificate, _) = pair(&trust.folder().join("cert.pem"), &trust.folder().join("key.pem")).unwrap();
        assert!(from_pem(&certificate).unwrap().len() > 600, "an RSA key");
        assert!(is_uuid(&text(&trust.folder().join("server_uuid.txt"))));
        fs::write(sunshine_file(&trust.places), "{ half").unwrap();
        put_damaged_aside(&trust.places);
        assert!(!sunshine_file(&trust.places).exists());
    }
}
