use anyhow::{Context, Result};
use chrono::Utc;
use feed_rs::parser;
use reqwest::blocking::Client;
use reqwest::header;
use std::time::Duration;

use crate::state::{short_id, AppState, ArticleEntry};

fn http_client() -> Client {
    let mut headers = header::HeaderMap::new();
    headers.insert(
        header::ACCEPT,
        header::HeaderValue::from_static(
            "application/rss+xml, application/atom+xml, application/xml, text/xml, */*",
        ),
    );

    Client::builder()
        .redirect(reqwest::redirect::Policy::limited(10))
        .user_agent("paperboy/0.1.0")
        .default_headers(headers)
        .timeout(Duration::from_secs(30))
        .build()
        .expect("Failed to build HTTP client")
}

/// Refresh feeds for a given topic, adding new articles to state.
/// Returns the number of new articles added.
/// Continues past individual feed failures, logging errors to stderr.
pub fn refresh_topic(state: &mut AppState, topic_name: &str) -> Result<usize> {
    let topic = state
        .topics
        .get(topic_name)
        .context(format!("Topic '{}' not found", topic_name))?
        .clone();

    let mut count = 0;
    for feed_url in &topic.feeds {
        match fetch_feed(state, topic_name, feed_url) {
            Ok(n) => count += n,
            Err(e) => {
                eprintln!("Warning: skipping feed '{}': {}", feed_url, e);
            }
        }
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
    let client = http_client();
    let response = client
        .get(feed_url)
        .send()
        .with_context(|| format!("Failed to fetch feed: {}", feed_url))?;

    let status = response.status();
    if !status.is_success() {
        anyhow::bail!(
            "HTTP {} for feed: {}",
            status.as_u16(),
            feed_url
        );
    }

    let body = response
        .bytes()
        .with_context(|| format!("Failed to read response from: {}", feed_url))?;

    // Detect if we got HTML instead of a feed
    let prefix = &body[..body.len().min(512)];
    let prefix_str = String::from_utf8_lossy(prefix).to_lowercase();
    if prefix_str.contains("<!doctype html") || prefix_str.contains("<html") {
        if !prefix_str.contains("<rss") && !prefix_str.contains("<feed") && !prefix_str.contains("<channel") {
            anyhow::bail!(
                "Got HTML instead of RSS/Atom from: {} (site may require a browser or have no feed)",
                feed_url
            );
        }
    }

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
    let body = http_client()
        .get(url)
        .send()
        .with_context(|| format!("Failed to fetch article: {}", url))?
        .text()
        .with_context(|| format!("Failed to read article body: {}", url))?;

    let md = html2md::parse_html(&body);
    Ok(md)
}
