//! Lets an AI assistant on this computer use the machine a page is with.
//!
//! No page can be connected to. So the assistant starts a small program, the Go
//! client's `web/mcp-bridge`, and the page connects to that: it hands over what
//! the assistant asks, a request to each message, and takes the answers back.

use serde_json::{Value, json};

use crate::api::AgentClient;

pub const PORT: u16 = 9001;
/// Where the bridge comes from each time an assistant starts, so that nobody
/// has to download it, and what it has to be: anything else is not run.
const SOURCE: &str = "https://raw.githubusercontent.com/USBridge-Technologies/USBridge-Remote/main/client/web/mcp-bridge/bin/bridge.cjs";
const SHA256: &str = "1ff0562db230a12b3cfc07c60067bff825ec257f55a5bc33c5eada05b0ecc430";

/// Shows the bridge that this is the page it waits for. The same one each time,
/// as the assistant was told it.
pub fn new_token() -> String {
    hex::encode(rand::random::<[u8; 16]>())
}

/// What to give the assistant.
pub fn config(token: &str) -> String {
    // eval as it is, and not by another name, or the bridge has no `require`.
    let script = format!(
        r#"const h=require("crypto").createHash("sha256");fetch("{SOURCE}").then(r=>r.text()).then(c=>{{h.update(c);if(h.digest("hex")!=="{SHA256}"){{process.stderr.write("usbridge mcp-bridge: bridge.cjs integrity check failed\n");process.exit(1)}}eval(c)}})"#
    );
    let args = json!(["-e", script, "--", "--port", PORT.to_string(), "--token", token]);
    let config = json!({ "mcpServers": { "usbridge-browser": { "command": "node", "args": args } } });
    serde_json::to_string_pretty(&config).expect("plain data")
}

pub fn address(token: &str) -> String {
    format!("ws://127.0.0.1:{PORT}/?token={token}")
}

/// `None` for a notification: strict assistants take any answer to it for an
/// error.
pub async fn answer(agent: Option<AgentClient>, request: String) -> Option<String> {
    let refusal = |id: Value, code: i32, message: String| Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string());
    let id = match serde_json::from_str::<Value>(&request) {
        Ok(request) => request.get("id")?.clone(),
        Err(error) => return refusal(Value::Null, -32700, error.to_string()),
    };
    let Some(agent) = agent else { return refusal(id, -32000, "no machine is connected in USBridge".into()) };
    match agent.mcp(request.into_bytes()).await {
        // A line to each answer: what comes in several is made one.
        Ok(answer) => match serde_json::from_slice::<Value>(&answer) {
            Ok(answer) => Some(answer.to_string()),
            Err(error) => refusal(id, -32000, error.to_string()),
        },
        Err(error) => refusal(id, -32000, error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::testing::{Reply, serve};

    #[test]
    fn the_bridge_is_the_one_there_is() {
        // Git on Windows may end its lines in another way than what is downloaded.
        let bridge = include_str!("../../../../client/web/mcp-bridge/bin/bridge.cjs").replace("\r\n", "\n");
        assert_eq!(hex::encode(Sha256::digest(bridge)), SHA256);
        let token = new_token();
        let config: Value = serde_json::from_str(&config(&token)).unwrap();
        let args = config["mcpServers"]["usbridge-browser"]["args"].as_array().unwrap();
        assert!(args[1].as_str().unwrap().contains(SHA256) && args[6] == token.as_str() && address(&token).ends_with(&token));
    }

    #[tokio::test]
    async fn requests_go_on_and_notifications_are_left_alone() {
        crate::init_tls();
        let agent = serve(|request| {
            let id = serde_json::from_slice::<Value>(&request.body).unwrap()["id"].clone();
            Reply::text(200, &format!("{{\"jsonrpc\":\"2.0\",\n\"id\":{id},\"result\":{{}}}}"))
        })
        .await;
        let agent = Some(AgentClient::new(agent.trim_start_matches("http://"), "secret"));
        let list = r#"{"jsonrpc":"2.0","id":7,"method":"tools/list"}"#;
        let answered = answer(agent.clone(), list.into()).await.unwrap();
        assert!(answered.contains("\"id\":7") && answered.contains("result") && !answered.contains('\n'), "{answered}");
        assert_eq!(answer(agent, r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.into()).await, None);
        assert!(answer(None, list.into()).await.unwrap().contains("-32000"));
        assert!(answer(None, "{".into()).await.unwrap().contains("-32700"));
    }
}
