use std::{sync::Arc, time::Duration};

use rand::RngCore;
use roxmltree::{Document, Node};

use super::{GameStreamError, Identity, Machine, identity::Expected};
use crate::{api::CONNECT_TIMEOUT, root_cause};

const TIMEOUT: Duration = Duration::from_secs(10);

/// Where a streamer answers. They differ from the usual distance apart only
/// when both are forwarded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ports {
    pub http: u16,
    pub https: u16,
}

impl Default for Ports {
    fn default() -> Self {
        Self { http: 47989, https: 47984 }
    }
}

impl Ports {
    /// From the port of the streamer's settings page, as the agent reports
    /// it; 0 and nonsense mean the usual ones.
    pub fn beside(settings_page: u16) -> Self {
        if settings_page < 7 { Self::default() } else { Self { http: settings_page - 1, https: settings_page - 6 } }
    }
}

pub struct GameStreamClient {
    pub(super) identity: Arc<Identity>,
    pub(super) machine: Machine,
    pub(super) expected: Arc<Expected>,
    host: String,
    ports: Ports,
    http: reqwest::Client,
    https: reqwest::Client,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerInfo {
    pub app_version: String,
    pub gfe_version: String,
    pub paired: bool,
    /// Bit set of codecs (`SCM_*` in Limelight.h).
    pub codec_modes: u32,
    pub mac: String,
    /// 0 when nothing runs.
    pub current_game: u32,
    pub virtual_display: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub id: u32,
    pub title: String,
    pub hdr: bool,
}

#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    pub app_id: u32,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub show_cursor: Option<bool>,
    /// Extra parameters some streamers take, such as `virtualDisplay`.
    pub extra: Vec<(String, String)>,
}

/// What moonlight-common-c needs to connect.
pub struct Session {
    /// `host:port` of the RTSP handshake.
    pub rtsp_url: String,
    pub key: [u8; 16],
    pub key_id: i32,
    /// An app was already running; its video mode stays as it was.
    pub resumed: bool,
}

pub(super) struct Xml(String);

impl Xml {
    fn read<T>(&self, f: impl FnOnce(Node) -> T) -> Result<T, GameStreamError> {
        let document = Document::parse(&self.0).map_err(|_| GameStreamError::Malformed)?;
        Ok(f(document.root_element()))
    }

    pub(super) fn text(&self, tag: &str) -> Result<String, GameStreamError> {
        self.read(|root| child(root, tag))
    }

    fn check(self) -> Result<Self, GameStreamError> {
        let (status, message) = self.read(|root| {
            let get = |name| root.attribute(name).unwrap_or_default().to_owned();
            (get("status_code"), get("status_message"))
        })?;
        match status.as_str() {
            "" | "200" => Ok(self),
            // Sunshine's forks answer HTTP 200 with the real status inside.
            "401" => Err(GameStreamError::NotPaired),
            _ => Err(GameStreamError::Refused(if message.is_empty() { format!("status {status}") } else { message })),
        }
    }
}

fn child(node: Node, tag: &str) -> String {
    node.children().find(|n| n.has_tag_name(tag)).and_then(|n| n.text()).unwrap_or_default().trim().to_owned()
}

fn flag(text: &str) -> bool {
    text == "1" || text.eq_ignore_ascii_case("true")
}

impl GameStreamClient {
    pub fn new(host: &str, ports: Ports, identity: Arc<Identity>, machine: Machine) -> Result<Self, GameStreamError> {
        // Streamers close connections they seemed to keep, so none is used twice.
        let builder = || reqwest::Client::builder().no_proxy().timeout(TIMEOUT).connect_timeout(CONNECT_TIMEOUT).pool_max_idle_per_host(0);
        let build = |b: reqwest::ClientBuilder| b.build().map_err(|e| GameStreamError::Identity(e.to_string()));
        let expected = Arc::new(Expected::new(machine.certificate()));
        Ok(Self {
            http: build(builder())?,
            https: build(builder().use_preconfigured_tls(identity.tls(expected.clone())?))?,
            machine,
            expected,
            host: if host.contains(':') { format!("[{host}]") } else { host.to_owned() },
            ports,
            identity,
        })
    }

