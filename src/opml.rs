use anyhow::{Context, Result};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::fs;
use std::path::Path;

use crate::state::{AppState, FeedSource};

#[derive(Debug, Clone)]
pub struct OpmlFeed {
    pub title: String,
    pub xml_url: String,
    pub html_url: Option<String>,
    pub category: String,
}

/// Parse an OPML document and return feeds with their categories.
/// A feed listed under several category outlines appears once per
/// category here; `import_opml_str` merges those into one feed
/// record with several topics, preserving title and htmlUrl.
/// A comma-separated `category` attribute on the feed outline also
/// counts (first entry wins per outline occurrence).
pub fn parse_opml(content: &str) -> Result<Vec<OpmlFeed>> {
    let mut reader = Reader::from_str(content);
    let mut feeds = Vec::new();
    let mut category_stack: Vec<String> = Vec::new();
    let mut buf = Vec::new();

    fn attrs(
        e: &quick_xml::events::BytesStart,
    ) -> (String, String, String, Option<String>, String) {
        let (mut title, mut xml_url, mut text, mut html_url, mut category) = (
            String::new(),
            String::new(),
            String::new(),
            None,
            String::new(),
        );
        for attr in e.attributes().flatten() {
            // Attribute values arrive XML-escaped (&amp; etc.); a feed
            // URL with a query string must be unescaped or it 404s.
            let raw = String::from_utf8_lossy(&attr.value);
            let value = quick_xml::escape::unescape(&raw)
                .map(|v| v.into_owned())
                .unwrap_or_else(|_| raw.into_owned());
            match attr.key.as_ref() {
                b"xmlUrl" => xml_url = value,
                b"title" => title = value,
                b"text" => text = value,
                b"htmlUrl" => html_url = Some(value),
                b"category" => category = value,
                _ => {}
            }
        }
        (title, xml_url, text, html_url, category)
    }

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) if e.name().as_ref() == b"outline" => {
                let (title, xml_url, text, html_url, category_attr) = attrs(e);
                if !xml_url.is_empty() {
                    let feed_title = if !title.is_empty() { title } else { text };
                    let category = if !category_attr.is_empty() {
                        category_attr
                            .split(',')
                            .next()
                            .unwrap_or("")
                            .trim()
                            .to_string()
                    } else {
                        category_stack.last().cloned().unwrap_or_default()
                    };
                    feeds.push(OpmlFeed {
                        title: feed_title,
                        xml_url,
                        html_url,
                        category,
                    });
                }
            }
            Ok(Event::Start(ref e)) if e.name().as_ref() == b"outline" => {
                let (title, xml_url, text, html_url, category_attr) = attrs(e);
                if !xml_url.is_empty() {
                    let feed_title = if !title.is_empty() {
                        title.clone()
                    } else {
                        text.clone()
                    };
                    let category = if !category_attr.is_empty() {
                        category_attr
                            .split(',')
                            .next()
                            .unwrap_or("")
                            .trim()
                            .to_string()
                    } else {
                        category_stack.last().cloned().unwrap_or_default()
                    };
                    feeds.push(OpmlFeed {
                        title: feed_title,
                        xml_url,
                        html_url,
                        category,
                    });
                }
                let cat = if !text.is_empty() { text } else { title };
                category_stack.push(cat);
            }
            Ok(Event::End(ref e)) if e.name().as_ref() == b"outline" => {
                category_stack.pop();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(anyhow::anyhow!("Error parsing OPML: {}", e)),
            _ => {}
        }
        buf.clear();
    }
    Ok(feeds)
}

