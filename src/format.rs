use clap::ValueEnum;
use serde::Serialize;

use crate::state::ArticleEntry;

#[derive(Debug, Clone, Copy, ValueEnum, Default)]
pub enum OutputFormat {
    #[default]
    Md,
    Json,
    Plain,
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
                    a.id, a.topic, date, a.title, status
                ));
            }
            out
        }
        OutputFormat::Json => {
            #[derive(Serialize)]
            struct ArticleJson<'a> {
                id: &'a str,
                topic: &'a str,
                title: &'a str,
                url: &'a str,
                published: Option<String>,
                seen: bool,
            }
            let items: Vec<ArticleJson> = articles
                .iter()
                .map(|a| ArticleJson {
                    id: &a.id,
                    topic: &a.topic,
                    title: &a.title,
                    url: &a.url,
                    published: a.published.map(|d| d.to_rfc3339()),
                    seen: a.seen,
                })
                .collect();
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
                    let date = a
                        .published
                        .map(|d| d.format("%Y-%m-%d").to_string())
                        .unwrap_or_default();
                    format!("{} | {} | {} | {}{}", a.id, a.topic, date, a.title, seen_marker)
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

pub fn format_fetch(title: &str, url: &str, markdown_body: &str, format: OutputFormat) -> String {
    match format {
        OutputFormat::Md => {
            format!("# {}\n\n**Source:** {}\n\n---\n\n{}\n\n---\n", title, url, markdown_body)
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
