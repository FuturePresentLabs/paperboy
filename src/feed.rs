use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use feed_rs::parser;
use reqwest::blocking::Client;
use reqwest::header;
use serde::Serialize;
use std::time::Duration;

use crate::state::{stable_article_id, AppState, ArticleEntry, FeedRecord};

pub const FETCH_TIMEOUT_SECS: u64 = 15;

pub fn http_client() -> Client {
    let mut headers = header::HeaderMap::new();
    headers.insert(
        header::ACCEPT,
        header::HeaderValue::from_static(
            "application/rss+xml, application/atom+xml, application/xml, text/xml, */*",
        ),
    );
    Client::builder()
        .redirect(reqwest::redirect::Policy::limited(10))
        .user_agent(concat!("paperboy/", env!("CARGO_PKG_VERSION")))
        .default_headers(headers)
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(FETCH_TIMEOUT_SECS))
        .build()
        .expect("Failed to build HTTP client")
}

/// Conditional-GET headers for a feed, from its stored validators.
/// Pure, so the header logic is unit-testable without a network.
pub fn conditional_headers(feed: &FeedRecord) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if let Some(etag) = &feed.etag {
        if !etag.is_empty() {
            out.push(("If-None-Match", etag.clone()));
        }
    }
    if let Some(lm) = &feed.last_modified {
        if !lm.is_empty() {
            out.push(("If-Modified-Since", lm.clone()));
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchOutcome {
    /// 304: validators still good, nothing new.
    NotModified,
    /// 2xx with a body to parse.
    Body,
    /// Anything else is a per-feed failure, recorded as health.
    Error(u16),
}

pub fn classify_status(status: u16) -> FetchOutcome {
    match status {
        304 => FetchOutcome::NotModified,
        200..=299 => FetchOutcome::Body,
        other => FetchOutcome::Error(other),
    }
}

/// One parsed feed entry, normalized. Parsing is separated from
/// fetching so ingest is testable against fixture XML.
#[derive(Debug, Clone)]
pub struct ParsedEntry {
    pub guid: Option<String>,
    pub title: String,
    pub url: String,
    pub author: Option<String>,
    pub summary: Option<String>,
    pub published: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default)]
pub struct ParsedFeed {
    pub title: Option<String>,
    pub html_url: Option<String>,
    pub entries: Vec<ParsedEntry>,
}

fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn parse_feed_bytes(body: &[u8], feed_url: &str) -> Result<ParsedFeed> {
    let prefix = &body[..body.len().min(512)];
    let prefix_str = String::from_utf8_lossy(prefix).to_lowercase();
    if (prefix_str.contains("<!doctype html") || prefix_str.contains("<html"))
        && !prefix_str.contains("<rss")
        && !prefix_str.contains("<feed")
        && !prefix_str.contains("<channel")
    {
        anyhow::bail!(
            "Got HTML instead of RSS/Atom from: {} (site may require a browser or have no feed)",
            feed_url
        );
    }
    let feed =
        parser::parse(body).with_context(|| format!("Failed to parse feed: {}", feed_url))?;

    let title = feed
        .title
        .map(|t| t.content)
        .filter(|t| !t.trim().is_empty());
    let html_url = feed
        .links
        .iter()
        .find(|l| l.rel.as_deref() == Some("alternate") || l.rel.is_none())
        .map(|l| l.href.clone())
        .filter(|h| h != feed_url);

    let mut entries = Vec::new();
    for entry in feed.entries {
        let url = entry
            .links
            .iter()
            .find(|l| l.rel.as_deref() == Some("alternate") || l.rel.is_none())
            .or_else(|| entry.links.first())
            .map(|l| l.href.clone())
            .unwrap_or_default();
        if url.is_empty() {
            continue;
        }
        let author = entry
            .authors
            .iter()
            .map(|a| a.name.trim().to_string())
            .find(|n| !n.is_empty());
        let summary = entry
            .summary
            .map(|s| strip_html(&s.content))
            .filter(|s| !s.is_empty())
            .or_else(|| {
                entry
                    .content
                    .and_then(|c| c.body)
                    .map(|b| strip_html(&b))
                    .filter(|s| !s.is_empty())
            })
            .map(|s| {
                if s.chars().count() > 1000 {
                    format!("{}…", s.chars().take(1000).collect::<String>())
                } else {
                    s
                }
            });
        entries.push(ParsedEntry {
            guid: if entry.id.trim().is_empty() {
                None
            } else {
                Some(entry.id)
            },
            title: entry
                .title
                .map(|t| t.content)
                .unwrap_or_else(|| "Untitled".to_string()),
            url,
            author,
            summary,
            published: entry.published.or(entry.updated),
        });
    }
    Ok(ParsedFeed {
        title,
        html_url,
        entries,
    })
}

/// Ingest parsed entries for one feed. Returns ids of genuinely new
/// articles (the event source for the spore). Existing articles get
/// metadata refreshed; seen/saved/fetched_at are never reset.
pub fn ingest_entries(
    state: &mut AppState,
    feed_url: &str,
    parsed: &ParsedFeed,
    now: DateTime<Utc>,
) -> Vec<String> {
    let topics = state
        .feeds
        .get(feed_url)
        .map(|f| f.topics.clone())
        .unwrap_or_default();
    if let Some(feed) = state.feeds.get_mut(feed_url) {
        if feed.title.is_none() {
            feed.title = parsed.title.clone();
        }
        if feed.html_url.is_none() {
            feed.html_url = parsed.html_url.clone();
        }
    }
    let mut new_ids = Vec::new();
    for entry in &parsed.entries {
        let key = entry.guid.as_deref().unwrap_or(&entry.url);
        let id = stable_article_id(feed_url, key);
        match state.articles.get_mut(&id) {
            Some(existing) => {
                existing.title = entry.title.clone();
                existing.url = entry.url.clone();
                if entry.author.is_some() {
                    existing.author = entry.author.clone();
                }
                if entry.summary.is_some() {
                    existing.summary = entry.summary.clone();
                }
                if entry.published.is_some() {
                    existing.published = entry.published;
                }
                existing.topics = topics.clone();
            }
            None => {
                state.articles.insert(
                    id.clone(),
                    ArticleEntry {
                        id: id.clone(),
                        feed_url: feed_url.to_string(),
                        topics: topics.clone(),
                        title: entry.title.clone(),
                        url: entry.url.clone(),
                        author: entry.author.clone(),
                        summary: entry.summary.clone(),
                        guid: entry.guid.clone(),
                        published: entry.published,
                        seen: false,
                        saved: false,
                        fetched_at: now,
                    },
                );
                new_ids.push(id);
            }
        }
    }
    new_ids
}

#[derive(Debug, Clone, Serialize)]
pub struct FeedRefresh {
    pub url: String,
    /// ok | not_modified | error
    pub status: String,
    pub new_articles: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RefreshReport {
    pub new_count: usize,
    pub new_article_ids: Vec<String>,
    pub feeds: Vec<FeedRefresh>,
}

fn record_failure(state: &mut AppState, feed_url: &str, err: &str, now: DateTime<Utc>) {
    if let Some(feed) = state.feeds.get_mut(feed_url) {
        feed.last_fetch = Some(now);
        feed.last_error = Some(err.to_string());
        feed.consecutive_failures = feed.consecutive_failures.saturating_add(1);
    }
}

fn record_success(state: &mut AppState, feed_url: &str, now: DateTime<Utc>) {
    if let Some(feed) = state.feeds.get_mut(feed_url) {
        feed.last_fetch = Some(now);
        feed.last_error = None;
        feed.consecutive_failures = 0;
    }
}

/// Refresh one feed with conditional GET. Errors are recorded on the
/// feed record and returned in the report, never propagated: one bad
/// feed must not sink the rest.
pub fn refresh_feed(state: &mut AppState, feed_url: &str, client: &Client) -> FeedRefresh {
    let now = Utc::now();
    let Some(feed) = state.feeds.get(feed_url).cloned() else {
        return FeedRefresh {
            url: feed_url.to_string(),
            status: "error".into(),
            new_articles: 0,
            error: Some("feed not in state".into()),
        };
    };
    let mut req = client.get(feed_url);
    for (name, value) in conditional_headers(&feed) {
        req = req.header(name, value);
    }
    let response = match req.send() {
        Ok(r) => r,
        Err(e) => {
            let msg = format!("fetch failed: {}", e);
            record_failure(state, feed_url, &msg, now);
            return FeedRefresh {
                url: feed_url.into(),
                status: "error".into(),
                new_articles: 0,
                error: Some(msg),
            };
        }
    };
    let status = response.status().as_u16();
    match classify_status(status) {
        FetchOutcome::NotModified => {
            record_success(state, feed_url, now);
            FeedRefresh {
                url: feed_url.into(),
                status: "not_modified".into(),
                new_articles: 0,
                error: None,
            }
        }
        FetchOutcome::Error(code) => {
            let msg = format!("HTTP {} for feed: {}", code, feed_url);
            record_failure(state, feed_url, &msg, now);
            FeedRefresh {
                url: feed_url.into(),
                status: "error".into(),
                new_articles: 0,
                error: Some(msg),
            }
        }
        FetchOutcome::Body => {
            let etag = response
                .headers()
                .get(header::ETAG)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            let last_modified = response
                .headers()
                .get(header::LAST_MODIFIED)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            let body = match response.bytes() {
                Ok(b) => b,
                Err(e) => {
                    let msg = format!("failed to read response: {}", e);
                    record_failure(state, feed_url, &msg, now);
                    return FeedRefresh {
                        url: feed_url.into(),
                        status: "error".into(),
                        new_articles: 0,
                        error: Some(msg),
                    };
                }
            };
            match parse_feed_bytes(&body, feed_url) {
                Ok(parsed) => {
                    let new_ids = ingest_entries(state, feed_url, &parsed, now);
                    record_success(state, feed_url, now);
                    if let Some(feed) = state.feeds.get_mut(feed_url) {
                        if etag.is_some() {
                            feed.etag = etag;
                        }
                        if last_modified.is_some() {
                            feed.last_modified = last_modified;
                        }
                    }
                    // Stash ids on the report via thread of control:
                    // refresh_feeds collects from state diff, see below.
                    FeedRefresh {
                        url: feed_url.into(),
                        status: "ok".into(),
                        new_articles: new_ids.len(),
                        error: None,
                    }
                }
                Err(e) => {
                    let msg = format!("{}", e);
                    record_failure(state, feed_url, &msg, now);
                    FeedRefresh {
                        url: feed_url.into(),
                        status: "error".into(),
                        new_articles: 0,
                        error: Some(msg),
                    }
                }
            }
        }
    }
}

/// Refresh the given feeds (each exactly once, even if in several
/// topics). New article ids are computed by diffing state, so the
/// report is exact regardless of per-feed paths.
pub fn refresh_feeds(state: &mut AppState, feed_urls: &[String]) -> RefreshReport {
    let client = http_client();
    let before: std::collections::HashSet<String> = state.articles.keys().cloned().collect();
    let mut report = RefreshReport::default();
    let mut seen_urls = std::collections::HashSet::new();
    for url in feed_urls {
        if !seen_urls.insert(url.clone()) {
            continue;
        }
        let r = refresh_feed(state, url, &client);
        if r.status == "error" {
            eprintln!(
                "Warning: skipping feed '{}': {}",
                url,
                r.error.as_deref().unwrap_or("")
            );
        }
        report.feeds.push(r);
    }
    report.new_article_ids = state
        .articles
        .keys()
        .filter(|id| !before.contains(*id))
        .cloned()
        .collect();
    report.new_article_ids.sort();
    report.new_count = report.new_article_ids.len();
    report
}

pub fn refresh_topic(state: &mut AppState, topic_name: &str) -> Result<RefreshReport> {
    if !state.topic_names().iter().any(|t| t == topic_name) {
        anyhow::bail!("Topic '{}' not found", topic_name);
    }
    let urls: Vec<String> = state
        .feeds_for_topic(topic_name)
        .iter()
        .map(|f| f.url.clone())
        .collect();
    Ok(refresh_feeds(state, &urls))
}

pub fn refresh_all(state: &mut AppState) -> Result<RefreshReport> {
    let mut urls: Vec<String> = state.feeds.keys().cloned().collect();
    urls.sort();
    Ok(refresh_feeds(state, &urls))
}

/// Fetch an article URL and convert its HTML content to markdown.
pub fn fetch_article_as_markdown(url: &str) -> Result<String> {
    let body = http_client()
        .get(url)
        .send()
        .with_context(|| format!("Failed to fetch article: {}", url))?
        .text()
        .with_context(|| format!("Failed to read article body: {}", url))?;
    Ok(html2md::parse_html(&body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::FeedSource;

    const RSS_FIXTURE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel>
<title>Fixture Feed</title><link>https://example.com/</link>
<item><title>First Post</title><link>https://example.com/first</link>
<guid isPermaLink="false">guid-first</guid>
<author>ada@example.com (Ada Lovelace)</author>
<description>&lt;p&gt;About &lt;b&gt;sailboats&lt;/b&gt;.&lt;/p&gt;</description>
<pubDate>Mon, 01 Jun 2026 12:00:00 GMT</pubDate></item>
<item><title>Second Post</title><link>https://example.com/second</link>
<guid isPermaLink="false">guid-second</guid>
<description>Second summary</description>
<pubDate>Tue, 02 Jun 2026 12:00:00 GMT</pubDate></item>
</channel></rss>"#;

    #[test]
    fn conditional_headers_from_validators() {
        let mut feed = FeedRecord::new("https://example.com/feed", "t", FeedSource::Manual);
        assert!(conditional_headers(&feed).is_empty());
        feed.etag = Some("\"abc123\"".into());
        feed.last_modified = Some("Mon, 01 Jun 2026 12:00:00 GMT".into());
        let headers = conditional_headers(&feed);
        assert_eq!(
            headers,
            vec![
                ("If-None-Match", "\"abc123\"".to_string()),
                (
                    "If-Modified-Since",
                    "Mon, 01 Jun 2026 12:00:00 GMT".to_string()
                ),
            ]
        );
        feed.etag = Some(String::new());
        assert_eq!(conditional_headers(&feed).len(), 1, "empty etag omitted");
    }

    #[test]
    fn classify_status_304_is_not_modified() {
        assert_eq!(classify_status(304), FetchOutcome::NotModified);
        assert_eq!(classify_status(200), FetchOutcome::Body);
        assert_eq!(classify_status(404), FetchOutcome::Error(404));
        assert_eq!(classify_status(500), FetchOutcome::Error(500));
    }

    #[test]
    fn parse_and_ingest_fixture_feed() {
        let mut state = AppState::default();
        state.upsert_feed(
            "https://example.com/feed.xml",
            "rust",
            None,
            None,
            FeedSource::Manual,
        );
        state.upsert_feed(
            "https://example.com/feed.xml",
            "news",
            None,
            None,
            FeedSource::Manual,
        );
        let parsed =
            parse_feed_bytes(RSS_FIXTURE.as_bytes(), "https://example.com/feed.xml").unwrap();
        assert_eq!(parsed.title.as_deref(), Some("Fixture Feed"));
        assert_eq!(parsed.entries.len(), 2);

        let now = Utc::now();
        let new_ids = ingest_entries(&mut state, "https://example.com/feed.xml", &parsed, now);
        assert_eq!(new_ids.len(), 2);
        // Feed title filled in from the feed itself.
        assert_eq!(
            state.feeds["https://example.com/feed.xml"].title.as_deref(),
            Some("Fixture Feed")
        );
        // Same article visible in both topics, one record.
        assert_eq!(state.articles_for_topic("rust").len(), 2);
        assert_eq!(state.articles_for_topic("news").len(), 2);
        assert_eq!(state.all_articles().len(), 2);
        // Sorted by published desc.
        assert_eq!(state.all_articles()[0].title, "Second Post");
        // Summary HTML stripped, searchable.
        assert_eq!(state.search_articles(None, "sailboats").len(), 1);

        // Re-ingest: no duplicates, read state preserved.
        let first_id = new_ids[0].clone();
        state.mark_seen(&first_id);
        let again = ingest_entries(
            &mut state,
            "https://example.com/feed.xml",
            &parsed,
            Utc::now(),
        );
        assert!(again.is_empty());
        assert_eq!(state.all_articles().len(), 2);
        assert!(state.articles[&first_id].seen);
    }

    #[test]
    fn html_instead_of_feed_is_an_error() {
        let err = parse_feed_bytes(
            b"<!doctype html><html><body>hi</body></html>",
            "https://x.example/feed",
        );
        assert!(err.is_err());
    }
}
