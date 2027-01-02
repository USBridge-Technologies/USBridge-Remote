//! Tailscale for this app.

#[cfg(not(target_arch = "wasm32"))]
mod node;
#[cfg(not(target_arch = "wasm32"))]
pub use node::{Forward, Line, Side, Streamer, Tailnet};
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub use web::{Forward, Tailnet};

use url::Url;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Off,
    /// The system's own Tailscale is up, and ours is not needed.
    System,
    Starting,
    /// The node stopped, and a new one is on its way.
    Reconnecting,
    SignIn(Url),
    Ready,
    Failed(String),
}

/// Who is signed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    /// Empty when Tailscale did not tell.
    pub name: String,
    /// In the system's own Tailscale, which this app does not sign out.
    pub system: bool,
}

/// Empty is Tailscale itself; a bare host gets `https://`.
pub fn control_url(text: &str) -> Result<Option<Url>, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let text = if text.contains("://") { text.to_owned() } else { format!("https://{text}") };
    let url = Url::parse(&text).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host());
    url.map(Some).ok_or("Enter the server's address, like https://headscale.example.com")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_urls() {
        assert_eq!(control_url("  "), Ok(None));
        assert_eq!(control_url("head.example.com").unwrap().unwrap().as_str(), "https://head.example.com/");
        assert!(control_url("ftp://x").is_err() && control_url("https://").is_err());
    }
}
