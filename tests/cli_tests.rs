use assert_cmd::Command;
use predicates::prelude::*;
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
        .args(["topic", "add", "rust", "https://blog.rust-lang.org/feed.xml"])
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
        .args([
            "topic",
            "remove-feed",
            "rust",
            "https://feed1.example.com",
        ])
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
