//! Surf source import.
//!
//! Surf (FuturePresentLabs/surf) is paperboy's browser source
//! adapter. For Feedly sign-in/OPML export and any auth-walled or
//! no-RSS source, paperboy does not embed a browser and does not
//! scrape with reqwest: the host requests a Surf session
//! (`surf_open` / `surf_observe` / `surf_read` / `surf_act`,
//! revision-bound, credential fill via the host broker only —
//! `surf_fill_credential`, exact-origin, no secret in or out), the
//! peek stream (`media.video_stream.v1`) goes to Canvas for viewing
//! (viewing is not control), and paperboy consumes the resulting
//! capture here as a source import with provenance.
//!
//! Capture shapes accepted:
//! - `paperboy.surf-import@1` JSON envelope with either an `opml`
//!   string or a `feeds` array, plus provenance (origin, session id,
//!   observation revision, captured_at).
//! - Raw OPML text (provenance recorded as bare-opml).
//!
//! An envelope carrying credential material (token/password/cookie/
//! credential keys with values) is refused outright: secrets belong
//! to the host broker and the Geode lease, never to paperboy state.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::opml::{import_opml_str, slug};
use crate::state::{AppState, FeedSource};

#[derive(Debug, Deserialize)]
pub struct SurfEnvelope {
    #[serde(default)]
    pub schema: Option<String>,
    /// e.g. "feedly"
    #[serde(default)]
    pub source: Option<String>,
    /// Exact HTTPS origin the Surf session was bound to.
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    /// Observation revision the capture was taken at.
    #[serde(default)]
    pub revision: Option<u64>,
    #[serde(default)]
    pub captured_at: Option<String>,
    #[serde(default)]
    pub opml: Option<String>,
    #[serde(default)]
    pub feeds: Option<Vec<SurfFeed>>,
}

