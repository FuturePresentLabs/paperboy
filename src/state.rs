use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

/// Where a feed subscription came from. A feed can be known to more
/// than one source (e.g. added manually, then seen in Feedly); the
/// full set is in `FeedRecord::sources`, `source` is the first one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FeedSource {
    Manual,
    Feedly,
    Opml,
    /// Imported from a Surf browser-session capture (auth-walled or
    /// no-RSS source; Surf owns the browser, paperboy owns the import).
    Surf,
}

impl Default for FeedSource {
    fn default() -> Self {
        FeedSource::Manual
    }
}

/// State v2 feed record. Feeds are first-class (keyed by URL in
/// `AppState::feeds`); topics are memberships on the feed, so one
/// feed can live in several topics without being duplicated.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeedRecord {
    pub url: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub topics: Vec<String>,
    #[serde(default)]
    pub source: FeedSource,
    #[serde(default)]
    pub sources: Vec<FeedSource>,
    /// Topics that came from Feedly specifically, so a Feedly sync can
    /// remove exactly those memberships without touching manual ones.
    #[serde(default)]
    pub feedly_topics: Vec<String>,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub last_modified: Option<String>,
    #[serde(default)]
    pub last_fetch: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub consecutive_failures: u32,
}

impl FeedRecord {
    pub fn new(url: &str, topic: &str, source: FeedSource) -> Self {
        FeedRecord {
            url: url.to_string(),
            title: None,
            html_url: None,
            topics: vec![topic.to_string()],
            source,
            sources: vec![source],
            feedly_topics: Vec::new(),
            etag: None,
            last_modified: None,
            last_fetch: None,
            last_error: None,
            consecutive_failures: 0,
        }
    }

    pub fn add_topic(&mut self, topic: &str) {
        if !self.topics.iter().any(|t| t == topic) {
            self.topics.push(topic.to_string());
            self.topics.sort();
        }
    }

