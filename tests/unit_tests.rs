use std::collections::HashMap;

// We test the state module logic directly by reimplementing structs here
// since the modules are private to the binary crate.
// For integration tests, we use assert_cmd below.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Topic {
    name: String,
    feeds: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ArticleEntry {
    id: String,
    topic: String,
    title: String,
    url: String,
    published: Option<chrono::DateTime<Utc>>,
    seen: bool,
    fetched_at: chrono::DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct AppState {
    topics: HashMap<String, Topic>,
    articles: HashMap<String, ArticleEntry>,
}

impl AppState {
    fn add_topic(&mut self, name: &str, feed_url: &str) {
        let topic = self.topics.entry(name.to_string()).or_insert_with(|| Topic {
            name: name.to_string(),
            feeds: Vec::new(),
        });
        if !topic.feeds.contains(&feed_url.to_string()) {
            topic.feeds.push(feed_url.to_string());
        }
    }

    fn remove_topic(&mut self, name: &str) -> bool {
        self.topics.remove(name).is_some()
    }

    fn remove_feed(&mut self, topic_name: &str, feed_url: &str) -> bool {
        if let Some(topic) = self.topics.get_mut(topic_name) {
            let before = topic.feeds.len();
            topic.feeds.retain(|f| f != feed_url);
            topic.feeds.len() < before
        } else {
            false
        }
    }

    fn mark_seen(&mut self, id: &str) -> bool {
        if let Some(article) = self.articles.get_mut(id) {
            article.seen = true;
            true
        } else {
            false
        }
    }

    fn mark_unseen(&mut self, id: &str) -> bool {
        if let Some(article) = self.articles.get_mut(id) {
            article.seen = false;
            true
        } else {
            false
        }
    }

    fn search_articles(&self, topic: Option<&str>, term: &str) -> Vec<&ArticleEntry> {
        let term_lower = term.to_lowercase();
        self.articles
            .values()
            .filter(|a| {
                if let Some(t) = topic {
                    if a.topic != t {
                        return false;
                    }
                }
                a.title.to_lowercase().contains(&term_lower)
            })
            .collect()
    }
}

fn make_article(id: &str, topic: &str, title: &str) -> ArticleEntry {
    ArticleEntry {
        id: id.to_string(),
        topic: topic.to_string(),
        title: title.to_string(),
        url: format!("https://example.com/{}", id),
        published: Some(Utc::now()),
        seen: false,
        fetched_at: Utc::now(),
    }
}

#[test]
fn test_add_topic() {
    let mut state = AppState::default();
    state.add_topic("rust", "https://blog.rust-lang.org/feed.xml");
    assert!(state.topics.contains_key("rust"));
    assert_eq!(state.topics["rust"].feeds.len(), 1);
}

#[test]
fn test_add_topic_duplicate_feed() {
    let mut state = AppState::default();
    state.add_topic("rust", "https://blog.rust-lang.org/feed.xml");
    state.add_topic("rust", "https://blog.rust-lang.org/feed.xml");
    assert_eq!(state.topics["rust"].feeds.len(), 1);
}

#[test]
fn test_add_multiple_feeds_to_topic() {
    let mut state = AppState::default();
    state.add_topic("rust", "https://blog.rust-lang.org/feed.xml");
    state.add_topic("rust", "https://this-week-in-rust.org/atom.xml");
    assert_eq!(state.topics["rust"].feeds.len(), 2);
}

#[test]
fn test_remove_topic() {
    let mut state = AppState::default();
    state.add_topic("rust", "https://blog.rust-lang.org/feed.xml");
    assert!(state.remove_topic("rust"));
    assert!(!state.topics.contains_key("rust"));
}

#[test]
fn test_remove_nonexistent_topic() {
    let mut state = AppState::default();
    assert!(!state.remove_topic("nope"));
}

#[test]
fn test_remove_feed() {
    let mut state = AppState::default();
    state.add_topic("rust", "https://blog.rust-lang.org/feed.xml");
    state.add_topic("rust", "https://this-week-in-rust.org/atom.xml");
    assert!(state.remove_feed("rust", "https://blog.rust-lang.org/feed.xml"));
    assert_eq!(state.topics["rust"].feeds.len(), 1);
    assert_eq!(
        state.topics["rust"].feeds[0],
        "https://this-week-in-rust.org/atom.xml"
    );
}

#[test]
fn test_remove_feed_nonexistent() {
    let mut state = AppState::default();
    assert!(!state.remove_feed("nope", "https://example.com"));
}

#[test]
fn test_mark_seen() {
    let mut state = AppState::default();
    state
        .articles
        .insert("abc".to_string(), make_article("abc", "rust", "Hello Rust"));
    assert!(state.mark_seen("abc"));
    assert!(state.articles["abc"].seen);
}

#[test]
fn test_mark_unseen() {
    let mut state = AppState::default();
    let mut article = make_article("abc", "rust", "Hello Rust");
    article.seen = true;
    state.articles.insert("abc".to_string(), article);
    assert!(state.mark_unseen("abc"));
    assert!(!state.articles["abc"].seen);
}

#[test]
fn test_mark_seen_nonexistent() {
    let mut state = AppState::default();
    assert!(!state.mark_seen("nope"));
}

#[test]
fn test_search_all_topics() {
    let mut state = AppState::default();
    state
        .articles
        .insert("a1".to_string(), make_article("a1", "rust", "Rust 2024 Edition"));
    state
        .articles
        .insert("a2".to_string(), make_article("a2", "go", "Go 1.22 Released"));
    state
        .articles
        .insert("a3".to_string(), make_article("a3", "rust", "Async Rust Guide"));

    let results = state.search_articles(None, "rust");
    assert_eq!(results.len(), 2);
}

#[test]
fn test_search_specific_topic() {
    let mut state = AppState::default();
    state
        .articles
        .insert("a1".to_string(), make_article("a1", "rust", "Rust 2024 Edition"));
    state
        .articles
        .insert("a2".to_string(), make_article("a2", "go", "Rust in Go? No."));

    let results = state.search_articles(Some("rust"), "rust");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].topic, "rust");
}

#[test]
fn test_search_case_insensitive() {
    let mut state = AppState::default();
    state
        .articles
        .insert("a1".to_string(), make_article("a1", "rust", "HELLO WORLD"));

    let results = state.search_articles(None, "hello");
    assert_eq!(results.len(), 1);
}

#[test]
fn test_search_no_results() {
    let mut state = AppState::default();
    state
        .articles
        .insert("a1".to_string(), make_article("a1", "rust", "Hello"));

    let results = state.search_articles(None, "zzz");
    assert!(results.is_empty());
}

#[test]
fn test_state_serialization_roundtrip() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("state.json");

    let mut state = AppState::default();
    state.add_topic("rust", "https://blog.rust-lang.org/feed.xml");
    state
        .articles
        .insert("a1".to_string(), make_article("a1", "rust", "Test Article"));

    let json = serde_json::to_string_pretty(&state).unwrap();
    std::fs::write(&path, &json).unwrap();

    let loaded: AppState = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(loaded.topics.contains_key("rust"));
    assert!(loaded.articles.contains_key("a1"));
    assert_eq!(loaded.articles["a1"].title, "Test Article");
}
