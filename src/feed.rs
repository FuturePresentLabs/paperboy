use anyhow::{Context, Result};
use chrono::Utc;
use feed_rs::parser;
use reqwest::blocking::Client;

use crate::state::{short_id, AppState, ArticleEntry};

fn http_client() -> Client {
    Client::builder()
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .expect("Failed to build HTTP client")
}

/// Refresh feeds for a given topic, adding new articles to state.
/// Returns the number of new articles added.
pub fn refresh_topic(state: &mut AppState, topic_name: &str) -> Result<usize> {
    let topic = state
        .topics
        .get(topic_name)
        .context(format!("Topic '{}' not found", topic_name))?
        .clone();

    let mut count = 0;
    for feed_url in &topic.feeds {
        count += fetch_feed(state, topic_name, feed_url)?;
    }
    Ok(count)
}

/// Refresh all topics. Returns the total number of new articles.
pub fn refresh_all(state: &mut AppState) -> Result<usize> {
    let topic_names: Vec<String> = state.topics.keys().cloned().collect();
    let mut total = 0;
    for name in topic_names {
        total += refresh_topic(state, &name)?;
    }
    Ok(total)
}

/// Fetch a single feed URL and add entries to state under the given topic.
fn fetch_feed(state: &mut AppState, topic_name: &str, feed_url: &str) -> Result<usize> {
    let body = http_client().get(feed_url).send()
        .with_context(|| format!("Failed to fetch feed: {}", feed_url))?
        .bytes()
        .with_context(|| format!("Failed to read response from: {}", feed_url))?;

    let feed = parser::parse(&body[..])
        .with_context(|| format!("Failed to parse feed: {}", feed_url))?;

    let mut count = 0;
    let now = Utc::now();

    for entry in feed.entries {
        let url = entry
            .links
            .first()
            .map(|l| l.href.clone())
            .unwrap_or_default();

        if url.is_empty() {
            continue;
        }

        // Skip if we already have this URL
        let already_exists = state.articles.values().any(|a| a.url == url);
        if already_exists {
            continue;
        }

        let title = entry
            .title
            .map(|t| t.content)
            .unwrap_or_else(|| "Untitled".to_string());

        let published = entry.published.or(entry.updated);

        let id = short_id();
        state.articles.insert(
            id.clone(),
            ArticleEntry {
                id: id.clone(),
                topic: topic_name.to_string(),
                title,
                url,
                published,
                seen: false,
                fetched_at: now,
            },
        );
        count += 1;
    }

    Ok(count)
}

/// Fetch an article URL and convert its HTML content to markdown.
pub fn fetch_article_as_markdown(url: &str) -> Result<String> {
    let body = http_client().get(url).send()
        .with_context(|| format!("Failed to fetch article: {}", url))?
        .text()
        .with_context(|| format!("Failed to read article body: {}", url))?;

    let md = html2md::parse_html(&body);
    Ok(md)
}