/// Import OPML content into state. Categories become topics (slugged);
/// feeds without a category use the fallback topic. The same feed
/// under several categories merges into one record with all topics,
/// title/htmlUrl preserved. Returns the number of distinct feeds.
pub fn import_opml_str(
    state: &mut AppState,
    content: &str,
    fallback_topic: &str,
    source: FeedSource,
) -> Result<usize> {
    let feeds = parse_opml(content)?;
    let mut distinct = std::collections::HashSet::new();
    for feed in &feeds {
        let topic = if feed.category.is_empty() {
            fallback_topic.to_string()
        } else {
            slug(&feed.category)
        };
        let title = if feed.title.is_empty() {
            None
        } else {
            Some(feed.title.as_str())
        };
        state.upsert_feed(
            &feed.xml_url,
            &topic,
            title,
            feed.html_url.as_deref(),
            source,
        );
        distinct.insert(feed.xml_url.clone());
    }
    state.sync_article_topics();
    Ok(distinct.len())
}

pub fn import_opml(state: &mut AppState, path: &Path, fallback_topic: &str) -> Result<usize> {
    let content = fs::read_to_string(path)
        .with_context(|| format!("Failed to read OPML file: {:?}", path))?;
    import_opml_str(state, &content, fallback_topic, FeedSource::Opml)
}

