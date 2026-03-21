use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Topic {
    pub name: String,
    pub feeds: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArticleEntry {
    pub id: String,
    pub topic: String,
    pub title: String,
    pub url: String,
    pub published: Option<DateTime<Utc>>,
    pub seen: bool,
    pub fetched_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppState {
    pub topics: HashMap<String, Topic>,
    pub articles: HashMap<String, ArticleEntry>,
}

impl AppState {
    pub fn state_dir() -> Result<PathBuf> {
        let cache = dirs::cache_dir().context("Could not determine cache directory")?;
        let dir = cache.join("paperboy");
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    pub fn state_file() -> Result<PathBuf> {
        Ok(Self::state_dir()?.join("state.json"))
    }

    pub fn load() -> Result<Self> {
        let path = Self::state_file()?;
        if path.exists() {
            let data = fs::read_to_string(&path)?;
            let state: AppState = serde_json::from_str(&data)?;
            Ok(state)
        } else {
            Ok(AppState::default())
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::state_file()?;
        let data = serde_json::to_string_pretty(self)?;
        fs::write(path, data)?;
        Ok(())
    }

    pub fn load_from(path: &PathBuf) -> Result<Self> {
        if path.exists() {
            let data = fs::read_to_string(path)?;
            let state: AppState = serde_json::from_str(&data)?;
            Ok(state)
        } else {
            Ok(AppState::default())
        }
    }

    pub fn save_to(&self, path: &PathBuf) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let data = serde_json::to_string_pretty(self)?;
        fs::write(path, data)?;
        Ok(())
    }

    pub fn add_topic(&mut self, name: &str, feed_url: &str) -> Result<()> {
        let topic = self.topics.entry(name.to_string()).or_insert_with(|| Topic {
            name: name.to_string(),
            feeds: Vec::new(),
        });
        if !topic.feeds.contains(&feed_url.to_string()) {
            topic.feeds.push(feed_url.to_string());
        }
        Ok(())
    }

    pub fn remove_topic(&mut self, name: &str) -> bool {
        self.topics.remove(name).is_some()
    }

    pub fn remove_feed(&mut self, topic_name: &str, feed_url: &str) -> bool {
        if let Some(topic) = self.topics.get_mut(topic_name) {
            let before = topic.feeds.len();
            topic.feeds.retain(|f| f != feed_url);
            topic.feeds.len() < before
        } else {
            false
        }
    }

    pub fn mark_seen(&mut self, id: &str) -> bool {
        if let Some(article) = self.articles.get_mut(id) {
            article.seen = true;
            true
        } else {
            false
        }
    }

    pub fn mark_unseen(&mut self, id: &str) -> bool {
        if let Some(article) = self.articles.get_mut(id) {
            article.seen = false;
            true
        } else {
            false
        }
    }

    pub fn articles_for_topic(&self, topic: &str) -> Vec<&ArticleEntry> {
        let mut articles: Vec<&ArticleEntry> = self
            .articles
            .values()
            .filter(|a| a.topic == topic)
            .collect();
        articles.sort_by(|a, b| b.fetched_at.cmp(&a.fetched_at));
        articles
    }

    pub fn all_articles(&self) -> Vec<&ArticleEntry> {
        let mut articles: Vec<&ArticleEntry> = self.articles.values().collect();
        articles.sort_by(|a, b| b.fetched_at.cmp(&a.fetched_at));
        articles
    }

    pub fn search_articles(&self, topic: Option<&str>, term: &str) -> Vec<&ArticleEntry> {
        let term_lower = term.to_lowercase();
        let mut results: Vec<&ArticleEntry> = self
            .articles
            .values()
            .filter(|a| {
                if let Some(t) = topic {
                    if a.topic != t {
                        return false;
                    }
                }
                a.title.to_lowercase().contains(&term_lower)
            })
            .collect();
        results.sort_by(|a, b| b.fetched_at.cmp(&a.fetched_at));
        results
    }
}

/// Generate a short 8-char ID from a UUID
pub fn short_id() -> String {
    uuid::Uuid::new_v4().to_string()[..8].to_string()
}
