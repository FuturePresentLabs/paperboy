mod cli;
mod feed;
mod feedly;
mod format;
mod opml;
mod state;
mod surf;

use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;

use cli::{Cli, Commands, FeedlyAction, SurfAction, TopicAction};
use format::{
    format_article_list, format_fetch, format_health, format_status, format_summary, format_topics,
    summary_data, OutputFormat,
};
use state::{AppState, FeedSource};

fn load_state(state_file: &Option<String>) -> Result<(AppState, Option<PathBuf>)> {
    match state_file {
        Some(path) => {
            let p = PathBuf::from(path);
            let state = AppState::load_from(&p)?;
            Ok((state, Some(p)))
        }
        None => Ok((AppState::load()?, None)),
    }
}

fn save_state(state: &AppState, custom_path: &Option<PathBuf>) -> Result<()> {
    match custom_path {
        Some(p) => state.save_to(p),
        None => state.save(),
    }
}

fn print_refresh_report(report: &feed::RefreshReport, fmt: OutputFormat) {
    match fmt {
        OutputFormat::Json => {
            println!(
                "{}",
                serde_json::to_string_pretty(report).unwrap_or_default()
            );
        }
        _ => {
            println!(
                "Refreshed {} feed(s): {} new article(s), {} error(s)",
                report.feeds.len(),
                report.new_count,
                report.feeds.iter().filter(|f| f.status == "error").count()
            );
            for f in &report.feeds {
                match &f.error {
                    Some(e) => println!("  {} — error: {}", f.url, e),
                    None => println!("  {} — {} ({} new)", f.url, f.status, f.new_articles),
                }
            }
        }
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let (mut state, custom_path) = load_state(&cli.state_file)?;
    let fmt = cli.format;

    match cli.command {
        Commands::Topic { action } => match action {
            TopicAction::Add { name, url } => {
                state.add_topic(&name, &url)?;
                save_state(&state, &custom_path)?;
                println!("Added feed '{}' to topic '{}'", url, name);
            }
            TopicAction::List => print!("{}", format_topics(&state, fmt)),
            TopicAction::Remove { name } => {
                if state.remove_topic(&name) {
                    save_state(&state, &custom_path)?;
                    println!("Removed topic '{}'", name);
                } else {
                    eprintln!("Topic '{}' not found", name);
                    std::process::exit(1);
                }
            }
            TopicAction::RemoveFeed { name, url } => {
                if state.remove_feed(&name, &url) {
                    save_state(&state, &custom_path)?;
                    println!("Removed feed '{}' from topic '{}'", url, name);
                } else {
                    eprintln!("Feed '{}' not found in topic '{}'", url, name);
                    std::process::exit(1);
                }
            }
        },

        Commands::Topics => print!("{}", format_topics(&state, fmt)),

        Commands::Latest {
            topic,
            unseen,
            saved,
            no_refresh,
            limit,
        } => {
            if !no_refresh {
                let report = if topic == "all" {
                    feed::refresh_all(&mut state)?
                } else {
                    feed::refresh_topic(&mut state, &topic)?
                };
                if report.new_count > 0 {
                    eprintln!("Fetched {} new article(s)", report.new_count);
                }
                save_state(&state, &custom_path)?;
            } else if topic != "all" && !state.topic_names().iter().any(|t| t == &topic) {
                eprintln!("Topic '{}' not found", topic);
                std::process::exit(1);
            }

            let articles = if topic == "all" {
                state.all_articles()
            } else {
                state.articles_for_topic(&topic)
            };
            let articles: Vec<_> = articles
                .into_iter()
                .filter(|a| !unseen || !a.seen)
                .filter(|a| !saved || a.saved)
                .take(limit.unwrap_or(usize::MAX))
                .collect();
            print!("{}", format_article_list(&articles, fmt));
            if matches!(fmt, OutputFormat::Json) {
                println!();
            }
        }

        Commands::Refresh { topic } => {
            let report = if topic == "all" {
                feed::refresh_all(&mut state)?
            } else {
                feed::refresh_topic(&mut state, &topic)?
            };
            save_state(&state, &custom_path)?;
            print_refresh_report(&report, fmt);
        }

        Commands::Health => print!("{}", format_health(&state, fmt)),
        Commands::Status => print!("{}", format_status(&state, fmt)),

        Commands::Fetch { ids } => {
            for id in ids.split(',').map(|s| s.trim()) {
                match state.articles.get(id) {
                    Some(article) => {
                        let (url, title, article_id) = (
                            article.url.clone(),
                            article.title.clone(),
                            article.id.clone(),
                        );
                        eprintln!("Fetching: {} ({})", title, url);
                        match feed::fetch_article_as_markdown(&url) {
                            Ok(md) => {
                                print!("{}", format_fetch(&title, &url, &md, fmt));
                                state.mark_seen(&article_id);
                            }
                            Err(e) => eprintln!("Error fetching article {}: {}", id, e),
                        }
                    }
                    None => eprintln!("Article '{}' not found", id),
                }
            }
            save_state(&state, &custom_path)?;
        }

        Commands::Search { term, topic, limit } => {
            let results: Vec<_> = state
                .search_articles(topic.as_deref(), &term)
                .into_iter()
                .take(limit.unwrap_or(usize::MAX))
                .collect();
            if results.is_empty() && !matches!(fmt, OutputFormat::Json) {
                println!("No articles matching '{}'", term);
            } else {
                print!("{}", format_article_list(&results, fmt));
                if matches!(fmt, OutputFormat::Json) {
                    println!();
                }
            }
        }

        Commands::Read { ids } => {
            for id in ids.split(',').map(|s| s.trim()) {
                if state.mark_seen(id) {
                    println!("Marked '{}' as read", id);
                } else {
                    eprintln!("Article '{}' not found", id);
                }
            }
            save_state(&state, &custom_path)?;
        }

        Commands::Unread { ids } => {
            for id in ids.split(',').map(|s| s.trim()) {
                if state.mark_unseen(id) {
                    println!("Marked '{}' as unread", id);
                } else {
                    eprintln!("Article '{}' not found", id);
                }
            }
            save_state(&state, &custom_path)?;
        }

        Commands::Save { ids } => {
            for id in ids.split(',').map(|s| s.trim()) {
                if state.mark_saved(id, true) {
                    println!("Saved '{}'", id);
                } else {
                    eprintln!("Article '{}' not found", id);
                }
            }
            save_state(&state, &custom_path)?;
        }

        Commands::Unsave { ids } => {
            for id in ids.split(',').map(|s| s.trim()) {
                if state.mark_saved(id, false) {
                    println!("Unsaved '{}'", id);
                } else {
                    eprintln!("Article '{}' not found", id);
                }
            }
            save_state(&state, &custom_path)?;
        }

        Commands::Import {
            file,
            url,
            default_topic,
        } => {
            let (count, origin) = match (file, url) {
                (Some(path), None) => {
                    let n =
                        opml::import_opml(&mut state, std::path::Path::new(&path), &default_topic)?;
                    (n, path)
                }
                (None, Some(url)) => {
                    let body = feed::http_client()
                        .get(&url)
                        .send()
                        .and_then(|r| r.error_for_status())
                        .map_err(|e| anyhow::anyhow!("Fetching OPML from {}: {}", url, e))?
                        .text()?;
                    let n =
                        opml::import_opml_str(&mut state, &body, &default_topic, FeedSource::Opml)?;
                    (n, url)
                }
                (Some(_), Some(_)) => {
                    anyhow::bail!("Pass either an OPML file or --url, not both");
                }
                (None, None) => {
                    anyhow::bail!("Pass an OPML file path or --url <url>");
                }
            };
            save_state(&state, &custom_path)?;
            match fmt {
                OutputFormat::Json => println!(
                    "{}",
                    serde_json::json!({"imported": count, "origin": origin, "topics": state.topic_names()})
                ),
                _ => {
                    println!("Imported {} feed(s) from '{}'", count, origin);
                    for name in state.topic_names() {
                        println!(
                            "  {} ({} feed(s))",
                            name,
                            state.feeds_for_topic(&name).len()
                        );
                    }
                }
            }
        }

        Commands::Export => print!("{}", opml::export_opml(&state)),

        Commands::Summary => print!("{}", format_summary(&summary_data(&state), fmt)),

        Commands::Surf { action } => match action {
            SurfAction::Import {
                file,
                default_topic,
            } => {
                let content = std::fs::read_to_string(&file)
                    .map_err(|e| anyhow::anyhow!("Reading Surf capture {}: {}", file, e))?;
                let report = surf::import_surf_capture(&mut state, &content, &default_topic)?;
                save_state(&state, &custom_path)?;
                match fmt {
                    OutputFormat::Json => println!(
                        "{}",
                        serde_json::to_string_pretty(&report).unwrap_or_default()
                    ),
                    _ => println!(
                        "Imported {} feed(s) from Surf capture '{}' ({})",
                        report.imported, file, report.provenance
                    ),
                }
            }
        },

        Commands::Feedly { action } => match action {
            FeedlyAction::Sync { dry_run, api_base } => {
                let base = api_base
                    .or_else(|| std::env::var("FEEDLY_API_BASE").ok())
                    .unwrap_or_else(|| feedly::DEFAULT_API_BASE.to_string());
                let report = feedly::sync_from_feedly(&mut state, &base, dry_run)?;
                if !dry_run {
                    save_state(&state, &custom_path)?;
                }
                match fmt {
                    OutputFormat::Json => {
                        println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default())
                    }
                    _ => println!(
                        "Feedly sync{}: {} added, {} removed, {} updated, {} unchanged ({} feeds total)",
                        if dry_run { " (dry run)" } else { "" },
                        report.added,
                        report.removed,
                        report.updated,
                        report.unchanged,
                        report.feeds_total
                    ),
                }
            }
        },
    }
    Ok(())
}
