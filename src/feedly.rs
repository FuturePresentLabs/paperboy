//! Feedly sync.
//!
//! Source of truth is the Feedly API v3 JSON: `GET /v3/subscriptions`
//! (each feed with its categories, title, and website) merged with
//! `GET /v3/collections` (category -> feeds, which catches memberships
//! subscriptions may flatten). That pair preserves title, htmlUrl
//! (Feedly's `website`), and multi-category membership exactly.
//! `GET /v3/opml` is only a fallback when subscriptions fails: OPML
//! outlines are single-parent, so a multi-category feed is duplicated
//! per category and website/title fidelity is weaker.
//!
//! The access token comes from `FEEDLY_ACCESS_TOKEN` in the
//! environment — in the spore it is injected by a Geode lease
//! (`geode://fungos/<person>/feedly`) at exec time. It is never
//! stored in state, never logged, and never printed.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::opml::{import_opml_str, slug};
use crate::state::{AppState, FeedSource};

pub const DEFAULT_API_BASE: &str = "https://cloud.feedly.com";
pub const TOKEN_ENV: &str = "FEEDLY_ACCESS_TOKEN";

/// One remote feed, normalized from subscriptions + collections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFeed {
    pub url: String,
    pub title: Option<String>,
    pub html_url: Option<String>,
    /// Topic slugs (Feedly category labels, slugged like OPML import).
    pub topics: BTreeSet<String>,
}

#[derive(Debug, Deserialize)]
struct Subscription {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    website: Option<String>,
    #[serde(default)]
    categories: Vec<Category>,
}

