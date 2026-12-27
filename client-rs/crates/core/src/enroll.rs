//! Gets a machine into the user's tailnet, for which the user may have to
//! sign in on a page.

use std::time::Duration;

use crate::{api::{AgentClient, types::SyncRequest}, connection::split_host_port};

/// Between looking whether it is there.
pub const WAIT: Duration = Duration::from_secs(10);
/// Five minutes, as signing in takes a while.
const TRIES: u32 = 30;

/// The machine's address in the tailnet, once it has one. `sign_in` gets the
/// page to open, once. Gives up when it is no longer `wanted`.
pub async fn enroll(agent: &AgentClient, wait: Duration, wanted: impl Fn() -> bool, sign_in: impl Fn(String)) -> Option<String> {
    let hello = SyncRequest { tailscale_register: true, hostname: "usbridge".into(), client_id: "usbridge-client-desktop".into(), ..Default::default() };
    let mut told = false;
    for _ in 0..TRIES {
        if !wanted() {
            return None;
        }
        match agent.sync(&hello).await {
            Ok(answer) => {
                // Guests are not told.
                let status = answer.tailscale_status?;
                if status.logged_in && !status.ip4.is_empty() {
                    return Some(status.ip4);
                }
                // What a machine says is not to start programs here.
                if !told && !status.logged_in && status.auth_url.starts_with("https://") {
                    told = true;
                    sign_in(status.auth_url);
                }
            }
            Err(error) => tracing::info!(target: "tailscale", %error, "the machine did not answer about Tailscale"),
        }
        tokio::time::sleep(wait).await;
    }
    None
}

/// The agent has the same port there as at `known`.
pub fn beside(address: &str, known: &str) -> String {
    match split_host_port(known).1 {
        Some(port) => format!("{address}:{port}"),
        None => address.into(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex, atomic::{AtomicU32, Ordering::Relaxed}};

    use serde_json::{Value, json};

    use super::*;
    use crate::testing::{Reply, serve};

    /// A machine that says these one after the other, and the last one for good.
    async fn machine(says: Vec<Value>) -> (AgentClient, Arc<AtomicU32>) {
        let asked = Arc::new(AtomicU32::new(0));
        let count = asked.clone();
        let base = serve(move |r| {
            assert_eq!(r.path, "/api/auth/sync");
            let n = count.fetch_add(1, Relaxed) as usize;
            Reply::json(200, json!({"success": true, "data": {"tailscale_status": says[n.min(says.len() - 1)]}}))
        })
        .await;
        (AgentClient::new(base.trim_start_matches("http://"), "key"), asked)
    }

    #[tokio::test]
    async fn opens_the_page_once_and_waits_for_the_address() {
        let page = json!({"auth_url": "https://login.example/a"});
        let (agent, asked) = machine(vec![json!({}), page.clone(), page, json!({"logged_in": true}), json!({"logged_in": true, "ip4": "100.64.0.9"})]).await;
        let pages = Mutex::new(Vec::new());
        let address = enroll(&agent, Duration::ZERO, || true, |page| pages.lock().unwrap().push(page)).await;
        assert_eq!((address.as_deref(), asked.load(Relaxed)), (Some("100.64.0.9"), 5));
        assert_eq!(*pages.lock().unwrap(), ["https://login.example/a"]);
    }

    #[tokio::test]
    async fn gives_up_when_it_is_not_to_be() {
        let never = |page: String| panic!("opened {page}");
        let (agent, asked) = machine(vec![json!({"auth_url": "file:///C:/Windows/system32/calc.exe"})]).await;
        assert_eq!(enroll(&agent, Duration::ZERO, || asked.load(Relaxed) < 3, never).await, None);
        assert_eq!(asked.load(Relaxed), 3);
        let (guest, asked) = machine(vec![Value::Null]).await;
        assert_eq!((enroll(&guest, Duration::ZERO, || true, never).await, asked.load(Relaxed)), (None, 1));
    }

    #[test]
    fn keeps_the_port_of_the_agent() {
        assert_eq!(beside("100.64.0.9", "192.168.1.101:8180"), "100.64.0.9:8180");
        assert_eq!(beside("100.64.0.9", "192.168.1.101"), "100.64.0.9");
    }
}
