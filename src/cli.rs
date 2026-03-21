use clap::{Parser, Subcommand};

use crate::format::OutputFormat;

#[derive(Parser, Debug)]
#[command(name = "paperboy", version, about = "RSS/Atom feed reader CLI built for LLMs")]
pub struct Cli {
    /// Path to state file (defaults to ~/.cache/paperboy/state.json)
    #[arg(long, global = true)]
    pub state_file: Option<String>,

    /// Output format
    #[arg(long, short, global = true, default_value = "md")]
    pub format: OutputFormat,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Manage topics and their feeds
    Topic {
        #[command(subcommand)]
        action: TopicAction,
    },

    /// Fetch latest articles for a topic (or all topics)
    Latest {
        /// Topic name, or "all" for every topic
        #[arg(default_value = "all")]
        topic: String,

        /// Only show unseen articles
        #[arg(long, short)]
        unseen: bool,

        /// Maximum number of articles to show
        #[arg(long, short = 'n')]
        limit: Option<usize>,
    },

    /// Fetch and render article(s) as markdown
    Fetch {
        /// Comma-separated article IDs
        ids: String,
    },

    /// Search articles by title
    Search {
        /// Search term
        term: String,

        /// Topic name to search within (defaults to all)
        #[arg(long, short)]
        topic: Option<String>,
    },

    /// Mark article(s) as read
    Read {
        /// Comma-separated article IDs
        ids: String,
    },

    /// Mark article(s) as unread
    Unread {
        /// Comma-separated article IDs
        ids: String,
    },

    /// Import feeds from an OPML file
    Import {
        /// Path to OPML file
        file: String,

        /// Default topic for feeds without a category
        #[arg(long, default_value = "uncategorized")]
        default_topic: String,
    },

    /// Export feeds as OPML
    Export,

    /// Show summary of topics, feeds, and articles
    Summary,
}

#[derive(Subcommand, Debug)]
pub enum TopicAction {
    /// Add a feed URL to a topic (creates topic if needed)
    Add {
        /// Topic name
        name: String,
        /// Feed URL
        url: String,
    },

    /// List all topics and their feeds
    List,

    /// Remove a topic and all its feeds
    Remove {
        /// Topic name
        name: String,
    },

    /// Remove a specific feed from a topic
    RemoveFeed {
        /// Topic name
        name: String,
        /// Feed URL to remove
        url: String,
    },
}