    pub fn add_source(&mut self, source: FeedSource) {
        if !self.sources.contains(&source) {
            self.sources.push(source);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArticleEntry {
    /// Stable id: first 16 hex chars of sha256(feed_url + "\n" + guid-or-url).
    /// Articles migrated from v1 keep their original short id.
    pub id: String,
    #[serde(default)]
    pub feed_url: String,
    /// Topic memberships, mirrored from the feed record so an article
    /// in a multi-topic feed appears under each topic. One record,
    /// one read state, shared across topics.
    #[serde(default)]
    pub topics: Vec<String>,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub guid: Option<String>,
    pub published: Option<DateTime<Utc>>,
    pub seen: bool,
    #[serde(default)]
    pub saved: bool,
    pub fetched_at: DateTime<Utc>,
}

impl ArticleEntry {
    pub fn primary_topic(&self) -> &str {
        self.topics.first().map(|s| s.as_str()).unwrap_or("")
    }
    /// Sort key: published when known, else when we first fetched it.
    pub fn sort_time(&self) -> DateTime<Utc> {
        self.published.unwrap_or(self.fetched_at)
    }
}

pub const STATE_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppState {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub feeds: HashMap<String, FeedRecord>,
    #[serde(default)]
    pub articles: HashMap<String, ArticleEntry>,
}

fn default_version() -> u32 {
    STATE_VERSION
}

impl Default for AppState {
    fn default() -> Self {
        AppState {
            version: STATE_VERSION,
            feeds: HashMap::new(),
            articles: HashMap::new(),
        }
    }
}

// ---- v1 shape, only for migration -------------------------------------------

#[derive(Debug, Deserialize)]
struct AppStateV1 {
    #[serde(default)]
    topics: HashMap<String, TopicV1>,
    #[serde(default)]
    articles: HashMap<String, ArticleV1>,
}

#[derive(Debug, Deserialize)]
struct TopicV1 {
    #[allow(dead_code)]
    name: String,
    #[serde(default)]
    feeds: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ArticleV1 {
    id: String,
    topic: String,
    title: String,
    url: String,
    published: Option<DateTime<Utc>>,
    seen: bool,
    fetched_at: DateTime<Utc>,
}

/// Parse state JSON of any known version. v1 (no `version`, topics of
/// bare URLs) migrates in place to v2: feeds become records (source
/// manual, title unknown), articles keep their original id and read
/// state, gaining topics=[v1 topic]. The next save writes v2.
pub fn parse_state(data: &str) -> Result<AppState> {
    let value: serde_json::Value =
        serde_json::from_str(data).context("State file is not valid JSON")?;
    let version = value.get("version").and_then(|v| v.as_u64());
    match version {
        Some(2) => Ok(serde_json::from_value(value)?),
        Some(other) => anyhow::bail!("Unsupported state version {}", other),
        None => {
            // v1, or an empty/partial file. A v2 file always carries
            // "version": 2 (we write it), so absence means v1.
            let v1: AppStateV1 = serde_json::from_value(value)
                .context("State file is neither v2 nor recognizable v1")?;
            Ok(migrate_v1(v1))
        }
    }
}

fn migrate_v1(v1: AppStateV1) -> AppState {
    let mut state = AppState::default();
    for (topic_name, topic) in &v1.topics {
        for url in &topic.feeds {
            let feed = state
                .feeds
                .entry(url.clone())
                .or_insert_with(|| FeedRecord::new(url, topic_name, FeedSource::Manual));
            feed.add_topic(topic_name);
        }
    }
    for (_, a) in v1.articles {
        state.articles.insert(
            a.id.clone(),
            ArticleEntry {
                id: a.id,
                // v1 never recorded which feed an article came from.
                feed_url: String::new(),
                topics: vec![a.topic],
                title: a.title,
                url: a.url.clone(),
                author: None,
                summary: None,
                guid: Some(a.url),
                published: a.published,
                seen: a.seen,
                saved: false,
                fetched_at: a.fetched_at,
            },
        );
    }
    state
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
        Self::load_from(&Self::state_file()?)
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::state_file()?)
    }

    pub fn load_from(path: &PathBuf) -> Result<Self> {
        if path.exists() {
            let data = fs::read_to_string(path)?;
            if data.trim().is_empty() {
                return Ok(AppState::default());
            }
            parse_state(&data)
        } else {
            Ok(AppState::default())
        }
    }

    pub fn save_to(&self, path: &PathBuf) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let data = serde_json::to_string_pretty(self)?;
        // Atomic replace + owner-only: reading history is personal.
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, data)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        }
        fs::rename(&tmp, path)?;
        Ok(())
    }

    // ---- topics / feeds ------------------------------------------------------

    /// All topic names, sorted.
    pub fn topic_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for feed in self.feeds.values() {
            for t in &feed.topics {
                if !names.contains(t) {
                    names.push(t.clone());
                }
            }
        }
        names.sort();
        names
    }

    pub fn feeds_for_topic(&self, topic: &str) -> Vec<&FeedRecord> {
        let mut feeds: Vec<&FeedRecord> = self
            .feeds
            .values()
            .filter(|f| f.topics.iter().any(|t| t == topic))
            .collect();
        feeds.sort_by(|a, b| a.url.cmp(&b.url));
        feeds
    }

    /// Add (or merge) a feed into a topic. Returns true if the feed
    /// record is new. Existing title/html_url are only filled in,
    /// never overwritten with empties.
    pub fn upsert_feed(
        &mut self,
        url: &str,
        topic: &str,
        title: Option<&str>,
        html_url: Option<&str>,
        source: FeedSource,
    ) -> bool {
        let is_new = !self.feeds.contains_key(url);
        let feed = self
            .feeds
            .entry(url.to_string())
            .or_insert_with(|| FeedRecord::new(url, topic, source));
        feed.add_topic(topic);
        feed.add_source(source);
        if let Some(t) = title {
            if !t.trim().is_empty() {
                feed.title = Some(t.trim().to_string());
            }
        }
        if let Some(h) = html_url {
            if !h.trim().is_empty() {
                feed.html_url = Some(h.trim().to_string());
            }
        }
        is_new
    }

    pub fn add_topic(&mut self, name: &str, feed_url: &str) -> Result<()> {
        self.upsert_feed(feed_url, name, None, None, FeedSource::Manual);
        Ok(())
    }

    /// Remove a topic everywhere. Feeds left with no topics are
    /// deleted, along with their articles; feeds in other topics
    /// (and their articles, read state intact) survive.
    pub fn remove_topic(&mut self, name: &str) -> bool {
        if !self.topic_names().iter().any(|t| t == name) {
            return false;
        }
        let mut orphaned: Vec<String> = Vec::new();
        for feed in self.feeds.values_mut() {
            feed.topics.retain(|t| t != name);
            feed.feedly_topics.retain(|t| t != name);
            if feed.topics.is_empty() {
                orphaned.push(feed.url.clone());
            }
        }
        for url in &orphaned {
            self.feeds.remove(url);
        }
        self.articles.retain(|_, a| {
            a.topics.retain(|t| t != name);
            !orphaned.contains(&a.feed_url) && !a.topics.is_empty()
        });
        true
    }

    /// Remove one feed from one topic. If that was its last topic the
    /// feed record and its articles go too.
    pub fn remove_feed(&mut self, topic_name: &str, feed_url: &str) -> bool {
        let Some(feed) = self.feeds.get_mut(feed_url) else {
            return false;
        };
        if !feed.topics.iter().any(|t| t == topic_name) {
            return false;
        }
        feed.topics.retain(|t| t != topic_name);
        feed.feedly_topics.retain(|t| t != topic_name);
        let orphaned = feed.topics.is_empty();
        if orphaned {
            self.feeds.remove(feed_url);
            self.articles.retain(|_, a| a.feed_url != feed_url);
        } else {
            for a in self.articles.values_mut() {
                if a.feed_url == feed_url {
                    a.topics.retain(|t| t != topic_name);
                }
            }
        }
        true
    }

    /// Mirror each feed's topics onto its articles. Called after any
    /// membership change (import, sync, topic edits).
    pub fn sync_article_topics(&mut self) {
        let topics_by_feed: HashMap<String, Vec<String>> = self
            .feeds
            .values()
            .map(|f| (f.url.clone(), f.topics.clone()))
            .collect();
        for a in self.articles.values_mut() {
            if let Some(topics) = topics_by_feed.get(&a.feed_url) {
                a.topics = topics.clone();
            }
        }
    }

    // ---- articles ------------------------------------------------------------

    pub fn mark_seen(&mut self, id: &str) -> bool {
        match self.articles.get_mut(id) {
            Some(a) => {
                a.seen = true;
                true
            }
            None => false,
        }
    }

    pub fn mark_unseen(&mut self, id: &str) -> bool {
        match self.articles.get_mut(id) {
            Some(a) => {
                a.seen = false;
                true
            }
            None => false,
        }
    }

    pub fn mark_saved(&mut self, id: &str, saved: bool) -> bool {
        match self.articles.get_mut(id) {
            Some(a) => {
                a.saved = saved;
                true
            }
            None => false,
        }
    }

    fn sorted(mut articles: Vec<&ArticleEntry>) -> Vec<&ArticleEntry> {
        articles.sort_by(|a, b| {
            b.sort_time()
                .cmp(&a.sort_time())
                .then_with(|| b.fetched_at.cmp(&a.fetched_at))
                .then_with(|| a.id.cmp(&b.id))
        });
        articles
    }

    pub fn articles_for_topic(&self, topic: &str) -> Vec<&ArticleEntry> {
        Self::sorted(
            self.articles
                .values()
                .filter(|a| a.topics.iter().any(|t| t == topic))
                .collect(),
        )
    }

    pub fn all_articles(&self) -> Vec<&ArticleEntry> {
        Self::sorted(self.articles.values().collect())
    }

    /// Case-insensitive substring search over title, summary, author.
    pub fn search_articles(&self, topic: Option<&str>, term: &str) -> Vec<&ArticleEntry> {
        let term_lower = term.to_lowercase();
        Self::sorted(
            self.articles
                .values()
                .filter(|a| {
                    if let Some(t) = topic {
                        if !a.topics.iter().any(|x| x == t) {
                            return false;
                        }
                    }
                    a.title.to_lowercase().contains(&term_lower)
                        || a.summary
                            .as_deref()
                            .map(|s| s.to_lowercase().contains(&term_lower))
                            .unwrap_or(false)
                        || a.author
                            .as_deref()
                            .map(|s| s.to_lowercase().contains(&term_lower))
                            .unwrap_or(false)
                })
                .collect(),
        )
    }
}

