use clap::ValueEnum;
use serde::Serialize;

use crate::state::{AppState, ArticleEntry, FeedRecord};

#[derive(Debug, Clone, Copy, ValueEnum, Default)]
pub enum OutputFormat {
    #[default]
    Md,
    Json,
    Plain,
}

/// The machine contract for one article. `topic` (first membership)
/// is kept for v1 consumers; `topics` is the full membership list.
#[derive(Serialize)]
pub struct ArticleJson<'a> {
    pub id: &'a str,
    pub topic: &'a str,
    pub topics: &'a [String],
    pub feed_url: &'a str,
    pub title: &'a str,
    pub url: &'a str,
    pub author: Option<&'a str>,
    pub summary: Option<&'a str>,
    pub published: Option<String>,
    pub seen: bool,
    pub saved: bool,
}

pub fn article_json(a: &ArticleEntry) -> ArticleJson<'_> {
    ArticleJson {
        id: &a.id,
        topic: a.primary_topic(),
        topics: &a.topics,
        feed_url: &a.feed_url,
        title: &a.title,
        url: &a.url,
        author: a.author.as_deref(),
        summary: a.summary.as_deref(),
        published: a.published.map(|d| d.to_rfc3339()),
        seen: a.seen,
        saved: a.saved,
    }
}

