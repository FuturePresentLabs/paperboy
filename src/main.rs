mod cli;
mod feed;
mod format;
mod opml;
mod state;

use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;

use cli::{Cli, Commands, TopicAction};
use format::{
    format_article_list, format_fetch, format_summary, SummaryData, TopicSummary,
};
use state::AppState;

fn load_state(state_file: &Option<String>) -> Result<(AppState, Option<PathBuf>)> {
    match state_file {
        Some(path) => {
            let p = PathBuf::from(path);
            let state = AppState::load_from(&p)?;
            Ok((state, Some(p)))
        }
        None => {
            let state = AppState::load()?;
            Ok((state, None))
        }
    }
}

fn save_state(state: &AppState, custom_path: &Option<PathBuf>) -> Result<()> {
    match custom_path {
        Some(p) => state.save_to(p),
        None => state.save(),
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
            TopicAction::List => {
                if state.topics.is_empty() {
                    println!("No topics configured. Use `paperboy topic add <name> <url>` to add one.");
                } else {
                    for topic in state.topics.values() {
                        println!("## {}", topic.name);
                        for feed in &topic.feeds {
                            println!("  - {}", feed);
                        }
                        let count = state.articles_for_topic(&topic.name).len();
                        println!("  ({} articles)", count);
                        println!();
                    }
                }
            }
            TopicAction::Remove { name } => {
                if state.remove_topic(&name) {
                    state.articles.retain(|_, a| a.topic != name);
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

        Commands::Latest { topic, unseen, limit } => {
            if topic == "all" {
                let n = feed::refresh_all(&mut state)?;
                if n > 0 {
                    eprintln!("Fetched {} new article(s)", n);
                }
            } else {
                let n = feed::refresh_topic(&mut state, &topic)?;
                if n > 0 {
                    eprintln!("Fetched {} new article(s)", n);
                }
            }
            save_state(&state, &custom_path)?;

            let articles = if topic == "all" {
                state.all_articles()
            } else {
                state.articles_for_topic(&topic)
            };

            let articles: Vec<_> = if unseen {
                articles.into_iter().filter(|a| !a.seen).collect()
            } else {
                articles
            };

            let articles: Vec<_> = match limit {
                Some(n) => articles.into_iter().take(n).collect(),
                None => articles,
            };

            print!("{}", format_article_list(&articles, fmt));
        }

        Commands::Fetch { ids } => {
            let id_list: Vec<&str> = ids.split(',').map(|s| s.trim()).collect();
            for id in id_list {
                match state.articles.get(id) {
                    Some(article) => {
                        let url = article.url.clone();
                        let title = article.title.clone();
                        let article_id = article.id.clone();

                        eprintln!("Fetching: {} ({})", title, url);
                        match feed::fetch_article_as_markdown(&url) {
                            Ok(md) => {
                                print!("{}", format_fetch(&title, &url, &md, fmt));
                                state.mark_seen(&article_id);
                            }
                            Err(e) => {
                                eprintln!("Error fetching article {}: {}", id, e);
                            }
                        }
                    }
                    None => {
                        eprintln!("Article '{}' not found", id);
                    }
                }
            }
            save_state(&state, &custom_path)?;
        }

        Commands::Search { term, topic } => {
            let topic_filter = topic.as_deref();
            let results = state.search_articles(topic_filter, &term);

            if results.is_empty() {
                println!("No articles matching '{}'", term);
            } else {
                print!("{}", format_article_list(&results, fmt));
            }
        }

        Commands::Read { ids } => {
            let id_list: Vec<&str> = ids.split(',').map(|s| s.trim()).collect();
            for id in id_list {
                if state.mark_seen(id) {
                    println!("Marked '{}' as read", id);
                } else {
                    eprintln!("Article '{}' not found", id);
                }
            }
            save_state(&state, &custom_path)?;
        }

        Commands::Unread { ids } => {
            let id_list: Vec<&str> = ids.split(',').map(|s| s.trim()).collect();
            for id in id_list {
                if state.mark_unseen(id) {
                    println!("Marked '{}' as unread", id);
                } else {
                    eprintln!("Article '{}' not found", id);
                }
            }
            save_state(&state, &custom_path)?;
        }

        Commands::Import { file, default_topic } => {
            let path = std::path::Path::new(&file);
            let count = opml::import_opml(&mut state, path, &default_topic)?;
            save_state(&state, &custom_path)?;
            println!("Imported {} feed(s) from '{}'", count, file);

            for topic in state.topics.values() {
                println!("  {} ({} feed(s))", topic.name, topic.feeds.len());
            }
        }

        Commands::Export => {
            print!("{}", opml::export_opml(&state));
        }

        Commands::Summary => {
            let mut topic_summaries: Vec<TopicSummary> = state
                .topics
                .values()
                .map(|t| {
                    let articles = state.articles_for_topic(&t.name);
                    let unread = articles.iter().filter(|a| !a.seen).count();
                    TopicSummary {
                        name: t.name.clone(),
                        feeds: t.feeds.len(),
                        articles: articles.len(),
                        unread,
                    }
                })
                .collect();
            topic_summaries.sort_by(|a, b| a.name.cmp(&b.name));

            let total_feeds: usize = topic_summaries.iter().map(|t| t.feeds).sum();
            let total_articles = state.articles.len();
            let unread_articles = state.articles.values().filter(|a| !a.seen).count();

            let summary = SummaryData {
                topics: topic_summaries,
                total_feeds,
                total_articles,
                unread_articles,
                read_articles: total_articles - unread_articles,
            };

            print!("{}", format_summary(&summary, fmt));
        }
    }

    Ok(())
}
