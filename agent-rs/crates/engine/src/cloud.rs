//! What the agent asks on the internet: the USBridge server for licenses and
//! its own streamer, and GitHub for the open-source ones.

use std::{env::consts::{ARCH, OS}, time::Duration};

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::{Engine, engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD}};
use chrono::Utc;
use reqwest::{Client, Method, StatusCode};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use usbridge_agent_admin::types::{self, License};

use usbridge_agent_host::about::about;

use crate::{access::verify::BACKEND_KEY, streamer::kind::Kind};

/// For an answer, not for a whole download.
const PATIENCE: Duration = Duration::from_secs(10);
/// A download may take long, but not stand still.
const STALLED: Duration = Duration::from_secs(30);
const LARGEST_ANSWER: usize = 4 << 20;
const MANIFEST: &str = "manifest.json";
const OWN_LIST: &str = "manifest-agent.json";
const OWN_NEWS: &str = "whatsnew-agent.json";

#[derive(Debug, thiserror::Error)]
pub enum CloudError {
    #[error("this computer has no identity a license could be tied to")]
    NoMachine,
    #[error("no connection to the server: {0}")]
    Unreachable(String),
    #[error("{0}")]
    Refused(String),
    #[error("the server's answer makes no sense")]
    Unclear,
    #[error("{0} is not signed by USBridge")]
    Forged(&'static str),
    #[error("{0} is not made for this computer")]
    NotForHere(&'static str),
    #[error("the newest release is without {0}")]
    Missing(&'static str),
}

impl From<reqwest::Error> for CloudError {
    fn from(error: reqwest::Error) -> Self {
        // Addresses may hold secrets.
        Self::Unreachable(reason(&error.without_url()))
    }
}

/// An error says little without what caused it.
fn reason(error: &dyn std::error::Error) -> String {
    let mut last = error;
    while let Some(source) = last.source() {
        last = source;
    }
    last.to_string()
}

type Result<T, E = CloudError> = std::result::Result<T, E>;

/// Where everything comes from, and whose signature counts.
#[derive(Debug, Clone)]
pub struct Sources {
    pub backend: String,
    pub backend_key: String,
    /// Has `latest/download/` and `download/<tag>/`.
    pub releases: String,
    pub release_list: String,
    pub release_key: String,
    /// The same for the agent itself, which the same key signs.
    pub own_releases: String,
    pub own_list: String,
    /// Signs the USBridge Streamer.
    pub streamer_key: String,
}

impl Default for Sources {
    fn default() -> Self {
        Self {
            backend: "https://usbridge-entitlement.fatkulinamir80.workers.dev".into(),
            backend_key: BACKEND_KEY.into(),
            releases: "https://github.com/USBridge-Technologies/Streamers-Forks/releases/".into(),
            release_list: "https://api.github.com/repos/USBridge-Technologies/Streamers-Forks/releases?per_page=30".into(),
            own_releases: "https://github.com/USBridge-Technologies/USBridge-Remote/releases/".into(),
            own_list: "https://api.github.com/repos/USBridge-Technologies/USBridge-Remote/releases?per_page=15".into(),
            release_key: "k2g7jRSwmzq8DzLAxVIr9ztQ/w8P3uAkxiHy7zRlgl8=".into(),
            streamer_key: "ixB/m3G9UgxUrhQd2rVRzTBDvA/x9NjT1yTmUbUQl+0=".into(),
        }
    }
}

impl Sources {
    /// Nothing can be reached.
    pub fn none() -> Self {
        Self { backend: String::new(), backend_key: String::new(), releases: String::new(), release_list: String::new(), release_key: String::new(), own_releases: String::new(), own_list: String::new(), streamer_key: String::new() }
    }
}

fn is_signed(key: &str, message: &[u8], signature: &[u8]) -> bool {
    B64.decode(key).is_ok_and(|key| UnparsedPublicKey::new(&ED25519, key).verify(message, signature).is_ok())
}

/// What a license says.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Claims {
    provider: String,
    sub: String,
    #[serde(default)]
    pub tier: String,
    #[serde(rename = "exp")]
    pub ends: i64,
}

impl Claims {
    pub fn read(token: &str, key: &str, machine: &str) -> Option<Self> {
        let (payload, signature) = token.trim().strip_prefix("usbent1.")?.split_once('.')?;
        let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
        if !is_signed(key, payload.as_bytes(), &signature) {
            return None;
        }
        let claims: Self = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
        (["desktop-device", "desktop-trial"].contains(&claims.provider.as_str()) && !machine.is_empty() && claims.sub == machine && claims.counts()).then_some(claims)
    }

    pub fn counts(&self) -> bool {
        Utc::now().timestamp() < self.ends
    }

    pub fn is_paid(&self) -> bool {
        self.counts() && ["pro", "enterprise"].contains(&self.tier.as_str())
    }
}

#[derive(Debug, Deserialize)]
pub struct Issued {
    /// `free`, `pro` or `enterprise`.
    pub status: String,
    #[serde(rename = "license")]
    pub token: String,
}

#[derive(Debug, Deserialize)]
pub struct Login {
    pub code: String,
    #[serde(rename = "verification_url")]
    pub page: String,
}

#[derive(Debug, Deserialize)]
pub struct LoginState {
    pub status: String,
    #[serde(default)]
    pub email: String,
    #[serde(default, rename = "account_token")]
    pub token: String,
}

/// Servers that carry a stream where there is no direct way.
#[derive(Debug, Deserialize)]
pub struct Turn {
    #[serde(rename = "iceServers")]
    pub servers: TurnServers,
    #[serde(default)]
    pub expires_in: i64,
}

#[derive(Debug, Deserialize)]
pub struct TurnServers {
    pub urls: Vec<String>,
    pub username: String,
    pub credential: String,
}

/// A streamer to download.
#[derive(Debug, Clone)]
pub struct Release {
    pub kind: Kind,
    pub version: String,
    pub file: String,
    pub url: String,
    pub sha256: String,
    /// The signed list this came from.
    pub signed: Option<SignedList>,
}

#[derive(Debug, Clone)]
pub struct SignedList {
    pub text: Vec<u8>,
    pub signature: Vec<u8>,
}

/// The agent for this computer.
#[derive(Debug, Clone)]
pub struct OwnRelease {
    pub version: String,
    pub tag: Option<String>,
    pub file: Release,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OwnFile {
    pub asset: String,
    pub sha256: String,
}

/// The signed list of what a release of the agent consists of.
#[derive(Debug, Deserialize)]
pub struct OwnList {
    app: String,
    pub version: String,
    platforms: std::collections::BTreeMap<String, OwnFile>,
}

impl OwnList {
    pub fn read(text: &[u8], signature: &[u8], key: &str) -> Result<Self> {
        let raw = B64.decode(signature.trim_ascii()).unwrap_or_default();
        if !is_signed(key, text, &raw) {
            return Err(CloudError::Forged("the new version of the agent"));
        }
        serde_json::from_slice(text).ok().filter(|list: &Self| list.app == "agent").ok_or(CloudError::Unclear)
    }

    /// What the list calls this kind of computer.
    pub fn platform() -> String {
        let system = if OS == "macos" { "darwin" } else { OS };
        format!("{system}-{}", match ARCH { "x86_64" => "amd64", "aarch64" => "arm64", other => other })
    }

    pub fn file(&self) -> Result<&OwnFile> {
        self.platforms.get(&Self::platform()).ok_or(CloudError::NotForHere("the new version of the agent"))
    }
}

/// The file of a streamer for this computer.
pub fn asset(kind: Kind) -> Option<&'static str> {
    Some(match (kind, OS, ARCH) {
        (Kind::Usbridge, "windows", "x86_64" | "aarch64") => "usbridge-streamer.zip",
        (Kind::Usbridge, "linux", "x86_64") | (Kind::Usbridge, "macos", "aarch64") => "usbridge-streamer.tar.gz",
        (Kind::Sunshine, "windows", "x86_64") => "Sunshine-Windows-x86_64-portable.zip",
        (Kind::Sunshine, "linux", "x86_64") => "Sunshine-Linux-x86_64.tar.gz",
        (Kind::Sunshine, "macos", "aarch64") => "Sunshine-macOS-arm64.dmg",
        (Kind::Vibepollo, "windows", "x86_64") => "Vibepollo-Windows-x86_64-portable.zip",
        (Kind::Vibepollo, "linux", "x86_64") => "Vibepollo-Linux-x86_64.tar.gz",
        (Kind::Rubylight, "windows", "x86_64") => "Rubylight-Windows-x64-portable.zip",
        (Kind::Punktfunk, "windows", "x86_64") => "punktfunk-host-Windows-x64.zip",
        (Kind::Punktfunk, "linux", "x86_64") => "punktfunk-host-Linux-x86_64.tar.gz",
        _ => return None,
    })
}

/// How the USBridge server calls this kind of computer.
fn platform() -> String {
    format!("{OS}-{}", if OS == "macos" && ARCH == "aarch64" || OS == "windows" && ARCH == "aarch64" { "arm64" } else { ARCH })
}

#[derive(Clone)]
pub struct Cloud {
    pub sources: Sources,
    pub http: Client,
}

impl Cloud {
    pub fn new(sources: Sources) -> Self {
        // The real servers must not lead to a place without encryption.
        let secure = !sources.backend.starts_with("http:");
        let http = Client::builder().https_only(secure).connect_timeout(PATIENCE).read_timeout(STALLED).user_agent(concat!("usbridge-agent/", env!("CARGO_PKG_VERSION")));
        Self { http: http.build().expect("a client without files of its own"), sources }
    }

    pub(crate) async fn ask<T: DeserializeOwned>(&self, method: Method, path: &str, bearer: &str, body: Option<Value>) -> Result<T> {
        let mut request = self.http.request(method, format!("{}{path}", self.sources.backend)).timeout(PATIENCE);
        if !bearer.is_empty() {
            request = request.bearer_auth(bearer);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let answer = request.send().await?;
        let status = answer.status();
        let body = limited(answer).await?;
        if status == StatusCode::OK {
            return serde_json::from_slice(&body).map_err(|_| CloudError::Unclear);
        }
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Refusal {
            error: String,
            message: String,
        }
        let refusal: Refusal = serde_json::from_slice(&body).unwrap_or_default();
        let why = [refusal.error, refusal.message].into_iter().find(|w| !w.is_empty()).unwrap_or_else(|| format!("the server answered {status}"));
        Err(CloudError::Refused(why.chars().take(300).collect()))
    }

    fn machine(id: &str) -> Result<Value> {
        if id.is_empty() { Err(CloudError::NoMachine) } else { Ok(json!({ "hw_id": id })) }
    }

    // Licenses.

    /// What this computer has now: something paid, a trial, or the free plan.
    pub async fn license(&self, machine: &str) -> Result<Issued> {
        self.ask(Method::POST, "/v1/desktop-license/refresh", "", Some(Self::machine(machine)?)).await
    }

    /// The page to pay at.
    pub async fn checkout(&self, machine: &str, tier: &str) -> Result<String> {
        #[derive(Deserialize)]
        struct Page {
            url: String,
        }
        let mut body = Self::machine(machine)?;
        body["tier"] = tier.into();
        web_page(self.ask::<Page>(Method::POST, "/v1/desktop-billing/checkout", "", Some(body)).await?.url)
    }

    pub async fn turn(&self, machine: &str) -> Result<Turn> {
        self.ask(Method::POST, "/v1/webrtc/turn-credentials", "", Some(Self::machine(machine)?)).await
    }

    // The owner's account.

    pub async fn start_login(&self) -> Result<Login> {
        let about = tokio::task::spawn_blocking(about).await.unwrap_or_default();
        let login: Login = self.ask(Method::POST, "/v1/account/login/start", "", Some(json!({ "device_info": about }))).await?;
        web_page(login.page.clone()).map(|_| login)
    }

    pub async fn login_state(&self, code: &str) -> Result<LoginState> {
        let code: String = url::form_urlencoded::byte_serialize(code.as_bytes()).collect();
        self.ask(Method::GET, &format!("/v1/account/login/poll?code={code}"), "", None).await
    }

    pub async fn licenses(&self, account: &str) -> Result<Vec<License>> {
        #[derive(Deserialize)]
        struct List {
            licenses: Option<Vec<License>>,
        }
        Ok(self.ask::<List>(Method::GET, "/manage/api/licenses?kind=desktop", account, None).await?.licenses.unwrap_or_default())
    }

    /// Moves a license to this computer.
    pub async fn move_license(&self, account: &str, from: &str, machine: &str) -> Result<()> {
        Self::machine(machine)?;
        self.ask::<Value>(Method::POST, "/manage/api/rebind", account, Some(json!({ "identifier": from, "new_hw_id": machine }))).await.map(drop)
    }

    // Streamers.

    pub async fn newest(&self, kind: Kind, test: bool, license: &str) -> Result<Release> {
        let file = asset(kind).ok_or(CloudError::NotForHere(kind.title()))?;
        if kind == Kind::Usbridge { self.own("rustshine", file, test, license).await } else { self.open_source(kind, file, test).await }
    }

    /// The program that takes USB devices, for this computer.
    pub async fn usb_broker(&self, license: &str) -> Result<Release> {
        self.own("usb-broker", if cfg!(windows) { "usb-broker.zip" } else { "usb-broker.tar.gz" }, false, license).await
    }

    async fn own(&self, app: &str, file: &str, test: bool, license: &str) -> Result<Release> {
        #[derive(Deserialize)]
        struct Download {
            download_url: String,
            sha256: String,
            #[serde(default)]
            version: String,
            #[serde(default)]
            manifest_b64: String,
            #[serde(default)]
            manifest_sig: String,
        }
        let path = format!("/v1/download/{app}?platform={}{}", platform(), if test { "&channel=test" } else { "" });
        let found: Download = self.ask(Method::GET, &path, license, None).await?;
        // Only the program that lets it see the screen on Linux needs it.
        let signed = B64.decode(&found.manifest_b64).ok().filter(|text| {
            let signature = B64.decode(found.manifest_sig.trim()).unwrap_or_default();
            is_signed(&self.sources.streamer_key, text, &signature) && lists(text, &found.sha256)
        });
        Ok(Release {
            kind: Kind::Usbridge,
            version: found.version,
            file: file.into(),
            url: found.download_url,
            sha256: found.sha256,
            signed: signed.map(|text| SignedList { text, signature: found.manifest_sig.into_bytes() }),
        })
    }

    async fn open_source(&self, kind: Kind, file: &str, test: bool) -> Result<Release> {
        #[derive(Deserialize)]
        struct Asset {
            sha256: String,
        }
        #[derive(Deserialize)]
        struct Manifest {
            app: String,
            version: String,
            assets: std::collections::BTreeMap<String, Asset>,
        }
        let folder = if test { self.newest_test(file).await? } else { format!("{}latest/download/", self.sources.releases) };
        let text = self.get(&format!("{folder}{MANIFEST}")).await?;
        let signature = self.get(&format!("{folder}{MANIFEST}.sig")).await?;
        let raw = B64.decode(signature.trim_ascii()).unwrap_or_default();
        if !is_signed(&self.sources.release_key, &text, &raw) {
            return Err(CloudError::Forged("the list of streamers"));
        }
        let manifest: Manifest = serde_json::from_slice(&text).map_err(|_| CloudError::Unclear)?;
        // The same key signs the agent's own updates.
        if manifest.app != "streamers-forks" {
            return Err(CloudError::Unclear);
        }
        let sha256 = manifest.assets.get(file).ok_or(CloudError::Missing(kind.title()))?.sha256.clone();
        Ok(Release { kind, version: manifest.version, file: file.into(), url: format!("{folder}{file}"), sha256, signed: Some(SignedList { text, signature }) })
    }

    /// The newest release that has the file, a test or not.
    async fn newest_test(&self, file: &str) -> Result<String> {
        #[derive(Deserialize)]
        struct Asset {
            name: String,
        }
        #[derive(Deserialize)]
        struct Listed {
            tag_name: String,
            #[serde(default)]
            draft: bool,
            #[serde(default)]
            assets: Vec<Asset>,
        }
        let list: Vec<Listed> = serde_json::from_slice(&self.get(&self.sources.release_list).await?).map_err(|_| CloudError::Unclear)?;
        let signature = format!("{MANIFEST}.sig");
        let whole = |r: &&Listed| !r.draft && [file, MANIFEST, &signature].iter().all(|name| r.assets.iter().any(|a| a.name == *name));
        let found = list.iter().find(whole).ok_or(CloudError::Missing("this streamer"))?;
        Ok(format!("{}download/{}/", self.sources.releases, found.tag_name))
    }

    // The agent itself.

    /// All there are, tests too, in no order.
    pub async fn own_releases(&self) -> Result<Vec<types::Release>> {
        #[derive(Deserialize)]
        struct Listed {
            tag_name: String,
            #[serde(default)]
            draft: bool,
            #[serde(default)]
            prerelease: bool,
        }
        let of = |tag: String, prerelease| types::Release { tag, prerelease, version: String::new() };
        match self.get(&self.sources.own_list).await {
            Ok(text) => {
                let list: Vec<Listed> = serde_json::from_slice(&text).map_err(|_| CloudError::Unclear)?;
                Ok(list.into_iter().filter(|r| !r.draft).map(|r| of(r.tag_name, r.prerelease)).collect())
            }
            // GitHub answers only so many questions an hour from one address,
            // but its feed always.
            Err(_) => {
                let feed = self.get(&format!("{}.atom", self.sources.own_releases.trim_end_matches('/'))).await?;
                let feed = String::from_utf8_lossy(&feed);
                let tags: std::collections::BTreeSet<&str> = feed.split("/releases/tag/").skip(1).filter_map(|rest| rest.split(['"', '\'', '<', '>', ' ']).next()).collect();
                Ok(tags.into_iter().map(|tag| of(tag.into(), tag.starts_with("test-"))).collect())
            }
        }
    }

    /// The newest one, if none is named.
    pub async fn own_release(&self, tag: Option<&str>) -> Result<OwnRelease> {
        let folder = tag.map_or_else(|| format!("{}latest/download/", self.sources.own_releases), |tag| format!("{}download/{tag}/", self.sources.own_releases));
        let text = self.get(&format!("{folder}{OWN_LIST}")).await?;
        let signature = self.get(&format!("{folder}{OWN_LIST}.sig")).await?;
        let list = OwnList::read(&text, &signature, &self.sources.release_key)?;
        let OwnFile { asset, sha256 } = list.file()?.clone();
        // It becomes a part of an address.
        if asset.contains(['/', '\\', '?', '#']) {
            return Err(CloudError::Unclear);
        }
        let file = Release { kind: Kind::Usbridge, version: list.version.clone(), url: format!("{folder}{asset}"), file: asset, sha256, signed: Some(SignedList { text, signature }) };
        Ok(OwnRelease { version: list.version, tag: tag.map(str::to_owned), file })
    }

    /// The notes of a release, the newest one if none is named.
    pub async fn own_news(&self, tag: Option<&str>) -> Result<Vec<u8>> {
        let folder = tag.map_or_else(|| "latest/download".into(), |tag| format!("download/{tag}"));
        let url = format!("{}{folder}/{OWN_NEWS}", self.sources.own_releases);
        let text = self.get(&url).await?;
        let signature = self.get(&format!("{url}.sig")).await?;
        let signature = B64.decode(signature.trim_ascii()).map_err(|_| CloudError::Forged(OWN_NEWS))?;
        if is_signed(&self.sources.release_key, &text, &signature) { Ok(text) } else { Err(CloudError::Forged(OWN_NEWS)) }
    }

    async fn get(&self, url: &str) -> Result<Vec<u8>> {
        limited(self.http.get(url).timeout(PATIENCE).send().await?.error_for_status()?).await
    }
}

/// A list for all computers names the file with this content.
fn lists(manifest: &[u8], sha256: &str) -> bool {
    #[derive(Deserialize)]
    struct Asset {
        sha256: String,
    }
    #[derive(Deserialize)]
    struct Manifest {
        app: String,
        platforms: std::collections::BTreeMap<String, Asset>,
    }
    serde_json::from_slice::<Manifest>(manifest).is_ok_and(|m| m.app == "usbridge-streamer" && m.platforms.get(&platform()).is_some_and(|a| a.sha256.eq_ignore_ascii_case(sha256)))
}

/// The window opens it in the browser: it must be nothing else.
fn web_page(url: String) -> Result<String> {
    if url.starts_with("https://") { Ok(url) } else { Err(CloudError::Unclear) }
}

async fn limited(mut answer: reqwest::Response) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(part) = answer.chunk().await? {
        if body.len() + part.len() > LARGEST_ANSWER {
            return Err(CloudError::Unclear);
        }
        body.extend_from_slice(&part);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

    use super::*;

    fn token(key: &Ed25519KeyPair, claims: Value) -> String {
        let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
        let signature = URL_SAFE_NO_PAD.encode(key.sign(payload.as_bytes()));
        format!("usbent1.{payload}.{signature}")
    }

    #[test]
    fn a_license_counts_on_its_own_computer_only() {
        let key = Ed25519KeyPair::generate().unwrap();
        let public = B64.encode(key.public_key());
        let ends = Utc::now().timestamp() + 60;
        let good = token(&key, json!({ "provider": "desktop-device", "sub": "me", "tier": "pro", "iat": 1, "exp": ends }));
        assert!(Claims::read(&good, &public, "me").unwrap().is_paid());
        assert_eq!(Claims::read(&good, &public, "you"), None);
        assert_eq!(Claims::read(&good, BACKEND_KEY, "me"), None);
        for wrong in [json!({ "provider": "desktop-device", "sub": "me", "exp": ends - 120 }), json!({ "provider": "kvm", "sub": "me", "exp": ends }), json!({ "provider": "desktop-device", "sub": "", "exp": ends })] {
            assert_eq!(Claims::read(&token(&key, wrong), &public, ""), None);
        }
        let free = token(&key, json!({ "provider": "desktop-trial", "sub": "me", "tier": "free", "exp": ends }));
        assert!(!Claims::read(&free, &public, "me").unwrap().is_paid());
        assert_eq!(Claims::read("usbent1.x", &public, "me"), None);
    }

    #[test]
    fn only_a_web_page_is_opened() {
        assert!(web_page("https://pay.example/1".into()).is_ok());
        assert!(web_page("file:///c:/windows/system32/calc.exe".into()).is_err());
    }

    #[tokio::test]
    async fn nothing_is_reached_without_sources() {
        usbridge_core::init_tls();
        let cloud = Cloud::new(Sources::none());
        assert!(matches!(cloud.license("me").await, Err(CloudError::Unreachable(_))));
        assert!(matches!(cloud.license("").await, Err(CloudError::NoMachine)));
    }
}
