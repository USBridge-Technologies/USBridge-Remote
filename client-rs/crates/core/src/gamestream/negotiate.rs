//! From "connect" to a launched app: finding the streamer, pairing with it
//! when it does not know this client, and starting what was asked for.

use std::time::Duration;

use super::{App, GameStreamClient, GameStreamError, LaunchOptions, ServerInfo, Session, generate_pin};
use crate::api::AgentClient;

/// A streamer restarts when its display changes, and is gone meanwhile.
const TRIES: u32 = 20;
const RETRY: Duration = Duration::from_millis(500);
/// The streamer refuses a PIN it is not waiting for yet.
const PIN_DELAY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Contacting,
    Pairing,
    /// The agent could not hand the PIN over: someone types it on the host.
    EnterPin(String),
    Launching,
}

pub struct Negotiated {
    pub info: ServerInfo,
    pub session: Session,
}

/// The chosen app while the host has it, else "Desktop", else the first.
pub fn pick(apps: &[App], chosen: Option<u32>) -> Option<&App> {
    apps.iter()
        .find(|a| Some(a.id) == chosen)
        .or_else(|| apps.iter().find(|a| a.title == "Desktop"))
        .or_else(|| apps.first())
}

async fn find(client: &GameStreamClient) -> Result<ServerInfo, GameStreamError> {
    let mut tries = 1;
    loop {
        match client.server_info().await {
            Err(GameStreamError::Unreachable(_)) if tries < TRIES => tries += 1,
            result => return result,
        }
        tokio::time::sleep(RETRY).await;
    }
}

async fn pair(client: &GameStreamClient, agent: Option<&AgentClient>, report: &impl Fn(Step)) -> Result<(), GameStreamError> {
    report(Step::Pairing);
    let pin = generate_pin();
    let hand_over = async {
        tokio::time::sleep(PIN_DELAY).await;
        let submitted = match agent {
            Some(agent) => agent.submit_pin(&pin, &client.identity.fingerprint()).await.map_err(|e| e.to_string()),
            None => Err("no agent".into()),
        };
        if let Err(error) = submitted {
            tracing::warn!(target: "video", %error, "the PIN has to be typed on the host");
            report(Step::EnterPin(pin.clone()));
        }
        // The streamer decides when pairing is over.
        std::future::pending::<()>().await;
    };
    tokio::select! {
        result = client.pair(&pin) => result,
        () = hand_over => unreachable!(),
    }
}

/// What the host can start. Pairs first when an agent can hand the PIN over:
/// a host tells a stranger nothing.
pub async fn offered(client: &GameStreamClient, agent: Option<&AgentClient>) -> Result<Vec<App>, GameStreamError> {
    if !client.server_info().await?.paired {
        let agent = agent.ok_or(GameStreamError::NotPaired)?;
        let pin = generate_pin();
        let hand_over = async {
            tokio::time::sleep(PIN_DELAY).await;
            match agent.submit_pin(&pin, &client.identity.fingerprint()).await {
                Ok(()) => std::future::pending().await,
                Err(error) => error,
            }
        };
        let failed = tokio::select! {
            result = client.pair(&pin) => { result?; None }
            error = hand_over => Some(error),
        };
        if let Some(error) = failed {
            // Someone would have to type it: that waits until a stream starts.
            client.forget().await;
            return Err(GameStreamError::Refused(error.to_string()));
        }
    }
    client.apps().await
}

