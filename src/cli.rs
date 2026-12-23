use clap::{Parser, Subcommand};

use crate::format::OutputFormat;

#[derive(Parser, Debug)]
#[command(
    name = "paperboy",
    version,
    about = "RSS/Atom feed reader CLI built for LLMs"
)]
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

    /// List topics with their feeds (machine-readable with --format json)
    Topics,

    /// Fetch latest articles for a topic (or all topics)
    Latest {
        /// Topic name, or "all" for every topic
        #[arg(default_value = "all")]
        topic: String,

        /// Only show unseen articles
        #[arg(long, short)]
        unseen: bool,

        /// Only show saved/starred articles
        #[arg(long)]
        saved: bool,

        /// Do not refresh feeds first; show what state already holds
        #[arg(long)]
        no_refresh: bool,

        /// Maximum number of articles to show
        #[arg(long, short = 'n')]
        limit: Option<usize>,
    },

    /// Refresh feeds (conditional GET, per-feed health) without listing
    Refresh {
        /// Topic name, or "all" for every feed
        #[arg(default_value = "all")]
        topic: String,
    },

    /// Per-feed health: last fetch, last error, consecutive failures
    Health,

    /// Overall status: counts, failing feeds, last refresh
    Status,

    /// Fetch and render article(s) as markdown
    Fetch {
        /// Comma-separated article IDs
        ids: String,
    },

    /// Search articles by title, summary, or author
    Search {
        /// Search term
        term: String,

        /// Topic name to search within (defaults to all)
        #[arg(long, short)]
        topic: Option<String>,

        /// Maximum number of articles to show
        #[arg(long, short = 'n')]
        limit: Option<usize>,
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

    /// Save/star article(s)
    Save {
        /// Comma-separated article IDs
        ids: String,
    },

    /// Unsave/unstar article(s)
    Unsave {
        /// Comma-separated article IDs
        ids: String,
    },

    /// Import feeds from an OPML file or URL
    Import {
        /// Path to OPML file (omit when using --url)
        file: Option<String>,

        /// Fetch OPML from this URL instead of a file
        #[arg(long)]
        url: Option<String>,

        /// Default topic for feeds without a category
        #[arg(long, default_value = "uncategorized")]
        default_topic: String,
    },

    /// Export feeds as OPML
    Export,

    /// Show summary of topics, feeds, and articles
    Summary,

    /// Import a browser-source capture produced by a Surf session
    Surf {
        #[command(subcommand)]
        action: SurfAction,
    },

    /// Sync subscriptions from Feedly
    Feedly {
        #[command(subcommand)]
        action: FeedlyAction,
    },
}

#[derive(Subcommand, Debug)]
pub enum FeedlyAction {
    /// Sync Feedly subscriptions + collections into topics/feeds.
    /// Token from FEEDLY_ACCESS_TOKEN (Geode lease in the spore);
    /// never stored or printed.
    Sync {
        /// Report added/removed/unchanged without changing state
        #[arg(long)]
        dry_run: bool,

        /// Feedly API base (default https://cloud.feedly.com)
        #[arg(long)]
        api_base: Option<String>,
    },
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

#[derive(Subcommand, Debug)]
pub enum SurfAction {
    /// Import a Surf-produced OPML/observation file (paperboy.surf-import@1
    /// envelope, or raw OPML). Paperboy never embeds a browser: Surf owns
    /// the session (surf_open/observe/read/act, revision-bound), credential
    /// fill is host-broker only, and this consumes the resulting capture
    /// with provenance. Envelopes carrying credential material are refused.
    Import {
        /// Path to the Surf capture file (.json envelope or .opml)
        file: String,

        /// Default topic for feeds without a category
        #[arg(long, default_value = "uncategorized")]
        default_topic: String,
    },
}
