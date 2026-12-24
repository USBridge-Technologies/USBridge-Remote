//! USBridge: who a node is signed in as. The control server says it in the
//! netmap, and `ts_control` leaves it out of its updates.

use std::{collections::HashMap, sync::{LazyLock, Mutex, PoisonError}};

use futures::{Stream, StreamExt};
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt};
use ts_control::{StateUpdate, client::map_stream};
use ts_keys::NodePublicKey;

static LOGINS: LazyLock<Mutex<HashMap<NodePublicKey, String>>> = LazyLock::new(Default::default);

/// The email address, or what the sign-in has for one, of a running node.
pub fn login_of(node: &NodePublicKey) -> Option<String> {
    LOGINS.lock().unwrap_or_else(PoisonError::into_inner).get(node).cloned()
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Update {
    node: Option<Owned>,
    #[serde(default)]
    user_profiles: Option<Vec<Profile>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Owned {
    user: i64,
}

#[derive(Deserialize)]
struct Profile {
    #[serde(rename = "ID")]
    id: i64,
    #[serde(rename = "LoginName", default)]
    login: String,
}

/// The login in one netmap response, when that has it.
fn login(response: &[u8]) -> Option<String> {
    let update: Update = serde_json::from_slice(response).ok()?;
    let user = update.node?.user;
    update.user_profiles?.into_iter().find(|p| p.id == user).map(|p| p.login).filter(|l| !l.is_empty())
}

/// `ts_control`'s stream of updates, noting the login of `node` on the way.
pub(crate) fn updates(reader: impl AsyncRead + Unpin + Send + 'static, node: NodePublicKey) -> impl Stream<Item = StateUpdate> + Send {
    futures::stream::unfold((reader, node), async |(mut reader, node)| {
        let length = reader.read_u32_le().await.inspect_err(|error| tracing::error!(%error, "could not read netmap length")).ok()?;
        let mut message = length.to_le_bytes().to_vec();
        message.resize(4 + length as usize, 0);
        reader.read_exact(&mut message[4..]).await.inspect_err(|error| tracing::error!(%error, "could not read netmap")).ok()?;
        if let Some(login) = login(&message[4..]) {
            LOGINS.lock().unwrap_or_else(PoisonError::into_inner).insert(node.clone(), login);
        }
        let update = Box::pin(map_stream(&message[..])).next().await?;
        Some((update, (reader, node)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_owner() {
        let both = br#"{"Node":{"ID":1,"User":7},"UserProfiles":[{"ID":3,"LoginName":"b@c.d"},{"ID":7,"LoginName":"a@b.c","DisplayName":"A"}]}"#;
        assert_eq!(login(both).as_deref(), Some("a@b.c"));
        assert_eq!(login(br#"{"KeepAlive":true}"#), None);
        assert_eq!(login(br#"{"Node":{"User":7},"UserProfiles":null}"#), None);
    }

    #[tokio::test]
    async fn passes_every_update_on() {
        let node = ts_keys::NodeState::generate().node_keys.public;
        let mut sent = Vec::new();
        for text in [r#"{"UserProfiles":[]}"#, r#"{"KeepAlive":true}"#] {
            sent.extend((text.len() as u32).to_le_bytes());
            sent.extend(text.as_bytes());
        }
        assert_eq!(updates(std::io::Cursor::new(sent), node.clone()).count().await, 2);
        assert_eq!(login_of(&node), None);
    }
}
