use assert_cmd::Command;
use tempfile::TempDir;

fn with_state(dir: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("paperboy").unwrap();
    let state_file = dir.path().join("state.json");
    cmd.arg("--state-file")
        .arg(state_file.to_str().unwrap())
        .arg("--format")
        .arg("plain");
    cmd
}

// ---- Real RSS feed tests ----

#[test]
#[ignore = "network: hits live feeds; fixture coverage lives in src/feed.rs tests"]
fn test_latest_from_real_rss_feed() {
    let dir = TempDir::new().unwrap();

    // Add the Rust blog feed (stable, well-maintained RSS feed)
    with_state(&dir)
        .args([
            "topic",
            "add",
            "rust",
            "https://blog.rust-lang.org/feed.xml",
        ])
        .assert()
        .success();

    // Fetch latest — should find articles and print them in id | topic | date | title format
    let output = with_state(&dir)
        .args(["latest", "rust"])
        .output()
        .expect("failed to run paperboy latest");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Should have fetched new articles
    assert!(
        stderr.contains("Fetched") && stderr.contains("new article"),
        "Expected 'Fetched N new article(s)' on stderr, got: {}",
        stderr
    );

    // Output lines should have pipe-delimited format
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(!lines.is_empty(), "Expected at least one article in output");

    for line in &lines {
        let parts: Vec<&str> = line.split(" | ").collect();
        assert!(
            parts.len() >= 4,
            "Expected at least 4 pipe-separated fields, got: '{}'",
            line
        );
        // First field is the stable ID (16 hex chars)
        assert_eq!(parts[0].len(), 16, "ID should be 16 chars: '{}'", parts[0]);
        // Second field is the topic
        assert_eq!(parts[1], "rust", "Topic should be 'rust': '{}'", parts[1]);
    }
}

#[test]
#[ignore = "network: hits live feeds; fixture coverage lives in src/feed.rs tests"]
fn test_latest_all_multiple_feeds() {
    let dir = TempDir::new().unwrap();

    // Add two different real feeds under different topics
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
            "rustinside",
            "https://blog.rust-lang.org/inside-rust/feed.xml",
        ])
        .assert()
        .success();

    // Fetch all
    let output = with_state(&dir)
        .args(["latest"])
        .output()
        .expect("failed to run paperboy latest");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();

    // Should have articles from both topics
    let has_rust = lines.iter().any(|l| l.contains("| rust |"));
    let has_inside = lines.iter().any(|l| l.contains("| rustinside |"));
    assert!(
        has_rust,
        "Expected articles from 'rust' topic. Output:\n{}",
        stdout
    );
    assert!(
        has_inside,
        "Expected articles from 'rustinside' topic. Output:\n{}",
        stdout
    );
}

#[test]
#[ignore = "network: hits live feeds; fixture coverage lives in src/feed.rs tests"]
fn test_latest_idempotent_no_duplicates() {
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

    // First fetch
    let output1 = with_state(&dir)
        .args(["latest", "rust"])
        .output()
        .expect("failed to run paperboy latest");
    let count1 = String::from_utf8_lossy(&output1.stdout).lines().count();

    // Second fetch — should not add duplicates
    let output2 = with_state(&dir)
        .args(["latest", "rust"])
        .output()
        .expect("failed to run paperboy latest");
    let count2 = String::from_utf8_lossy(&output2.stdout).lines().count();

    assert_eq!(
        count1, count2,
        "Second fetch should not add duplicate articles"
    );
}

#[test]
#[ignore = "network: hits live feeds; fixture coverage lives in src/feed.rs tests"]
fn test_fetch_renders_markdown_from_real_article() {
    let dir = TempDir::new().unwrap();

    // Add feed and get articles
    with_state(&dir)
        .args([
            "topic",
            "add",
            "rust",
            "https://blog.rust-lang.org/feed.xml",
        ])
        .assert()
        .success();

    let output = with_state(&dir)
        .args(["latest", "rust", "-n", "1"])
        .output()
        .expect("failed to run paperboy latest");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let first_line = stdout
        .lines()
        .next()
        .expect("Expected at least one article");
    let article_id = first_line.split(" | ").next().unwrap().trim();

    // Fetch the article in markdown format and verify output
    let fetch_output = {
        let mut cmd = Command::cargo_bin("paperboy").unwrap();
        let state_file = dir.path().join("state.json");
        cmd.arg("--state-file")
            .arg(state_file.to_str().unwrap())
            .arg("--format")
            .arg("md")
            .args(["fetch", article_id]);
        cmd.output().expect("failed to run paperboy fetch")
    };

    let fetch_stdout = String::from_utf8_lossy(&fetch_output.stdout);
    let fetch_stderr = String::from_utf8_lossy(&fetch_output.stderr);

    // Should show "Fetching:" on stderr
    assert!(
        fetch_stderr.contains("Fetching:"),
        "Expected 'Fetching:' on stderr, got: {}",
        fetch_stderr
    );

    // Output should contain markdown heading
    assert!(
        fetch_stdout.contains("# "),
        "Expected markdown heading in output, got: {}",
        &fetch_stdout[..500.min(fetch_stdout.len())]
    );

    // Output should contain the source URL
    assert!(
        fetch_stdout.contains("**Source:**"),
        "Expected source URL in output"
    );

    // Should contain substantial content
    assert!(
        fetch_stdout.len() > 200,
        "Expected substantial markdown content, got {} bytes",
        fetch_stdout.len()
    );

    // Also test JSON format output
    let json_output = {
        let mut cmd = Command::cargo_bin("paperboy").unwrap();
        let state_file = dir.path().join("state.json");
        cmd.arg("--state-file")
            .arg(state_file.to_str().unwrap())
            .arg("--format")
            .arg("json")
            .args(["fetch", article_id]);
        cmd.output()
            .expect("failed to run paperboy fetch --format json")
    };
    let json_stdout = String::from_utf8_lossy(&json_output.stdout);
    assert!(
        json_stdout.contains("\"title\"") && json_stdout.contains("\"content\""),
        "JSON format should have title and content fields: {}",
        &json_stdout[..500.min(json_stdout.len())]
    );
}

