use anyhow::{Context, Result};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::fs;
use std::path::Path;

use crate::state::AppState;

#[derive(Debug, Clone)]
pub struct OpmlFeed {
    pub title: String,
    pub xml_url: String,
    pub category: String,
}

/// Parse an OPML file and return a list of feeds with their categories.
pub fn parse_opml(content: &str) -> Result<Vec<OpmlFeed>> {
    let mut reader = Reader::from_str(content);
    let mut feeds = Vec::new();
    let mut category_stack: Vec<String> = Vec::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) if e.name().as_ref() == b"outline" => {
                let mut title = String::new();
                let mut xml_url = String::new();
                let mut text = String::new();

                for attr in e.attributes().flatten() {
                    match attr.key.as_ref() {
                        b"xmlUrl" => {
                            xml_url = String::from_utf8_lossy(&attr.value).to_string();
                        }
                        b"title" => {
                            title = String::from_utf8_lossy(&attr.value).to_string();
                        }
                        b"text" => {
                            text = String::from_utf8_lossy(&attr.value).to_string();
                        }
                        _ => {}
                    }
                }

                if !xml_url.is_empty() {
                    let feed_title = if !title.is_empty() { title } else { text };
                    let category = category_stack.last().cloned().unwrap_or_default();
                    feeds.push(OpmlFeed {
                        title: feed_title,
                        xml_url,
                        category,
                    });
                }
            }
            Ok(Event::Start(ref e)) if e.name().as_ref() == b"outline" => {
                let mut xml_url = String::new();
                let mut title = String::new();
                let mut text = String::new();

                for attr in e.attributes().flatten() {
                    match attr.key.as_ref() {
                        b"xmlUrl" => {
                            xml_url = String::from_utf8_lossy(&attr.value).to_string();
                        }
                        b"title" => {
                            title = String::from_utf8_lossy(&attr.value).to_string();
                        }
                        b"text" => {
                            text = String::from_utf8_lossy(&attr.value).to_string();
                        }
                        _ => {}
                    }
                }

                if !xml_url.is_empty() {
                    // This is a feed outline that also has children (unusual but valid)
                    let feed_title = if !title.is_empty() {
                        title.clone()
                    } else {
                        text.clone()
                    };
                    let category = category_stack.last().cloned().unwrap_or_default();
                    feeds.push(OpmlFeed {
                        title: feed_title,
                        xml_url,
                        category,
                    });
                }

                // Push category for nested outlines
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

/// Import feeds from an OPML file into state.
/// Uses the OPML category as the topic name. Feeds without a category
/// use the fallback topic name.
/// Returns the number of feeds imported.
pub fn import_opml(
    state: &mut AppState,
    path: &Path,
    fallback_topic: &str,
) -> Result<usize> {
    let content =
        fs::read_to_string(path).with_context(|| format!("Failed to read OPML file: {:?}", path))?;
    let feeds = parse_opml(&content)?;

    let mut count = 0;
    for feed in &feeds {
        let topic = if feed.category.is_empty() {
            fallback_topic.to_string()
        } else {
            slug(&feed.category)
        };
        state.add_topic(&topic, &feed.xml_url)?;
        count += 1;
    }

    Ok(count)
}

/// Export state topics/feeds as OPML XML string.
pub fn export_opml(state: &AppState) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head><title>Paperboy Feeds</title></head>\n  <body>\n",
    );

    let mut topics: Vec<_> = state.topics.values().collect();
    topics.sort_by(|a, b| a.name.cmp(&b.name));

    for topic in topics {
        out.push_str(&format!("    <outline text=\"{}\">\n", xml_escape(&topic.name)));
        for feed_url in &topic.feeds {
            out.push_str(&format!(
                "      <outline text=\"{}\" type=\"rss\" xmlUrl=\"{}\"/>\n",
                xml_escape(feed_url),
                xml_escape(feed_url),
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
fn slug(s: &str) -> String {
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
        let rust = feeds.iter().find(|f| f.xml_url.contains("rust-lang")).unwrap();
        assert_eq!(rust.category, "Tech");
        assert_eq!(rust.title, "Rust Blog");

        let bbc = feeds.iter().find(|f| f.xml_url.contains("bbci")).unwrap();
        assert_eq!(bbc.category, "News");

        let uncategorized = feeds.iter().find(|f| f.xml_url.contains("example.com")).unwrap();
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
        assert!(state.topics.contains_key("tech"));
        assert!(state.topics.contains_key("news"));
        assert!(state.topics.contains_key("uncategorized"));

        let tech = &state.topics["tech"];
        assert_eq!(tech.feeds.len(), 2);
        assert!(tech.feeds.contains(&"https://blog.rust-lang.org/feed.xml".to_string()));
        assert!(tech.feeds.contains(&"https://this-week-in-rust.org/atom.xml".to_string()));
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
        let tech = &state.topics["tech"];
        assert_eq!(tech.feeds.len(), 2);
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
        state.add_topic("rust", "https://blog.rust-lang.org/feed.xml").unwrap();
        state.add_topic("rust", "https://this-week-in-rust.org/atom.xml").unwrap();
        state.add_topic("news", "https://feeds.bbci.co.uk/news/rss.xml").unwrap();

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
        state.add_topic("r&d", "https://example.com/feed?a=1&b=2").unwrap();

        let xml = export_opml(&state);
        assert!(xml.contains("r&amp;d"), "Topic name should be escaped: {}", xml);
        assert!(xml.contains("a=1&amp;b=2"), "URL should be escaped: {}", xml);
    }

    #[test]
    fn test_export_import_roundtrip() {
        let mut state = AppState::default();
        state.add_topic("rust", "https://blog.rust-lang.org/feed.xml").unwrap();
        state.add_topic("rust", "https://this-week-in-rust.org/atom.xml").unwrap();
        state.add_topic("news", "https://feeds.bbci.co.uk/news/rss.xml").unwrap();

        let xml = export_opml(&state);
        let feeds = parse_opml(&xml).unwrap();

        assert_eq!(feeds.len(), 3);
        let urls: Vec<&str> = feeds.iter().map(|f| f.xml_url.as_str()).collect();
        assert!(urls.contains(&"https://blog.rust-lang.org/feed.xml"));
        assert!(urls.contains(&"https://this-week-in-rust.org/atom.xml"));
        assert!(urls.contains(&"https://feeds.bbci.co.uk/news/rss.xml"));
    }
}