/// Export feeds as OPML. A multi-topic feed appears under each of its
/// topics (OPML outlines are single-parent), with title and htmlUrl,
/// so export -> import round-trips multi-category membership.
pub fn export_opml(state: &AppState) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head><title>Paperboy Feeds</title></head>\n  <body>\n",
    );
    for topic in state.topic_names() {
        out.push_str(&format!("    <outline text=\"{}\">\n", xml_escape(&topic)));
        for feed in state.feeds_for_topic(&topic) {
            let title = feed.title.as_deref().unwrap_or(&feed.url);
            let html = feed
                .html_url
                .as_deref()
                .map(|h| format!(" htmlUrl=\"{}\"", xml_escape(h)))
                .unwrap_or_default();
            out.push_str(&format!(
                "      <outline text=\"{}\" title=\"{}\" type=\"rss\" xmlUrl=\"{}\"{}/>\n",
                xml_escape(title),
                xml_escape(title),
                xml_escape(&feed.url),
                html,
            ));
        }
        out.push_str("    </outline>\n");
    }
    out.push_str("  </body>\n</opml>\n");
    out
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Convert a category name to a lowercase slug for use as a topic name.
pub fn slug(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_OPML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<opml version="2.0">
  <head><title>My Feeds</title></head>
  <body>
    <outline text="Tech" title="Tech">
      <outline text="Rust Blog" title="Rust Blog" type="rss" xmlUrl="https://blog.rust-lang.org/feed.xml" htmlUrl="https://blog.rust-lang.org"/>
      <outline text="This Week in Rust" title="This Week in Rust" type="rss" xmlUrl="https://this-week-in-rust.org/atom.xml"/>
    </outline>
    <outline text="News">
      <outline text="BBC" type="rss" xmlUrl="https://feeds.bbci.co.uk/news/rss.xml"/>
    </outline>
    <outline text="Uncategorized Feed" type="rss" xmlUrl="https://example.com/feed.xml"/>
  </body>
</opml>"#;

    #[test]
    fn test_parse_opml_feed_count() {
        let feeds = parse_opml(SAMPLE_OPML).unwrap();
        assert_eq!(feeds.len(), 4);
    }

    #[test]
    fn test_parse_opml_categories() {
        let feeds = parse_opml(SAMPLE_OPML).unwrap();
        let rust = feeds
            .iter()
            .find(|f| f.xml_url.contains("rust-lang"))
            .unwrap();
        assert_eq!(rust.category, "Tech");
        assert_eq!(rust.title, "Rust Blog");

        let bbc = feeds.iter().find(|f| f.xml_url.contains("bbci")).unwrap();
        assert_eq!(bbc.category, "News");

        let uncategorized = feeds
            .iter()
            .find(|f| f.xml_url.contains("example.com"))
            .unwrap();
        assert_eq!(uncategorized.category, "");
    }

    #[test]
    fn test_parse_opml_urls() {
        let feeds = parse_opml(SAMPLE_OPML).unwrap();
        let urls: Vec<&str> = feeds.iter().map(|f| f.xml_url.as_str()).collect();
        assert!(urls.contains(&"https://blog.rust-lang.org/feed.xml"));
        assert!(urls.contains(&"https://this-week-in-rust.org/atom.xml"));
        assert!(urls.contains(&"https://feeds.bbci.co.uk/news/rss.xml"));
        assert!(urls.contains(&"https://example.com/feed.xml"));
    }

    #[test]
    fn test_parse_opml_unescapes_attribute_values() {
        // Feedly OPML escapes & in query-string feed URLs as &amp;;
        // the stored URL must be the unescaped one or fetch 404s.
        let opml = r#"<?xml version="1.0"?><opml version="2.0"><body>
          <outline text="A &amp; B" xmlUrl="https://example.com/rss?a=1&amp;b=2" htmlUrl="https://example.com/?x=1&amp;y=2"/>
        </body></opml>"#;
        let feeds = parse_opml(opml).unwrap();
        assert_eq!(feeds.len(), 1);
        assert_eq!(feeds[0].xml_url, "https://example.com/rss?a=1&b=2");
        assert_eq!(feeds[0].title, "A & B");
    }

    #[test]
    fn test_parse_opml_empty() {
        let opml = r#"<?xml version="1.0"?><opml version="2.0"><head/><body/></opml>"#;
        let feeds = parse_opml(opml).unwrap();
        assert!(feeds.is_empty());
    }

    #[test]
    fn test_parse_opml_nested_categories() {
        let opml = r#"<?xml version="1.0"?>
<opml version="2.0">
  <body>
    <outline text="Programming">
      <outline text="Rust">
        <outline text="Rust Blog" xmlUrl="https://blog.rust-lang.org/feed.xml"/>
      </outline>
    </outline>
  </body>
</opml>"#;
        let feeds = parse_opml(opml).unwrap();
        assert_eq!(feeds.len(), 1);
        // Innermost category is used
        assert_eq!(feeds[0].category, "Rust");
    }

    #[test]
    fn test_slug() {
        assert_eq!(slug("Tech"), "tech");
        assert_eq!(slug("My Feeds"), "my-feeds");
        assert_eq!(slug("Programming & Tech"), "programming---tech");
        assert_eq!(slug("  spaces  "), "spaces");
    }

    #[test]
    fn test_import_opml_into_state() {
        let dir = tempfile::TempDir::new().unwrap();
        let opml_path = dir.path().join("feeds.opml");
        fs::write(&opml_path, SAMPLE_OPML).unwrap();

        let mut state = AppState::default();
        let count = import_opml(&mut state, &opml_path, "uncategorized").unwrap();

        assert_eq!(count, 4);
        assert!(state.topic_names().contains(&"tech".to_string()));
        assert!(state.topic_names().contains(&"news".to_string()));
        assert!(state.topic_names().contains(&"uncategorized".to_string()));

        assert_eq!(state.feeds_for_topic("tech").len(), 2);
    }

    #[test]
    fn test_import_opml_no_duplicates() {
        let dir = tempfile::TempDir::new().unwrap();
        let opml_path = dir.path().join("feeds.opml");
        fs::write(&opml_path, SAMPLE_OPML).unwrap();

        let mut state = AppState::default();
        import_opml(&mut state, &opml_path, "uncategorized").unwrap();
        import_opml(&mut state, &opml_path, "uncategorized").unwrap();

        // Should not duplicate feeds
        assert_eq!(state.feeds_for_topic("tech").len(), 2);
    }

    #[test]
    fn test_export_opml_empty_state() {
        let state = AppState::default();
        let xml = export_opml(&state);
        assert!(xml.contains("<opml"));
        assert!(xml.contains("</opml>"));
        assert!(xml.contains("<body>"));
    }

    #[test]
    fn test_export_opml_with_topics() {
        let mut state = AppState::default();
        state
            .add_topic("rust", "https://blog.rust-lang.org/feed.xml")
            .unwrap();
        state
            .add_topic("rust", "https://this-week-in-rust.org/atom.xml")
            .unwrap();
        state
            .add_topic("news", "https://feeds.bbci.co.uk/news/rss.xml")
            .unwrap();

        let xml = export_opml(&state);
        assert!(xml.contains("xmlUrl=\"https://blog.rust-lang.org/feed.xml\""));
        assert!(xml.contains("xmlUrl=\"https://this-week-in-rust.org/atom.xml\""));
        assert!(xml.contains("xmlUrl=\"https://feeds.bbci.co.uk/news/rss.xml\""));
        assert!(xml.contains("text=\"news\""));
        assert!(xml.contains("text=\"rust\""));
    }

    #[test]
    fn test_export_opml_xml_escaping() {
        let mut state = AppState::default();
        state
            .add_topic("r&d", "https://example.com/feed?a=1&b=2")
            .unwrap();

        let xml = export_opml(&state);
        assert!(
            xml.contains("r&amp;d"),
            "Topic name should be escaped: {}",
            xml
        );
        assert!(
            xml.contains("a=1&amp;b=2"),
            "URL should be escaped: {}",
            xml
        );
    }

    #[test]
    fn test_export_import_roundtrip() {
        let mut state = AppState::default();
        state
            .add_topic("rust", "https://blog.rust-lang.org/feed.xml")
            .unwrap();
        state
            .add_topic("rust", "https://this-week-in-rust.org/atom.xml")
            .unwrap();
        state
            .add_topic("news", "https://feeds.bbci.co.uk/news/rss.xml")
            .unwrap();

        let xml = export_opml(&state);
        let feeds = parse_opml(&xml).unwrap();

        assert_eq!(feeds.len(), 3);
        let urls: Vec<&str> = feeds.iter().map(|f| f.xml_url.as_str()).collect();
        assert!(urls.contains(&"https://blog.rust-lang.org/feed.xml"));
        assert!(urls.contains(&"https://this-week-in-rust.org/atom.xml"));
        assert!(urls.contains(&"https://feeds.bbci.co.uk/news/rss.xml"));
    }

    const MULTI_OPML: &str = r#"<?xml version="1.0"?>
<opml version="2.0"><body>
  <outline text="Tech">
    <outline text="Shared" title="Shared Feed" type="rss" xmlUrl="https://shared.example/feed" htmlUrl="https://shared.example/"/>
  </outline>
  <outline text="News">
    <outline text="Shared" title="Shared Feed" type="rss" xmlUrl="https://shared.example/feed" htmlUrl="https://shared.example/"/>
    <outline text="Solo" type="rss" xmlUrl="https://solo.example/feed"/>
  </outline>
</body></opml>"#;

    #[test]
    fn test_import_multi_category_preserves_title_and_html_url() {
        let mut state = AppState::default();
        let count =
            import_opml_str(&mut state, MULTI_OPML, "uncategorized", FeedSource::Opml).unwrap();
        assert_eq!(count, 2, "distinct feeds, shared counted once");
        let shared = &state.feeds["https://shared.example/feed"];
        assert_eq!(shared.topics, vec!["news", "tech"]);
        assert_eq!(shared.title.as_deref(), Some("Shared Feed"));
        assert_eq!(shared.html_url.as_deref(), Some("https://shared.example/"));
        assert_eq!(shared.source, FeedSource::Opml);
    }

    #[test]
    fn test_export_import_roundtrip_multi_category() {
        let mut state = AppState::default();
        import_opml_str(&mut state, MULTI_OPML, "uncategorized", FeedSource::Opml).unwrap();
        let xml = export_opml(&state);
        assert!(xml.contains("htmlUrl=\"https://shared.example/\""));
        assert!(xml.contains("title=\"Shared Feed\""));
        let mut restored = AppState::default();
        import_opml_str(&mut restored, &xml, "uncategorized", FeedSource::Opml).unwrap();
        assert_eq!(
            restored.feeds["https://shared.example/feed"].topics,
            vec!["news", "tech"]
        );
        assert_eq!(
            restored.feeds["https://shared.example/feed"]
                .title
                .as_deref(),
            Some("Shared Feed")
        );
    }
}