    pub(super) async fn call(&self, secure: bool, path: &str, params: &[(&str, &str)], timeout: Duration) -> Result<Xml, GameStreamError> {
        if secure && self.expected.get().is_none() {
            // Paired by an earlier version, if at all, which kept nothing to
            // know the streamer by.
            return Err(GameStreamError::NotPaired);
        }
        let (client, scheme, port) = if secure { (&self.https, "https", self.ports.https) } else { (&self.http, "http", self.ports.http) };
        let response = client
            .get(format!("{scheme}://{}:{port}{path}", self.host))
            .query(&[("uniqueid", self.identity.client_id.as_str())])
            .query(params)
            .timeout(timeout)
            .send()
            .await
            // Only the cause: the address holds pairing secrets and the stream key.
            .map_err(|e| if secure && self.expected.met_a_stranger() { GameStreamError::Stranger } else { GameStreamError::Unreachable(root_cause(&e)) })?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(GameStreamError::NotPaired);
        }
        let text = response.text().await.map_err(|e| GameStreamError::Unreachable(root_cause(&e)))?;
        Xml(text).check()
    }

    /// Asks as a paired client first; only that answer says `paired`.
    pub async fn server_info(&self) -> Result<ServerInfo, GameStreamError> {
        let (xml, proven) = match self.call(true, "/serverinfo", &[], TIMEOUT).await {
            Ok(xml) => (xml, true),
            Err(error) => {
                if matches!(error, GameStreamError::Stranger) {
                    tracing::warn!(target: "video", %error, "it has to prove itself with a PIN");
                }
                (self.call(false, "/serverinfo", &[], TIMEOUT).await?, false)
            }
        };
        xml.read(|root| ServerInfo {
            app_version: child(root, "appversion"),
            gfe_version: child(root, "GfeVersion"),
            paired: proven && child(root, "PairStatus") == "1",
            codec_modes: child(root, "ServerCodecModeSupport").parse().unwrap_or(0),
            mac: child(root, "mac"),
            current_game: child(root, "currentgame").parse().unwrap_or(0),
            virtual_display: flag(&child(root, "VirtualDisplayCapable")) && flag(&child(root, "VirtualDisplayDriverReady")),
        })
    }

    pub async fn apps(&self) -> Result<Vec<App>, GameStreamError> {
        self.call(true, "/applist", &[], TIMEOUT).await?.read(|root| {
            root.children()
                .filter(|n| n.has_tag_name("App"))
                .filter_map(|n| Some(App { id: child(n, "ID").parse().ok()?, title: child(n, "AppTitle"), hdr: flag(&child(n, "IsHdrSupported")) }))
                .collect()
        })
    }

    /// Starts an app, or joins the one already running.
    pub async fn launch(&self, options: &LaunchOptions) -> Result<Session, GameStreamError> {
        let mut key = [0; 16];
        rand::thread_rng().fill_bytes(&mut key);
        let (mode, rikey) = (format!("{}x{}x{}", options.width, options.height, options.fps), hex::encode(key));
        let mut params = vec![
            ("mode", mode.as_str()),
            ("additionalContentType", "1"),
            ("sops", "0"),
            ("rikey", &rikey),
            ("rikeyid", "1"),
            ("gc", "1"),
            ("localAudioPlayMode", "2"),
            ("surroundAudioInfo", "196610"),
        ];
        if let Some(show) = options.show_cursor {
            params.push(("usbridgeDisplayCursor", if show { "1" } else { "0" }));
        }
        params.extend(options.extra.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        let app_id = options.app_id.to_string();
        let launch: Vec<_> = params.iter().copied().chain([("appid", app_id.as_str())]).collect();

        let (rtsp_url, resumed) = match self.start("/launch", &launch).await {
            Ok(url) => (url, false),
            Err(refused @ GameStreamError::Refused(_)) => {
                tracing::warn!(target: "video", %refused, "launch refused, resuming the running session");
                (self.start("/resume", &params).await?, true)
            }
            Err(error) => return Err(error),
        };
        Ok(Session { rtsp_url, key, key_id: 1, resumed })
    }

    async fn start(&self, path: &str, params: &[(&str, &str)]) -> Result<String, GameStreamError> {
        let url = self.call(true, path, params, TIMEOUT).await?.text("sessionUrl0")?;
        match url.trim_start_matches("rtsp://") {
            "" => Err(GameStreamError::Refused("no session address".into())),
            url => Ok(url.to_owned()),
        }
    }

    /// Ends the running app, so the next launch starts a fresh session.
    pub async fn quit(&self) -> Result<(), GameStreamError> {
        self.call(true, "/cancel", &[], TIMEOUT).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gamestream::Pins, testing::{Reply, serve, serve_tls}};

    #[tokio::test]
    async fn unpaired_info_comes_over_http() {
        let base = serve(|r| {
            assert!(r.path.starts_with("/serverinfo?uniqueid="));
            Reply::text(200, r#"<?xml version="1.0"?><root status_code="200"><appversion>7.1.431.-1</appversion><PairStatus>1</PairStatus><currentgame>5</currentgame><VirtualDisplayCapable>true</VirtualDisplayCapable></root>"#)
        })
        .await;
        let port = base.rsplit(':').next().unwrap().parse().unwrap();
        let client = GameStreamClient::new("127.0.0.1", Ports { http: port, https: 1 }, Arc::new(Identity::generate().unwrap()), Machine::new(Pins::in_memory(), None, "x")).unwrap();
        let info = client.server_info().await.unwrap();
        assert_eq!((info.app_version.as_str(), info.paired, info.current_game, info.virtual_display), ("7.1.431.-1", false, 5, false));
    }

    /// The key of the stream goes to nobody but the streamer that was paired.
    #[tokio::test]
    async fn another_streamer_gets_no_request() {
        let asked = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let count = asked.clone();
        let (port, certificate) = serve_tls(move |_| {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Reply::text(200, "<root status_code=\"200\"><sessionUrl0>rtsp://x:1</sessionUrl0></root>")
        })
        .await;
        let identity = Arc::new(Identity::generate().unwrap());
        let client = |pin: Option<[u8; 32]>| {
            let machine = Machine::new(Pins::in_memory(), None, "x");
            pin.into_iter().for_each(|pin| machine.has(pin));
            GameStreamClient::new("127.0.0.1", Ports { http: 1, https: port }, identity.clone(), machine).unwrap()
        };
        let options = LaunchOptions::default();
        assert!(matches!(client(Some([1; 32])).launch(&options).await, Err(GameStreamError::Stranger)));
        assert!(matches!(client(None).launch(&options).await, Err(GameStreamError::NotPaired)));
        assert_eq!(asked.load(std::sync::atomic::Ordering::Relaxed), 0);
        assert!(client(Some(certificate)).launch(&options).await.is_ok());
    }

    #[test]
    fn ports_follow_the_settings_page() {
        assert_eq!(Ports::beside(47990), Ports::default());
        assert_eq!(Ports::beside(0), Ports::default());
        assert_eq!(Ports::beside(50000), Ports { http: 49999, https: 49994 });
    }

    #[test]
    fn status_inside_the_body_counts() {
        let check = |xml: &str| Xml(xml.into()).check().map(drop);
        assert!(matches!(check(r#"<root status_code="401"/>"#), Err(GameStreamError::NotPaired)));
        assert!(matches!(check(r#"<root status_code="503" status_message="busy"/>"#), Err(GameStreamError::Refused(m)) if m == "busy"));
        assert!(matches!(check("junk"), Err(GameStreamError::Malformed)));
        assert!(check("<root/>").is_ok());
    }
}