/// Dropping the future gives up at any point. `app` of `options` is a wish;
/// 0 means the desktop.
pub async fn negotiate(client: &GameStreamClient, agent: Option<&AgentClient>, mut options: LaunchOptions, report: impl Fn(Step)) -> Result<Negotiated, GameStreamError> {
    report(Step::Contacting);
    let mut info = find(client).await?;
    if !info.paired {
        pair(client, agent, &report).await?;
        info = client.server_info().await?;
    }
    report(Step::Launching);
    let chosen = Some(options.app_id).filter(|id| *id != 0);
    let apps = client.apps().await?;
    options.app_id = pick(&apps, chosen).ok_or_else(|| GameStreamError::Refused("the host offers nothing to stream".into()))?.id;
    if chosen.is_some() && info.current_game != 0 && info.current_game != options.app_id {
        // The host would resume what runs instead of starting this.
        if let Err(error) = client.quit().await {
            tracing::warn!(target: "video", %error, "could not end the running app");
        }
    }
    let session = client.launch(&options).await?;
    Ok(Negotiated { info, session })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::{gamestream::{Identity, Machine, Pins, Ports}, testing::{Reply, serve_tls}};

    fn known(port: u16, certificate: [u8; 32]) -> GameStreamClient {
        let machine = Machine::new(Pins::in_memory(), None, "x");
        machine.has(certificate);
        GameStreamClient::new("127.0.0.1", Ports { http: 1, https: port }, Arc::new(Identity::generate().unwrap()), machine).unwrap()
    }

    #[test]
    fn the_desktop_is_the_default_app() {
        let app = |id, title: &str| App { id, title: title.into(), hdr: false };
        let apps = [app(1, "Steam"), app(2, "Desktop"), app(3, "Game")];
        let id = |chosen| pick(&apps, chosen).unwrap().id;
        assert_eq!((id(None), id(Some(3)), id(Some(9))), (2, 3, 2));
        assert_eq!(pick(&apps[..1], None).unwrap().id, 1);
        assert!(pick(&[], None).is_none());
    }

    #[tokio::test]
    async fn a_host_tells_what_it_offers_only_to_whom_it_knows() {
        let host = async |paired: u8| {
            let (port, certificate) = serve_tls(move |r| {
                Reply::text(200, if r.path.starts_with("/applist") {
                    "<root status_code=\"200\"><App><AppTitle>Desktop</AppTitle><ID>1</ID></App><App><AppTitle>Steam Big Picture</AppTitle><ID>2</ID></App></root>".to_owned()
                } else {
                    format!("<root status_code=\"200\"><PairStatus>{paired}</PairStatus></root>")
                })
            })
            .await;
            known(port, certificate)
        };
        let titles: Vec<_> = offered(&host(1).await, None).await.unwrap().into_iter().map(|a| a.title).collect();
        assert_eq!(titles, ["Desktop", "Steam Big Picture"]);
        assert!(matches!(offered(&host(0).await, None).await, Err(GameStreamError::NotPaired)));
    }

    #[tokio::test]
    async fn a_paired_host_launches_the_chosen_app_after_ending_another() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        let (port, certificate) = serve_tls(move |r| {
            let path = r.path.split('?').next().unwrap().to_owned();
            seen.lock().unwrap().push(path.clone());
            Reply::text(200, match path.as_str() {
                "/serverinfo" => "<root status_code=\"200\"><PairStatus>1</PairStatus><currentgame>1</currentgame></root>",
                "/applist" => "<root status_code=\"200\"><App><AppTitle>Desktop</AppTitle><ID>1</ID></App><App><AppTitle>Game</AppTitle><ID>7</ID></App></root>",
                "/launch" => {
                    assert!(r.path.contains("appid=7") && r.path.contains("mode=1280x720x60"), "{}", r.path);
                    "<root status_code=\"200\"><sessionUrl0>rtsp://10.0.0.1:48010</sessionUrl0></root>"
                }
                _ => "<root status_code=\"200\"/>",
            })
        })
        .await;
        let client = known(port, certificate);
        let options = LaunchOptions { app_id: 7, width: 1280, height: 720, fps: 60, ..Default::default() };
        let steps = Mutex::new(Vec::new());
        let done = negotiate(&client, None, options, |s| steps.lock().unwrap().push(s)).await.unwrap();
        assert_eq!((done.session.rtsp_url.as_str(), done.session.resumed), ("10.0.0.1:48010", false));
        assert_eq!(*calls.lock().unwrap(), ["/serverinfo", "/applist", "/cancel", "/launch"]);
        assert_eq!(*steps.lock().unwrap(), [Step::Contacting, Step::Launching]);
    }
}
