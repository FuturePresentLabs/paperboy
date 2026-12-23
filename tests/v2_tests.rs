//! State-v2 / Feedly / spore-facing CLI integration tests.
//! Fixtures only, no network: refresh paths are covered by unit
//! tests in src/feed.rs; here `latest --no-refresh` reads seeded state.

use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use tempfile::TempDir;

fn with_state(dir: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("paperboy").unwrap();
    cmd.arg("--state-file")
        .arg(dir.path().join("state.json").to_str().unwrap());
    cmd
}

fn read_state(dir: &TempDir) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(dir.path().join("state.json")).unwrap()).unwrap()
}

const MULTI_OPML: &str = r#"<?xml version="1.0"?>
<opml version="2.0"><body>
  <outline text="Tech">
    <outline text="Shared" title="Shared Feed" type="rss" xmlUrl="https://shared.example/feed" htmlUrl="https://shared.example/"/>
  </outline>
  <outline text="News">
    <outline text="Shared" title="Shared Feed" type="rss" xmlUrl="https://shared.example/feed" htmlUrl="https://shared.example/"/>
  </outline>
</body></opml>"#;

#[test]
fn import_multi_category_one_feed_record() {
    let dir = TempDir::new().unwrap();
    let opml = dir.path().join("feeds.opml");
    fs::write(&opml, MULTI_OPML).unwrap();
    with_state(&dir)
        .args(["import", opml.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("Imported 1 feed(s)"));

    let state = read_state(&dir);
    assert_eq!(state["version"], 2);
    let feed = &state["feeds"]["https://shared.example/feed"];
    assert_eq!(feed["title"], "Shared Feed");
    assert_eq!(feed["html_url"], "https://shared.example/");
    assert_eq!(feed["topics"], serde_json::json!(["news", "tech"]));
    assert_eq!(feed["source"], "opml");

    // Export carries title + htmlUrl and both categories.
    let out = with_state(&dir).arg("export").output().unwrap();
    let xml = String::from_utf8_lossy(&out.stdout);
    assert!(xml.contains("htmlUrl=\"https://shared.example/\""));
    assert_eq!(xml.matches("shared.example/feed").count(), 2);
}

#[test]
fn v1_state_migrates_on_load_and_saves_v2() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("state.json"),
        r#"{"topics":{"rust":{"name":"rust","feeds":["https://blog.rust-lang.org/feed.xml"]}},
            "articles":{"abc12345":{"id":"abc12345","topic":"rust","title":"Old Post",
            "url":"https://example.com/old","published":"2026-01-01T00:00:00Z",
            "seen":true,"fetched_at":"2026-01-02T00:00:00Z"}}}"#,
    )
    .unwrap();

    // Old article id still addressable; read state preserved.
    with_state(&dir)
        .args(["--format", "json", "latest", "--no-refresh"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"abc12345\""))
        .stdout(predicate::str::contains("\"seen\": true"));

    // Any write persists v2.
    with_state(&dir)
        .args(["topic", "add", "news", "https://news.example/feed"])
        .assert()
        .success();
    let state = read_state(&dir);
    assert_eq!(state["version"], 2);
    assert!(state["feeds"]
        .get("https://blog.rust-lang.org/feed.xml")
        .is_some());
    assert_eq!(
        state["articles"]["abc12345"]["topics"],
        serde_json::json!(["rust"])
    );
}

#[test]
fn latest_no_refresh_json_contract_and_filters() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("state.json"),
        r#"{"version":2,
            "feeds":{"https://shared.example/feed":{"url":"https://shared.example/feed",
              "title":"Shared Feed","html_url":"https://shared.example/",
              "topics":["news","tech"],"source":"feedly","sources":["feedly"],
              "feedly_topics":["news","tech"],"etag":"\"e1\"","last_modified":null,
              "last_fetch":"2026-12-22T00:00:00Z","last_error":null,"consecutive_failures":0}},
            "articles":{
              "aaaaaaaaaaaaaaaa":{"id":"aaaaaaaaaaaaaaaa","feed_url":"https://shared.example/feed",
                "topics":["news","tech"],"title":"Newer","url":"https://shared.example/newer",
                "author":"Ada","summary":"sailboats","published":"2026-12-20T00:00:00Z",
                "seen":false,"saved":true,"fetched_at":"2026-12-21T00:00:00Z"},
              "bbbbbbbbbbbbbbbb":{"id":"bbbbbbbbbbbbbbbb","feed_url":"https://shared.example/feed",
                "topics":["news","tech"],"title":"Older","url":"https://shared.example/older",
                "author":null,"summary":null,"published":"2026-12-01T00:00:00Z",
                "seen":true,"saved":false,"fetched_at":"2026-12-21T00:00:00Z"}}}"#,
    )
    .unwrap();

    // Appears under each topic; sorted published desc.
    let out = with_state(&dir)
        .args(["--format", "json", "latest", "news", "--no-refresh"])
        .output()
        .unwrap();
    let items: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(items.as_array().unwrap().len(), 2);
    assert_eq!(items[0]["title"], "Newer");
    assert_eq!(items[0]["topics"], serde_json::json!(["news", "tech"]));
    assert_eq!(items[0]["saved"], true);

    // Unseen + saved filters, search over summary/author.
    let out = with_state(&dir)
        .args(["--format", "json", "latest", "--no-refresh", "--unseen"])
        .output()
        .unwrap();
    let items: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(items.as_array().unwrap().len(), 1);

    with_state(&dir)
        .args(["search", "sailboats"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Newer"));
    with_state(&dir)
        .args(["search", "ada"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Newer"));

    // Read in one topic = read everywhere (one record).
    with_state(&dir)
        .args(["read", "aaaaaaaaaaaaaaaa"])
        .assert()
        .success();
    let out = with_state(&dir)
        .args([
            "--format",
            "json",
            "latest",
            "tech",
            "--no-refresh",
            "--unseen",
        ])
        .output()
        .unwrap();
    let items: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(items.as_array().unwrap().len(), 0);

    // Health/status/topics JSON for the spore projection.
    with_state(&dir)
        .args(["--format", "json", "health"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"failing_feeds\": 0"))
        .stdout(predicate::str::contains("\"has_etag\": true"));
    with_state(&dir)
        .args(["--format", "json", "status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"total_feeds\": 1"))
        .stdout(predicate::str::contains("\"last_refresh\""));
    with_state(&dir)
        .args(["--format", "json", "topics"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"Shared Feed\""));
}

#[test]
fn feedly_sync_without_token_is_clean_error() {
    let dir = TempDir::new().unwrap();
    let mut cmd = with_state(&dir);
    cmd.env_remove("FEEDLY_ACCESS_TOKEN");
    cmd.args(["feedly", "sync", "--dry-run"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("FEEDLY_ACCESS_TOKEN is not set"))
        .stderr(predicate::str::contains("geode://fungos/<person>/feedly"));
    // No state was created or mutated.
    assert!(!dir.path().join("state.json").exists());
}

#[test]
fn import_requires_file_or_url() {
    let dir = TempDir::new().unwrap();
    with_state(&dir)
        .arg("import")
        .assert()
        .failure()
        .stderr(predicate::str::contains("--url"));
}