#[derive(Debug, Deserialize)]
struct Category {
    #[serde(default)]
    id: String,
    #[serde(default)]
    label: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Collection {
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    feeds: Vec<CollectionFeed>,
}

#[derive(Debug, Deserialize)]
struct CollectionFeed {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    website: Option<String>,
}

/// Feedly ids are `feed/<url>`; anything else (boards, topics) is not
/// a subscribable RSS feed and is skipped.
fn feed_url_from_id(id: &str) -> Option<String> {
    id.strip_prefix("feed/").map(|s| s.to_string())
}

fn category_topic(cat: &Category) -> Option<String> {
    if cat
        .id
        .rsplit('/')
        .next()
        .unwrap_or("")
        .starts_with("global.")
    {
        return None;
    }
    if let Some(label) = &cat.label {
        if !label.trim().is_empty() {
            return Some(slug(label));
        }
    }
    // id looks like user/<uuid>/category/<Label>; global.* are
    // Feedly's own pseudo-categories, not user topics.
    let tail = cat.id.rsplit('/').next().unwrap_or("");
    if tail.is_empty() || tail.starts_with("global.") {
        None
    } else {
        Some(slug(tail))
    }
}

/// Merge subscriptions + collections payloads into normalized remote
/// feeds. Pure: fixture-testable, no network.
pub fn parse_remote_feeds(
    subscriptions_json: &str,
    collections_json: Option<&str>,
) -> Result<Vec<RemoteFeed>> {
    let subs: Vec<Subscription> =
        serde_json::from_str(subscriptions_json).context("Parsing Feedly subscriptions")?;
    let mut by_url: BTreeMap<String, RemoteFeed> = BTreeMap::new();
    for sub in subs {
        let Some(url) = feed_url_from_id(&sub.id) else {
            continue;
        };
        let entry = by_url.entry(url.clone()).or_insert_with(|| RemoteFeed {
            url: url.clone(),
            title: None,
            html_url: None,
            topics: BTreeSet::new(),
        });
        if sub.title.is_some() {
            entry.title = sub.title;
        }
        if sub.website.is_some() {
            entry.html_url = sub.website;
        }
        for cat in &sub.categories {
            if let Some(topic) = category_topic(cat) {
                entry.topics.insert(topic);
            }
        }
    }
    if let Some(collections_json) = collections_json {
        let collections: Vec<Collection> =
            serde_json::from_str(collections_json).context("Parsing Feedly collections")?;
        for collection in collections {
            let Some(label) = collection.label.filter(|l| !l.trim().is_empty()) else {
                continue;
            };
            let topic = slug(&label);
            for feed in collection.feeds {
                let Some(url) = feed_url_from_id(&feed.id) else {
                    continue;
                };
                let entry = by_url.entry(url.clone()).or_insert_with(|| RemoteFeed {
                    url: url.clone(),
                    title: None,
                    html_url: None,
                    topics: BTreeSet::new(),
                });
                if entry.title.is_none() {
                    entry.title = feed.title;
                }
                if entry.html_url.is_none() {
                    entry.html_url = feed.website;
                }
                entry.topics.insert(topic.clone());
            }
        }
    }
    // A feed with no category at all still syncs, under the same
    // fallback OPML import uses.
    for feed in by_url.values_mut() {
        if feed.topics.is_empty() {
            feed.topics.insert("uncategorized".to_string());
        }
    }
    Ok(by_url.into_values().collect())
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct SyncReport {
    pub added: usize,
    pub removed: usize,
    pub unchanged: usize,
    /// Existing feeds whose title/htmlUrl/topics changed.
    pub updated: usize,
    pub feeds_total: usize,
    pub dry_run: bool,
}

/// Reconcile state against the remote Feedly set.
///
/// - New remote feed -> added (source feedly).
/// - Existing feed -> Feedly topics replace exactly the previous
///   Feedly topics; manual/OPML topics are untouched. Title/htmlUrl
///   refresh from Feedly when present.
/// - Feed previously synced from Feedly but absent remotely -> its
///   Feedly memberships are removed; if nothing else keeps it, the
///   feed (and its articles) is deleted. Counted as removed either way.
/// - Re-running with the same remote set is a no-op (all unchanged).
pub fn apply_sync(state: &mut AppState, remote: &[RemoteFeed], dry_run: bool) -> SyncReport {
    let mut working = if dry_run {
        state.clone()
    } else {
        std::mem::take(state)
    };
    let mut report = SyncReport {
        dry_run,
        ..Default::default()
    };
    let remote_urls: BTreeSet<&str> = remote.iter().map(|f| f.url.as_str()).collect();

    for feed in remote {
        match working.feeds.get(&feed.url).cloned() {
            None => {
                for topic in &feed.topics {
                    working.upsert_feed(
                        &feed.url,
                        topic,
                        feed.title.as_deref(),
                        feed.html_url.as_deref(),
                        FeedSource::Feedly,
                    );
                }
                if let Some(rec) = working.feeds.get_mut(&feed.url) {
                    rec.feedly_topics = feed.topics.iter().cloned().collect();
                }
                report.added += 1;
            }
            Some(existing) => {
                let new_topics: BTreeSet<String> = existing
                    .topics
                    .iter()
                    .filter(|t| !existing.feedly_topics.contains(t))
                    .cloned()
                    .chain(feed.topics.iter().cloned())
                    .collect();
                let title_changed = feed.title.is_some() && feed.title != existing.title;
                let html_changed = feed.html_url.is_some() && feed.html_url != existing.html_url;
                let topics_changed =
                    new_topics != existing.topics.iter().cloned().collect::<BTreeSet<_>>();
                let feedly_topics_changed = feed.topics
                    != existing
                        .feedly_topics
                        .iter()
                        .cloned()
                        .collect::<BTreeSet<_>>();
                if title_changed || html_changed || topics_changed || feedly_topics_changed {
                    report.updated += 1;
                } else {
                    report.unchanged += 1;
                }
                let rec = working.feeds.get_mut(&feed.url).unwrap();
                rec.topics = new_topics.into_iter().collect();
                rec.feedly_topics = feed.topics.iter().cloned().collect();
                if feed.title.is_some() {
                    rec.title = feed.title.clone();
                }
                if feed.html_url.is_some() {
                    rec.html_url = feed.html_url.clone();
                }
                rec.add_source(FeedSource::Feedly);
            }
        }
    }

    // Removals: feeds Feedly used to own that are gone remotely.
    let stale: Vec<String> = working
        .feeds
        .values()
        .filter(|f| !f.feedly_topics.is_empty() && !remote_urls.contains(f.url.as_str()))
        .map(|f| f.url.clone())
        .collect();
    for url in stale {
        report.removed += 1;
        let rec = working.feeds.get_mut(&url).unwrap();
        let feedly_topics = std::mem::take(&mut rec.feedly_topics);
        rec.topics.retain(|t| !feedly_topics.contains(t));
        rec.sources.retain(|s| *s != FeedSource::Feedly);
        if rec.topics.is_empty() {
            working.feeds.remove(&url);
            working.articles.retain(|_, a| a.feed_url != url);
        }
    }

    working.sync_article_topics();
    report.feeds_total = working.feeds.len();
    if !dry_run {
        *state = working;
    }
    report
}

fn feedly_get(api_base: &str, token: &str, path: &str) -> Result<String> {
    let client = crate::feed::http_client();
    let response = client
        .get(format!("{}{}", api_base.trim_end_matches('/'), path))
        .header("Authorization", format!("OAuth {}", token))
        .send()
        .with_context(|| format!("Feedly request failed: GET {}", path))?;
    let status = response.status();
    if !status.is_success() {
        // Status only: never echo headers or the token.
        anyhow::bail!("Feedly GET {} returned HTTP {}", path, status.as_u16());
    }
    Ok(response.text()?)
}

/// Full sync against the live Feedly API. Token from the environment
/// (Geode lease in the spore); absent token is a clean typed error.
pub fn sync_from_feedly(state: &mut AppState, api_base: &str, dry_run: bool) -> Result<SyncReport> {
    let token = std::env::var(TOKEN_ENV).map_err(|_| {
        anyhow::anyhow!(
            "{} is not set. In the spore it is injected by the Geode lease \
             geode://fungos/<person>/feedly; for a manual run, export it in \
             your shell. Paperboy never stores it.",
            TOKEN_ENV
        )
    })?;
    if token.trim().is_empty() {
        anyhow::bail!("{} is set but empty", TOKEN_ENV);
    }
    match feedly_get(api_base, &token, "/v3/subscriptions") {
        Ok(subscriptions) => {
            // Collections enrich membership; their failure degrades
            // to subscriptions-only rather than failing the sync.
            let collections = match feedly_get(api_base, &token, "/v3/collections") {
                Ok(c) => Some(c),
                Err(e) => {
                    eprintln!("Warning: {} (continuing with subscriptions only)", e);
                    None
                }
            };
            let remote = parse_remote_feeds(&subscriptions, collections.as_deref())?;
            Ok(apply_sync(state, &remote, dry_run))
        }
        Err(sub_err) => {
            // Fallback: OPML export. Weaker fidelity (see module docs)
            // and additive-only: no removal reconciliation.
            eprintln!(
                "Warning: {} — falling back to GET /v3/opml (additive import, no removals)",
                sub_err
            );
            let opml = feedly_get(api_base, &token, "/v3/opml")?;
            if dry_run {
                let mut clone = state.clone();
                let n = import_opml_str(&mut clone, &opml, "uncategorized", FeedSource::Feedly)?;
                return Ok(SyncReport {
                    added: n,
                    feeds_total: clone.feeds.len(),
                    dry_run: true,
                    ..Default::default()
                });
            }
            let before = state.feeds.len();
            let n = import_opml_str(state, &opml, "uncategorized", FeedSource::Feedly)?;
            Ok(SyncReport {
                added: state.feeds.len().saturating_sub(before),
                unchanged: n.saturating_sub(state.feeds.len().saturating_sub(before)),
                feeds_total: state.feeds.len(),
                dry_run: false,
                ..Default::default()
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUBSCRIPTIONS: &str = include_str!("../tests/fixtures/feedly-subscriptions.json");
    const COLLECTIONS: &str = include_str!("../tests/fixtures/feedly-collections.json");

    #[test]
    fn parse_subscriptions_and_collections_multi_category() {
        let remote = parse_remote_feeds(SUBSCRIPTIONS, Some(COLLECTIONS)).unwrap();
        // 3 subscribable feeds; the board entry is skipped.
        assert_eq!(remote.len(), 3);
        let shared = remote
            .iter()
            .find(|f| f.url == "https://shared.example/feed.xml")
            .unwrap();
        assert_eq!(shared.title.as_deref(), Some("Shared Feed"));
        assert_eq!(shared.html_url.as_deref(), Some("https://shared.example/"));
        // Tech from subscriptions, News only from collections.
        assert!(shared.topics.contains("tech"));
        assert!(shared.topics.contains("news"));
        let solo = remote
            .iter()
            .find(|f| f.url == "https://solo.example/rss")
            .unwrap();
        assert!(solo.topics.contains("uncategorized"));
    }

    #[test]
    fn sync_is_idempotent_and_reports_counts() {
        let remote = parse_remote_feeds(SUBSCRIPTIONS, Some(COLLECTIONS)).unwrap();
        let mut state = AppState::default();
        let first = apply_sync(&mut state, &remote, false);
        assert_eq!(first.added, 3);
        assert_eq!(first.removed, 0);
        assert_eq!(state.feeds.len(), 3);
        assert_eq!(
            state.feeds["https://shared.example/feed.xml"].topics,
            vec!["news", "tech"]
        );
        assert_eq!(
            state.feeds["https://shared.example/feed.xml"].source,
            FeedSource::Feedly
        );

        let second = apply_sync(&mut state, &remote, false);
        assert_eq!(second.added, 0);
        assert_eq!(second.removed, 0);
        assert_eq!(second.updated, 0);
        assert_eq!(second.unchanged, 3);
    }

    #[test]
    fn sync_dry_run_does_not_mutate() {
        let remote = parse_remote_feeds(SUBSCRIPTIONS, Some(COLLECTIONS)).unwrap();
        let mut state = AppState::default();
        let report = apply_sync(&mut state, &remote, true);
        assert_eq!(report.added, 3);
        assert!(report.dry_run);
        assert!(state.feeds.is_empty(), "dry-run left state untouched");
    }

    #[test]
    fn sync_removes_stale_feedly_feed_but_keeps_manual_topics() {
        let remote = parse_remote_feeds(SUBSCRIPTIONS, Some(COLLECTIONS)).unwrap();
        let mut state = AppState::default();
        apply_sync(&mut state, &remote, false);
        // Avery also filed the shared feed manually under "favorites".
        state.upsert_feed(
            "https://shared.example/feed.xml",
            "favorites",
            None,
            None,
            FeedSource::Manual,
        );
        // Remote now only has the solo feed.
        let smaller: Vec<RemoteFeed> = remote
            .iter()
            .filter(|f| f.url == "https://solo.example/rss")
            .cloned()
            .collect();
        let report = apply_sync(&mut state, &smaller, false);
        assert_eq!(report.removed, 2);
        // Shared feed survives on its manual topic alone.
        let shared = &state.feeds["https://shared.example/feed.xml"];
        assert_eq!(shared.topics, vec!["favorites"]);
        assert!(shared.feedly_topics.is_empty());
        // The other Feedly-only feed is gone entirely.
        assert!(!state.feeds.contains_key("https://rust.example/feed.xml"));
    }

    #[test]
    fn sync_updates_title_and_topics() {
        let remote = parse_remote_feeds(SUBSCRIPTIONS, None).unwrap();
        let mut state = AppState::default();
        apply_sync(&mut state, &remote, false);
        let mut changed = remote.clone();
        changed[0].title = Some("Renamed".into());
        changed[0].topics.insert("extra".into());
        let report = apply_sync(&mut state, &changed, false);
        assert_eq!(report.updated, 1);
        assert_eq!(
            state.feeds[&changed[0].url].title.as_deref(),
            Some("Renamed")
        );
        assert!(state.feeds[&changed[0].url]
            .topics
            .contains(&"extra".to_string()));
    }
}