/// Stable article id: sha256(feed_url + "\n" + guid-or-url), 16 hex chars.
/// Same entry re-fetched, or seen via any of its feed's topics, is the
/// same article. The same guid in two different feeds is two articles.
pub fn stable_article_id(feed_url: &str, guid_or_url: &str) -> String {
    let digest = sha256_hex(format!("{}\n{}", feed_url, guid_or_url).as_bytes());
    digest[..16].to_string()
}

/// Minimal SHA-256 (FIPS 180-4), so stable ids need no new dependency.
/// Verified against the standard "abc" / empty-string vectors in tests.
pub fn sha256_hex(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (input.len() as u64) * 8;
    let mut msg = input.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|x| format!("{:08x}", x)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn stable_id_is_deterministic_and_feed_scoped() {
        let a = stable_article_id("https://example.com/feed", "guid-1");
        assert_eq!(a, stable_article_id("https://example.com/feed", "guid-1"));
        assert_eq!(a.len(), 16);
        assert_ne!(a, stable_article_id("https://other.example/feed", "guid-1"));
        assert_ne!(a, stable_article_id("https://example.com/feed", "guid-2"));
    }

    const V1_FIXTURE: &str = r#"{
      "topics": {
        "rust": {"name": "rust", "feeds": ["https://blog.rust-lang.org/feed.xml", "https://shared.example/feed"]},
        "news": {"name": "news", "feeds": ["https://shared.example/feed"]}
      },
      "articles": {
        "abc12345": {"id": "abc12345", "topic": "rust", "title": "Old Post",
                     "url": "https://example.com/old", "published": "2026-01-01T00:00:00Z",
                     "seen": true, "fetched_at": "2026-01-02T00:00:00Z"}
      }
    }"#;

    #[test]
    fn v1_migrates_to_v2() {
        let state = parse_state(V1_FIXTURE).unwrap();
        assert_eq!(state.version, 2);
        assert_eq!(state.feeds.len(), 2);
        // The shared feed was in two v1 topics; it keeps both.
        let shared = &state.feeds["https://shared.example/feed"];
        assert_eq!(shared.topics, vec!["news", "rust"]);
        assert_eq!(shared.source, FeedSource::Manual);
        assert!(shared.title.is_none());
        let article = &state.articles["abc12345"];
        assert_eq!(article.topics, vec!["rust"]);
        assert!(article.seen, "read state survives migration");
        assert!(!article.saved);
    }

    #[test]
    fn v2_roundtrips_and_future_version_rejected() {
        let mut state = AppState::default();
        state.add_topic("rust", "https://example.com/feed").unwrap();
        let json = serde_json::to_string(&state).unwrap();
        assert!(json.contains("\"version\":2"));
        let loaded = parse_state(&json).unwrap();
        assert_eq!(loaded.feeds.len(), 1);
        assert!(parse_state(r#"{"version": 99, "feeds": {}, "articles": {}}"#).is_err());
    }

    fn article(id: &str, topics: &[&str], published: Option<DateTime<Utc>>) -> ArticleEntry {
        ArticleEntry {
            id: id.into(),
            feed_url: "https://example.com/feed".into(),
            topics: topics.iter().map(|s| s.to_string()).collect(),
            title: format!("Title {}", id),
            url: format!("https://example.com/{}", id),
            author: None,
            summary: None,
            guid: None,
            published,
            seen: false,
            saved: false,
            fetched_at: Utc::now(),
        }
    }

    #[test]
    fn multi_topic_article_appears_in_each_topic_once() {
        let mut state = AppState::default();
        state.upsert_feed(
            "https://example.com/feed",
            "rust",
            None,
            None,
            FeedSource::Manual,
        );
        state.upsert_feed(
            "https://example.com/feed",
            "news",
            None,
            None,
            FeedSource::Manual,
        );
        let a = article("a1", &["news", "rust"], None);
        state.articles.insert(a.id.clone(), a);
        assert_eq!(state.articles_for_topic("rust").len(), 1);
        assert_eq!(state.articles_for_topic("news").len(), 1);
        assert_eq!(
            state.all_articles().len(),
            1,
            "one record, not one per topic"
        );
        state.mark_seen("a1");
        assert!(
            state.articles_for_topic("news")[0].seen,
            "read state shared"
        );
    }

    #[test]
    fn sort_by_published_desc_fallback_fetched() {
        let mut state = AppState::default();
        let old_pub = "2026-01-01T00:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let new_pub = "2026-06-01T00:00:00Z".parse::<DateTime<Utc>>().unwrap();
        // Fetched most recently but published long ago: must sort last.
        let mut a = article("a", &["t"], Some(old_pub));
        a.fetched_at = Utc::now();
        let b = article("b", &["t"], Some(new_pub));
        state.articles.insert("a".into(), a);
        state.articles.insert("b".into(), b);
        let order: Vec<&str> = state.all_articles().iter().map(|x| x.id.as_str()).collect();
        assert_eq!(order, vec!["b", "a"]);
    }

    #[test]
    fn search_covers_summary_and_author() {
        let mut state = AppState::default();
        let mut a = article("a", &["t"], None);
        a.summary = Some("About sailboats and rigging".into());
        let mut b = article("b", &["t"], None);
        b.author = Some("Ada Lovelace".into());
        state.articles.insert("a".into(), a);
        state.articles.insert("b".into(), b);
        assert_eq!(state.search_articles(None, "SAILBOATS").len(), 1);
        assert_eq!(state.search_articles(None, "lovelace").len(), 1);
        assert_eq!(state.search_articles(Some("other"), "lovelace").len(), 0);
    }

    #[test]
    fn remove_topic_keeps_multi_topic_feed_and_articles() {
        let mut state = AppState::default();
        state.upsert_feed(
            "https://example.com/feed",
            "rust",
            None,
            None,
            FeedSource::Manual,
        );
        state.upsert_feed(
            "https://example.com/feed",
            "news",
            None,
            None,
            FeedSource::Manual,
        );
        state.upsert_feed(
            "https://only.example/feed",
            "rust",
            None,
            None,
            FeedSource::Manual,
        );
        let a = article("a1", &["news", "rust"], None);
        state.articles.insert(a.id.clone(), a);
        assert!(state.remove_topic("rust"));
        assert!(state.feeds.contains_key("https://example.com/feed"));
        assert!(!state.feeds.contains_key("https://only.example/feed"));
        assert_eq!(state.articles["a1"].topics, vec!["news"]);
        assert!(!state.remove_topic("rust"));
    }
}
