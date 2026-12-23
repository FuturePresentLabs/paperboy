use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use tempfile::TempDir;

fn paperboy() -> Command {
    Command::cargo_bin("paperboy").unwrap()
}

fn with_state(dir: &TempDir) -> Command {
    let mut cmd = paperboy();
    let state_file = dir.path().join("state.json");
    cmd.arg("--state-file").arg(state_file.to_str().unwrap());
    cmd
}

#[test]
fn test_help() {
    paperboy()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("RSS/Atom feed reader CLI"));
}

#[test]
fn test_version() {
    paperboy()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains("paperboy"));
}

#[test]
fn test_topic_list_empty() {
    let dir = TempDir::new().unwrap();
    with_state(&dir)
        .args(["topic", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No topics configured"));
}

#[test]
fn test_topic_add_and_list() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args([
            "topic",
            "add",
            "rust",
            "https://blog.rust-lang.org/feed.xml",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Added feed"));

    with_state(&dir)
        .args(["topic", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("rust"))
        .stdout(predicate::str::contains("blog.rust-lang.org"));
}

#[test]
fn test_topic_add_multiple_feeds() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args(["topic", "add", "rust", "https://feed1.example.com"])
        .assert()
        .success();

    with_state(&dir)
        .args(["topic", "add", "rust", "https://feed2.example.com"])
        .assert()
        .success();

    with_state(&dir)
        .args(["topic", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("feed1.example.com"))
        .stdout(predicate::str::contains("feed2.example.com"));
}

#[test]
fn test_topic_remove() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args(["topic", "add", "rust", "https://feed.example.com"])
        .assert()
        .success();

    with_state(&dir)
        .args(["topic", "remove", "rust"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Removed topic"));

    with_state(&dir)
        .args(["topic", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No topics configured"));
}

#[test]
fn test_topic_remove_nonexistent() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args(["topic", "remove", "nope"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("not found"));
}

#[test]
fn test_topic_remove_feed() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args(["topic", "add", "rust", "https://feed1.example.com"])
        .assert()
        .success();

    with_state(&dir)
        .args(["topic", "add", "rust", "https://feed2.example.com"])
        .assert()
        .success();

    with_state(&dir)
        .args(["topic", "remove-feed", "rust", "https://feed1.example.com"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Removed feed"));

    with_state(&dir)
        .args(["topic", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("feed2.example.com"))
        .stdout(predicate::str::contains("feed1.example.com").not());
}

#[test]
fn test_search_no_articles() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args(["search", "rust"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No articles matching"));
}

#[test]
fn test_read_nonexistent_article() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args(["read", "nonexistent"])
        .assert()
        .success()
        .stderr(predicate::str::contains("not found"));
}

#[test]
fn test_unread_nonexistent_article() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args(["unread", "nonexistent"])
        .assert()
        .success()
        .stderr(predicate::str::contains("not found"));
}

#[test]
fn test_fetch_nonexistent_article() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args(["fetch", "nonexistent"])
        .assert()
        .success()
        .stderr(predicate::str::contains("not found"));
}

#[test]
fn test_state_persists_across_invocations() {
    let dir = TempDir::new().unwrap();

    // Add topic
    with_state(&dir)
        .args(["topic", "add", "music", "https://music.example.com/feed"])
        .assert()
        .success();

    // Verify it persists
    with_state(&dir)
        .args(["topic", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("music"));

    // Add another topic
    with_state(&dir)
        .args([
            "topic",
            "add",
            "sailing",
            "https://sailing.example.com/feed",
        ])
        .assert()
        .success();

    // Both should be present
    with_state(&dir)
        .args(["topic", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("music"))
        .stdout(predicate::str::contains("sailing"));
}

const SAMPLE_OPML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<opml version="2.0">
  <head><title>Test Feeds</title></head>
  <body>
    <outline text="Tech">
      <outline text="Rust Blog" type="rss" xmlUrl="https://blog.rust-lang.org/feed.xml"/>
      <outline text="Go Blog" type="rss" xmlUrl="https://go.dev/blog/feed.atom"/>
    </outline>
    <outline text="News">
      <outline text="BBC" type="rss" xmlUrl="https://feeds.bbci.co.uk/news/rss.xml"/>
    </outline>
    <outline text="Solo Feed" type="rss" xmlUrl="https://example.com/feed.xml"/>
  </body>
</opml>"#;

#[test]
fn test_import_opml() {
    let dir = TempDir::new().unwrap();
    let opml_path = dir.path().join("feeds.opml");
    fs::write(&opml_path, SAMPLE_OPML).unwrap();

    with_state(&dir)
        .args(["import", opml_path.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("Imported 4 feed(s)"));

    // Verify topics were created
    with_state(&dir)
        .args(["topic", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("tech"))
        .stdout(predicate::str::contains("news"))
        .stdout(predicate::str::contains("uncategorized"));
}

#[test]
fn test_import_opml_custom_default_topic() {
    let dir = TempDir::new().unwrap();
    let opml_path = dir.path().join("feeds.opml");
    fs::write(&opml_path, SAMPLE_OPML).unwrap();

    with_state(&dir)
        .args([
            "import",
            opml_path.to_str().unwrap(),
            "--default-topic",
            "misc",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Imported 4 feed(s)"));

    // The uncategorized feed should be under "misc"
    with_state(&dir)
        .args(["topic", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("misc"))
        .stdout(predicate::str::contains("example.com"));
}

#[test]
fn test_import_opml_idempotent() {
    let dir = TempDir::new().unwrap();
    let opml_path = dir.path().join("feeds.opml");
    fs::write(&opml_path, SAMPLE_OPML).unwrap();

    // Import twice
    with_state(&dir)
        .args(["import", opml_path.to_str().unwrap()])
        .assert()
        .success();

    with_state(&dir)
        .args(["import", opml_path.to_str().unwrap()])
        .assert()
        .success();

    // Tech should still have exactly 2 feeds, not 4
    let output = with_state(&dir).args(["topic", "list"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);

    // Count occurrences of feed URLs — each should appear once
    assert_eq!(
        stdout.matches("blog.rust-lang.org").count(),
        1,
        "Feed should not be duplicated"
    );
}

#[test]
fn test_import_opml_file_not_found() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args(["import", "/nonexistent/feeds.opml"])
        .assert()
        .failure();
}

#[test]
fn test_import_opml_empty() {
    let dir = TempDir::new().unwrap();
    let opml_path = dir.path().join("empty.opml");
    fs::write(
        &opml_path,
        r#"<?xml version="1.0"?><opml version="2.0"><head/><body/></opml>"#,
    )
    .unwrap();

    with_state(&dir)
        .args(["import", opml_path.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("Imported 0 feed(s)"));
}

// ---- Export tests ----

#[test]
fn test_export_empty() {
    let dir = TempDir::new().unwrap();

    let output = with_state(&dir).args(["export"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("<opml"));
    assert!(stdout.contains("</opml>"));
}

#[test]
fn test_export_with_topics() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args([
            "topic",
            "add",
            "rust",
            "https://blog.rust-lang.org/feed.xml",
        ])
        .assert()
        .success();

    with_state(&dir)
        .args([
            "topic",
            "add",
            "rust",
            "https://this-week-in-rust.org/atom.xml",
        ])
        .assert()
        .success();

    let output = with_state(&dir).args(["export"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(stdout.contains("<opml"), "Should be valid OPML");
    assert!(stdout.contains("rust"), "Should contain topic name");
    assert!(
        stdout.contains("blog.rust-lang.org"),
        "Should contain feed URL"
    );
    assert!(
        stdout.contains("this-week-in-rust.org"),
        "Should contain second feed URL"
    );
}

#[test]
fn test_import_export_roundtrip() {
    let dir = TempDir::new().unwrap();
    let opml_path = dir.path().join("feeds.opml");
    fs::write(&opml_path, SAMPLE_OPML).unwrap();

    // Import
    with_state(&dir)
        .args(["import", opml_path.to_str().unwrap()])
        .assert()
        .success();

    // Export
    let output = with_state(&dir).args(["export"]).output().unwrap();
    let exported = String::from_utf8_lossy(&output.stdout);

    // Exported OPML should contain all the feed URLs from the original
    assert!(exported.contains("blog.rust-lang.org/feed.xml"));
    assert!(exported.contains("go.dev/blog/feed.atom"));
    assert!(exported.contains("feeds.bbci.co.uk/news/rss.xml"));
    assert!(exported.contains("example.com/feed.xml"));
}

// ---- Summary tests ----

#[test]
fn test_summary_empty() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args(["--format", "plain", "summary"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Topics: 0"));
}

#[test]
fn test_summary_with_topics() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args([
            "topic",
            "add",
            "rust",
            "https://blog.rust-lang.org/feed.xml",
        ])
        .assert()
        .success();

    with_state(&dir)
        .args([
            "topic",
            "add",
            "news",
            "https://feeds.bbci.co.uk/news/rss.xml",
        ])
        .assert()
        .success();

    let output = with_state(&dir)
        .args(["--format", "plain", "summary"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(
        stdout.contains("Topics: 2"),
        "Should show 2 topics: {}",
        stdout
    );
    assert!(
        stdout.contains("Feeds: 2"),
        "Should show 2 feeds: {}",
        stdout
    );
    assert!(
        stdout.contains("rust"),
        "Should list rust topic: {}",
        stdout
    );
    assert!(
        stdout.contains("news"),
        "Should list news topic: {}",
        stdout
    );
}

#[test]
fn test_summary_json_format() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args([
            "topic",
            "add",
            "rust",
            "https://blog.rust-lang.org/feed.xml",
        ])
        .assert()
        .success();

    with_state(&dir)
        .args(["--format", "json", "summary"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"total_feeds\""))
        .stdout(predicate::str::contains("\"total_articles\""))
        .stdout(predicate::str::contains("\"unread_articles\""));
}

#[test]
fn test_summary_md_format() {
    let dir = TempDir::new().unwrap();

    with_state(&dir)
        .args([
            "topic",
            "add",
            "rust",
            "https://blog.rust-lang.org/feed.xml",
        ])
        .assert()
        .success();

    with_state(&dir)
        .args(["--format", "md", "summary"])
        .assert()
        .success()
        .stdout(predicate::str::contains("# Paperboy Summary"))
        .stdout(predicate::str::contains("**Topics:**"));
}

// ---- Output format tests ----

#[test]
fn test_latest_json_format() {
    let dir = TempDir::new().unwrap();

    // Just test with no articles — should output valid JSON
    let output = with_state(&dir)
        .args([
            "topic",
            "add",
            "test",
            "https://blog.rust-lang.org/feed.xml",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());

    // Search returns an empty JSON array for no results (machine contract)
    with_state(&dir)
        .args(["--format", "json", "search", "nonexistent"])
        .assert()
        .success()
        .stdout(predicate::str::contains("[]"));
}
