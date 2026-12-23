//! What is new in each version. The notes come with every release and are
//! signed like it, so nobody else puts words or links into the window.

use std::{sync::Mutex, time::{Duration, Instant}};

use usbridge_agent_admin::types::News;

use crate::{Engine, cloud::CloudError, engine::lock, renew::{compare, sorted}};

const FRESH: Duration = Duration::from_secs(60 * 60);
const MOST: usize = 40;
/// For a computer without the internet, and until this version is released.
const OWN: &[u8] = include_bytes!("news/news.json");

pub type Kept = Mutex<Option<(Instant, Vec<News>)>>;

fn read(text: &[u8]) -> Option<Vec<News>> {
    #[derive(serde::Deserialize)]
    struct File {
        app: String,
        cards: Vec<News>,
    }
    let file: File = serde_json::from_slice(text).ok().filter(|f: &File| f.app == "agent")?;
    let mut news: Vec<News> = file.cards.into_iter().filter(|n| !n.version.is_empty()).take(MOST).collect();
    news.sort_by(|a, b| compare(&b.version, &a.version));
    (!news.is_empty()).then_some(news)
}

impl Engine {
    async fn released_news(&self) -> Result<Vec<News>, CloudError> {
        let tag = match self.renewal.tests() {
            true => sorted(self.cloud.own_releases().await?, true).into_iter().next().map(|r| r.tag),
            false => None,
        };
        read(&self.cloud.own_news(tag.as_deref()).await?).ok_or(CloudError::Unclear)
    }

    /// The newest version first.
    pub async fn news(&self) -> Vec<News> {
        if let Some((when, news)) = &*lock(&self.news) && when.elapsed() < FRESH {
            return news.clone();
        }
        let own = read(OWN).expect("it is tested");
        let released = self.released_news().await.inspect_err(|error| tracing::debug!(target: "engine", %error, "no notes of the newest release"));
        // An older release knows nothing of this one.
        match released {
            Ok(news) if compare(&news[0].version, &own[0].version).is_ge() => {
                *lock(&self.news) = Some((Instant::now(), news.clone()));
                news
            }
            _ => own,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_own_notes_are_whole() {
        let news = read(OWN).unwrap();
        assert!(compare(&news[0].version, crate::renew::VERSION).is_ge());
        for point in news.iter().flat_map(|n| &n.items).flat_map(|i| &i.points) {
            assert!([&point.title, &point.body].iter().all(|t| !t.en.is_empty() && !t.es.is_empty() && !t.uk.is_empty()), "{point:?}");
        }
    }

    #[test]
    fn other_files_are_no_notes() {
        assert_eq!(read(br#"{"app":"client","cards":[{"version":"1.0"}]}"#), None);
        assert_eq!(read(br#"{"app":"agent","cards":[{"version":""}]}"#), None);
        let news = read(br#"{"app":"agent","cards":[{"version":"3.2.9"},{"version":"3.2.10","items":[{"kind":"pro","points":[{"title":{"en":"A"}}]}]}]}"#).unwrap();
        assert_eq!((news[0].version.as_str(), news[0].items[0].points[0].title.get("uk")), ("3.2.10", "A"));
    }
}
