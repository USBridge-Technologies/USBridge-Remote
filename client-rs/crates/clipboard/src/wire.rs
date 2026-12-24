//! What a client and an agent tell each other about their clipboards.

use std::{borrow::Cow, io};

use serde::{Deserialize, Serialize};

use crate::{Content, decode, encode};

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Event {
    /// `text`, `image` or `file`; or `request`, to be told what is there now.
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    pub hash: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub size: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mime_type: String,
    /// Where the content waits, unless it is text.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub blob_id: String,
    /// Files are being read: more follows.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub file_count: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl Event {
    pub fn request() -> Self {
        Self { kind: "request".into(), ..Default::default() }
    }

    pub fn is_request(&self) -> bool {
        self.kind == "request"
    }

    pub fn soon(files: usize, size: u64) -> Self {
        Self { kind: "file".into(), pending: true, file_count: files as u64, size, ..Default::default() }
    }

    /// `keep` takes what goes beside the event, and says where it waits.
    pub fn of<E>(content: &Content, keep: impl FnOnce(Cow<'_, [u8]>) -> Result<String, E>) -> Result<Self, E> {
        let mut event = Self { kind: content.kind().into(), hash: content.hash(), size: content.size(), ..Default::default() };
        let beside = match content {
            Content::Text(text) => {
                event.text = text.clone();
                return Ok(event);
            }
            Content::Image(png) => {
                event.mime_type = "image/png".into();
                Cow::Borrowed(png.as_slice())
            }
            Content::Files(files) => {
                event.file_name = files.first().map(|f| f.name.clone()).unwrap_or_default();
                Cow::Owned(encode(files))
            }
        };
        event.size = beside.len() as u64;
        event.blob_id = keep(beside)?;
        Ok(event)
    }

    /// Whether something waits beside it that `content` needs.
    pub fn has_more(&self) -> bool {
        matches!(self.kind.as_str(), "image" | "file")
    }

    /// `None` for what only a newer version knows.
    pub fn content(self, beside: Vec<u8>) -> io::Result<Option<Content>> {
        Ok(match self.kind.as_str() {
            "text" => Some(Content::Text(self.text)),
            "image" => Some(Content::Image(beside)),
            "file" => Some(Content::Files(decode(&beside)?)),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::File;

    #[test]
    fn everything_arrives_as_it_was() {
        let file = File { name: "a.txt".into(), data: b"abc".into(), is_folder: false };
        for content in [Content::Text("hi".into()), Content::Image(b"png".into()), Content::Files(vec![file])] {
            let mut beside = Vec::new();
            let event = Event::of(&content, |data| {
                beside = data.into_owned();
                Ok::<_, ()>("id".into())
            });
            let event: Event = serde_json::from_str(&serde_json::to_string(&event.unwrap()).unwrap()).unwrap();
            assert_eq!((event.has_more(), event.blob_id.is_empty()), (!beside.is_empty(), beside.is_empty()));
            assert_eq!(event.content(beside).unwrap(), Some(content));
        }
        assert_eq!(serde_json::to_string(&Event::request()).unwrap(), r#"{"kind":"request","hash":""}"#);
        assert_eq!(Event::request().content(Vec::new()).unwrap(), None);
    }
}