#[derive(Debug, Deserialize)]
pub struct SurfFeed {
    #[serde(default)]
    pub title: Option<String>,
    pub xml_url: String,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub categories: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SurfImportReport {
    pub imported: usize,
    pub source: String,
    pub origin: Option<String>,
    pub session_id: Option<String>,
    pub revision: Option<u64>,
    pub captured_at: Option<String>,
    pub provenance: String,
}

const FORBIDDEN_KEYS: &[&str] = &[
    "token",
    "access_token",
    "refresh_token",
    "password",
    "cookie",
    "cookies",
    "credential",
    "credentials",
    "authorization",
    "secret",
];

fn reject_credential_material(value: &serde_json::Value) -> Result<()> {
    match value {
        serde_json::Value::Object(map) => {
            for (key, v) in map {
                if FORBIDDEN_KEYS.contains(&key.to_lowercase().as_str())
                    && !v.is_null()
                    && v.as_str().map(|s| !s.is_empty()).unwrap_or(true)
                {
                    anyhow::bail!(
                        "Surf capture carries credential material in field '{}'; refusing. \
                         Credentials stay with the host broker / Geode lease, never in paperboy.",
                        key
                    );
                }
                reject_credential_material(v)?;
            }
            Ok(())
        }
        serde_json::Value::Array(items) => {
            for item in items {
                reject_credential_material(item)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Import a Surf capture (envelope JSON or raw OPML) into state.
/// Feeds land with source=surf; categories become topics, merged
/// multi-category exactly like OPML/Feedly import.
pub fn import_surf_capture(
    state: &mut AppState,
    content: &str,
    fallback_topic: &str,
) -> Result<SurfImportReport> {
    let trimmed = content.trim_start();
    if !trimmed.starts_with('{') {
        // Raw OPML produced by the Surf session (e.g. Feedly export).
        let imported = import_opml_str(state, content, fallback_topic, FeedSource::Surf)?;
        return Ok(SurfImportReport {
            imported,
            source: "surf".into(),
            origin: None,
            session_id: None,
            revision: None,
            captured_at: None,
            provenance: "surf:bare-opml".into(),
        });
    }

    let value: serde_json::Value =
        serde_json::from_str(content).context("Surf capture is not valid JSON")?;
    reject_credential_material(&value)?;
    let envelope: SurfEnvelope =
        serde_json::from_value(value).context("Surf capture envelope shape")?;
    if let Some(schema) = &envelope.schema {
        if schema != "paperboy.surf-import@1" {
            anyhow::bail!("Unsupported Surf capture schema '{}'", schema);
        }
    }
    if let Some(origin) = &envelope.origin {
        if !origin.starts_with("https://") {
            anyhow::bail!("Surf capture origin must be https, got '{}'", origin);
        }
    }

    let imported = if let Some(opml) = &envelope.opml {
        import_opml_str(state, opml, fallback_topic, FeedSource::Surf)?
    } else if let Some(feeds) = &envelope.feeds {
        let mut distinct = std::collections::HashSet::new();
        for feed in feeds {
            let topics: Vec<String> = if feed.categories.is_empty() {
                vec![fallback_topic.to_string()]
            } else {
                feed.categories.iter().map(|c| slug(c)).collect()
            };
            for topic in &topics {
                state.upsert_feed(
                    &feed.xml_url,
                    topic,
                    feed.title.as_deref(),
                    feed.html_url.as_deref(),
                    FeedSource::Surf,
                );
            }
            distinct.insert(feed.xml_url.clone());
        }
        state.sync_article_topics();
        distinct.len()
    } else {
        anyhow::bail!("Surf capture envelope has neither 'opml' nor 'feeds'");
    };

    let source = envelope.source.clone().unwrap_or_else(|| "surf".into());
    Ok(SurfImportReport {
        imported,
        provenance: format!(
            "surf:{} session={} revision={}",
            source,
            envelope.session_id.as_deref().unwrap_or("unknown"),
            envelope
                .revision
                .map(|r| r.to_string())
                .unwrap_or_else(|| "unknown".into())
        ),
        source,
        origin: envelope.origin,
        session_id: envelope.session_id,
        revision: envelope.revision,
        captured_at: envelope.captured_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENVELOPE: &str = include_str!("../tests/fixtures/surf-feedly-import.json");

    #[test]
    fn import_surf_envelope_with_provenance() {
        let mut state = AppState::default();
        let report = import_surf_capture(&mut state, ENVELOPE, "uncategorized").unwrap();
        assert_eq!(report.imported, 2);
        assert_eq!(report.source, "feedly");
        assert_eq!(report.origin.as_deref(), Some("https://feedly.com"));
        assert_eq!(report.revision, Some(7));
        assert!(report.provenance.contains("surf:feedly"));
        let shared = &state.feeds["https://shared.example/feed.xml"];
        assert_eq!(shared.topics, vec!["news", "tech"]);
        assert_eq!(shared.source, FeedSource::Surf);
        assert_eq!(shared.title.as_deref(), Some("Shared Feed"));
    }

    #[test]
    fn import_surf_raw_opml() {
        let mut state = AppState::default();
        let opml = r#"<opml version="2.0"><body><outline text="Tech">
          <outline text="A" xmlUrl="https://a.example/feed" htmlUrl="https://a.example/"/>
          </outline></body></opml>"#;
        let report = import_surf_capture(&mut state, opml, "uncategorized").unwrap();
        assert_eq!(report.imported, 1);
        assert_eq!(
            state.feeds["https://a.example/feed"].source,
            FeedSource::Surf
        );
    }

    #[test]
    fn surf_envelope_with_credential_material_refused() {
        let mut state = AppState::default();
        let bad = r#"{"schema":"paperboy.surf-import@1","source":"feedly",
                      "origin":"https://feedly.com","access_token":"nope",
                      "feeds":[{"xml_url":"https://a.example/feed"}]}"#;
        let err = import_surf_capture(&mut state, bad, "uncategorized").unwrap_err();
        assert!(format!("{}", err).contains("credential material"));
        assert!(
            state.feeds.is_empty(),
            "nothing imported from a tainted capture"
        );
    }

    #[test]
    fn surf_envelope_feeds_array_multi_category() {
        let mut state = AppState::default();
        let env = r#"{"schema":"paperboy.surf-import@1","source":"example",
                      "origin":"https://example.com","session_id":"s1","revision":3,
                      "feeds":[{"title":"A","xml_url":"https://a.example/feed",
                                "html_url":"https://a.example/",
                                "categories":["Tech","News"]}]}"#;
        let report = import_surf_capture(&mut state, env, "uncategorized").unwrap();
        assert_eq!(report.imported, 1);
        assert_eq!(
            state.feeds["https://a.example/feed"].topics,
            vec!["news", "tech"]
        );
    }
}