#[test]
#[ignore = "network: hits live feeds; fixture coverage lives in src/feed.rs tests"]
fn test_fetch_marks_article_as_read() {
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

    // Get an article
    let output = with_state(&dir)
        .args(["latest", "rust", "-n", "1"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let article_id = stdout
        .lines()
        .next()
        .unwrap()
        .split(" | ")
        .next()
        .unwrap()
        .trim();

    // Verify it's not marked as read yet
    assert!(
        !stdout.contains("[read]"),
        "Article should not be marked as read before fetch"
    );

    // Fetch it
    with_state(&dir)
        .args(["fetch", article_id])
        .assert()
        .success();

    // Now list again — the fetched article should show [read]
    let output2 = with_state(&dir).args(["latest", "rust"]).output().unwrap();
    let stdout2 = String::from_utf8_lossy(&output2.stdout);
    let fetched_line = stdout2
        .lines()
        .find(|l| l.starts_with(article_id))
        .expect("Should find the article we fetched");
    assert!(
        fetched_line.contains("[read]"),
        "Fetched article should be marked [read]: {}",
        fetched_line
    );
}

#[test]
#[ignore = "network: hits live feeds; fixture coverage lives in src/feed.rs tests"]
fn test_search_finds_real_articles() {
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

    // Fetch articles first
    with_state(&dir).args(["latest", "rust"]).assert().success();

    // Search for "Rust" — the Rust blog almost certainly has "Rust" in titles
    let output = with_state(&dir)
        .args(["search", "Rust", "--topic", "rust"])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("No articles matching"),
        "Expected to find articles matching 'Rust' in the Rust blog"
    );
    assert!(
        stdout.lines().count() >= 1,
        "Expected at least one search result"
    );
}

#[test]
#[ignore = "network: hits live feeds; fixture coverage lives in src/feed.rs tests"]
fn test_unseen_filter_works_with_real_feed() {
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

    // Get articles
    let output = with_state(&dir).args(["latest", "rust"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let total = stdout.lines().count();
    assert!(total > 0, "Need articles to test unseen filter");

    // Mark one as read
    let first_id = stdout
        .lines()
        .next()
        .unwrap()
        .split(" | ")
        .next()
        .unwrap()
        .trim();
    with_state(&dir).args(["read", first_id]).assert().success();

    // Unseen filter should show one fewer
    let output2 = with_state(&dir)
        .args(["latest", "rust", "--unseen"])
        .output()
        .unwrap();
    let unseen_count = String::from_utf8_lossy(&output2.stdout).lines().count();
    assert_eq!(
        unseen_count,
        total - 1,
        "Unseen count should be total minus 1 after marking one as read"
    );
}

// ---- Markdown conversion unit tests (no network) ----

#[test]
fn test_html2md_basic_conversion() {
    let html = "<h1>Hello World</h1><p>This is a <strong>bold</strong> paragraph.</p>";
    let md = html2md::parse_html(html);
    assert!(md.contains("Hello World"), "Should convert h1: {}", md);
    assert!(
        md.contains("**bold**"),
        "Should convert strong to bold: {}",
        md
    );
}

#[test]
fn test_html2md_links() {
    let html = r#"<p>Visit <a href="https://example.com">Example</a> for more.</p>"#;
    let md = html2md::parse_html(html);
    assert!(
        md.contains("[Example](https://example.com)"),
        "Should convert links: {}",
        md
    );
}

#[test]
fn test_html2md_lists() {
    let html = "<ul><li>First</li><li>Second</li><li>Third</li></ul>";
    let md = html2md::parse_html(html);
    assert!(md.contains("First"), "Should contain list items: {}", md);
    assert!(md.contains("Second"), "Should contain list items: {}", md);
}

#[test]
fn test_html2md_code_blocks() {
    let html = "<pre><code>fn main() { println!(\"hello\"); }</code></pre>";
    let md = html2md::parse_html(html);
    assert!(
        md.contains("fn main()"),
        "Should preserve code content: {}",
        md
    );
}

#[test]
fn test_html2md_complex_article() {
    let html = r#"
    <article>
        <h1>My Article</h1>
        <p>An intro paragraph with <em>emphasis</em> and <strong>bold</strong>.</p>
        <h2>Section One</h2>
        <p>Some text with a <a href="https://example.com">link</a>.</p>
        <ul>
            <li>Item A</li>
            <li>Item B</li>
        </ul>
        <pre><code>let x = 42;</code></pre>
        <blockquote>A wise quote.</blockquote>
    </article>
    "#;
    let md = html2md::parse_html(html);

    assert!(md.contains("My Article"), "h1 heading: {}", md);
    assert!(md.contains("Section One"), "h2 heading: {}", md);
    assert!(md.contains("*emphasis*"), "emphasis: {}", md);
    assert!(md.contains("**bold**"), "bold: {}", md);
    assert!(md.contains("[link](https://example.com)"), "link: {}", md);
    assert!(md.contains("let x = 42;"), "code: {}", md);
    assert!(md.contains("A wise quote"), "blockquote: {}", md);
}