pub fn format_article_list(articles: &[&ArticleEntry], format: OutputFormat) -> String {
    match format {
        OutputFormat::Md => {
            if articles.is_empty() {
                return "No articles found.".to_string();
            }
            let mut out = String::from("| ID | Topic | Date | Title | Status |\n");
            out.push_str("|---|---|---|---|---|\n");
            for a in articles {
                let date = a
                    .published
                    .map(|d| d.format("%Y-%m-%d").to_string())
                    .unwrap_or_default();
                let status = if a.seen { "read" } else { "unread" };
                out.push_str(&format!(
                    "| {} | {} | {} | {} | {} |\n",
                    a.id,
                    a.topics.join(","),
                    date,
                    a.title.replace('|', "\\|"),
                    status
                ));
            }
            out
        }
        OutputFormat::Json => {
            let items: Vec<ArticleJson> = articles.iter().map(|a| article_json(a)).collect();
            serde_json::to_string_pretty(&items).unwrap_or_default()
        }
        OutputFormat::Plain => {
            if articles.is_empty() {
                return "No articles found.".to_string();
            }
            articles
                .iter()
                .map(|a| {
                    let seen_marker = if a.seen { " [read]" } else { "" };
                    let saved_marker = if a.saved { " [saved]" } else { "" };
                    let date = a
                        .published
                        .map(|d| d.format("%Y-%m-%d").to_string())
                        .unwrap_or_default();
                    format!(
                        "{} | {} | {} | {}{}{}",
                        a.id,
                        a.primary_topic(),
                        date,
                        a.title,
                        seen_marker,
                        saved_marker
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
    }
}

#[derive(Serialize)]
pub struct SummaryData {
    pub topics: Vec<TopicSummary>,
    pub total_feeds: usize,
    pub total_articles: usize,
    pub unread_articles: usize,
    pub read_articles: usize,
}

#[derive(Serialize)]
pub struct TopicSummary {
    pub name: String,
    pub feeds: usize,
    pub articles: usize,
    pub unread: usize,
}

pub fn summary_data(state: &AppState) -> SummaryData {
    let topics: Vec<TopicSummary> = state
        .topic_names()
        .iter()
        .map(|name| {
            let articles = state.articles_for_topic(name);
            TopicSummary {
                name: name.clone(),
                feeds: state.feeds_for_topic(name).len(),
                articles: articles.len(),
                unread: articles.iter().filter(|a| !a.seen).count(),
            }
        })
        .collect();
    let total_articles = state.articles.len();
    let unread_articles = state.articles.values().filter(|a| !a.seen).count();
    SummaryData {
        topics,
        total_feeds: state.feeds.len(),
        total_articles,
        unread_articles,
        read_articles: total_articles - unread_articles,
    }
}

pub fn format_summary(summary: &SummaryData, format: OutputFormat) -> String {
    match format {
        OutputFormat::Md => {
            let mut out = String::from("# Paperboy Summary\n\n");
            out.push_str(&format!(
                "- **Topics:** {}\n- **Feeds:** {}\n- **Articles:** {} ({} unread, {} read)\n\n",
                summary.topics.len(),
                summary.total_feeds,
                summary.total_articles,
                summary.unread_articles,
                summary.read_articles,
            ));
            if !summary.topics.is_empty() {
                out.push_str("| Topic | Feeds | Articles | Unread |\n");
                out.push_str("|---|---|---|---|\n");
                for t in &summary.topics {
                    out.push_str(&format!(
                        "| {} | {} | {} | {} |\n",
                        t.name, t.feeds, t.articles, t.unread
                    ));
                }
            }
            out
        }
        OutputFormat::Json => serde_json::to_string_pretty(summary).unwrap_or_default(),
        OutputFormat::Plain => {
            let mut out = format!(
                "Topics: {}\nFeeds: {}\nArticles: {} ({} unread, {} read)\n",
                summary.topics.len(),
                summary.total_feeds,
                summary.total_articles,
                summary.unread_articles,
                summary.read_articles,
            );
            for t in &summary.topics {
                out.push_str(&format!(
                    "  {} — {} feed(s), {} article(s), {} unread\n",
                    t.name, t.feeds, t.articles, t.unread
                ));
            }
            out
        }
    }
}

#[derive(Serialize)]
pub struct FeedHealth<'a> {
    pub url: &'a str,
    pub title: Option<&'a str>,
    pub html_url: Option<&'a str>,
    pub topics: &'a [String],
    pub source: crate::state::FeedSource,
    pub last_fetch: Option<String>,
    pub last_error: Option<&'a str>,
    pub consecutive_failures: u32,
    pub has_etag: bool,
    pub has_last_modified: bool,
}

pub fn feed_health(f: &FeedRecord) -> FeedHealth<'_> {
    FeedHealth {
        url: &f.url,
        title: f.title.as_deref(),
        html_url: f.html_url.as_deref(),
        topics: &f.topics,
        source: f.source,
        last_fetch: f.last_fetch.map(|d| d.to_rfc3339()),
        last_error: f.last_error.as_deref(),
        consecutive_failures: f.consecutive_failures,
        has_etag: f.etag.is_some(),
        has_last_modified: f.last_modified.is_some(),
    }
}

pub fn format_health(state: &AppState, format: OutputFormat) -> String {
    let mut feeds: Vec<&FeedRecord> = state.feeds.values().collect();
    feeds.sort_by(|a, b| a.url.cmp(&b.url));
    let failing = feeds.iter().filter(|f| f.last_error.is_some()).count();
    match format {
        OutputFormat::Json => {
            #[derive(Serialize)]
            struct Health<'a> {
                total_feeds: usize,
                failing_feeds: usize,
                feeds: Vec<FeedHealth<'a>>,
            }
            serde_json::to_string_pretty(&Health {
                total_feeds: feeds.len(),
                failing_feeds: failing,
                feeds: feeds.iter().map(|f| feed_health(f)).collect(),
            })
            .unwrap_or_default()
        }
        _ => {
            if feeds.is_empty() {
                return "No feeds configured.".to_string();
            }
            let mut out = format!("{} feed(s), {} failing\n", feeds.len(), failing);
            for f in feeds {
                let status = match &f.last_error {
                    Some(e) => format!("ERROR ({}x): {}", f.consecutive_failures, e),
                    None => "ok".to_string(),
                };
                out.push_str(&format!(
                    "{} | {} | last_fetch={} | {}\n",
                    f.url,
                    f.topics.join(","),
                    f.last_fetch
                        .map(|d| d.to_rfc3339())
                        .unwrap_or_else(|| "never".into()),
                    status
                ));
            }
            out
        }
    }
}

pub fn format_status(state: &AppState, format: OutputFormat) -> String {
    let summary = summary_data(state);
    let failing = state
        .feeds
        .values()
        .filter(|f| f.last_error.is_some())
        .count();
    let last_refresh = state.feeds.values().filter_map(|f| f.last_fetch).max();
    match format {
        OutputFormat::Json => {
            #[derive(Serialize)]
            struct Status {
                version: u32,
                topics: usize,
                total_feeds: usize,
                failing_feeds: usize,
                total_articles: usize,
                unread_articles: usize,
                saved_articles: usize,
                last_refresh: Option<String>,
            }
            serde_json::to_string_pretty(&Status {
                version: state.version,
                topics: summary.topics.len(),
                total_feeds: summary.total_feeds,
                failing_feeds: failing,
                total_articles: summary.total_articles,
                unread_articles: summary.unread_articles,
                saved_articles: state.articles.values().filter(|a| a.saved).count(),
                last_refresh: last_refresh.map(|d| d.to_rfc3339()),
            })
            .unwrap_or_default()
        }
        _ => format!(
            "paperboy state v{}: {} topic(s), {} feed(s) ({} failing), {} article(s) ({} unread), last_refresh={}\n",
            state.version,
            summary.topics.len(),
            summary.total_feeds,
            failing,
            summary.total_articles,
            summary.unread_articles,
            last_refresh
                .map(|d| d.to_rfc3339())
                .unwrap_or_else(|| "never".into())
        ),
    }
}

pub fn format_topics(state: &AppState, format: OutputFormat) -> String {
    match format {
        OutputFormat::Json => {
            #[derive(Serialize)]
            struct TopicJson<'a> {
                name: &'a str,
                feeds: Vec<FeedHealth<'a>>,
                articles: usize,
                unread: usize,
            }
            let names = state.topic_names();
            let topics: Vec<TopicJson> = names
                .iter()
                .map(|name| {
                    let articles = state.articles_for_topic(name);
                    TopicJson {
                        name,
                        feeds: state
                            .feeds_for_topic(name)
                            .iter()
                            .map(|f| feed_health(f))
                            .collect(),
                        articles: articles.len(),
                        unread: articles.iter().filter(|a| !a.seen).count(),
                    }
                })
                .collect();
            serde_json::to_string_pretty(&topics).unwrap_or_default()
        }
        _ => {
            if state.feeds.is_empty() {
                return "No topics configured. Use `paperboy topic add <name> <url>` to add one.\n"
                    .to_string();
            }
            let mut out = String::new();
            for name in state.topic_names() {
                out.push_str(&format!("## {}\n", name));
                for feed in state.feeds_for_topic(&name) {
                    match &feed.title {
                        Some(title) => out.push_str(&format!("  - {} ({})\n", title, feed.url)),
                        None => out.push_str(&format!("  - {}\n", feed.url)),
                    }
                }
                out.push_str(&format!(
                    "  ({} articles)\n\n",
                    state.articles_for_topic(&name).len()
                ));
            }
            out
        }
    }
}

pub fn format_fetch(title: &str, url: &str, markdown_body: &str, format: OutputFormat) -> String {
    match format {
        OutputFormat::Md => {
            format!(
                "# {}\n\n**Source:** {}\n\n---\n\n{}\n\n---\n",
                title, url, markdown_body
            )
        }
        OutputFormat::Json => {
            #[derive(Serialize)]
            struct FetchJson<'a> {
                title: &'a str,
                url: &'a str,
                content: &'a str,
            }
            serde_json::to_string_pretty(&FetchJson {
                title,
                url,
                content: markdown_body,
            })
            .unwrap_or_default()
        }
        OutputFormat::Plain => {
            format!("{}\n{}\n\n{}\n", title, url, markdown_body)
        }
    }
}
