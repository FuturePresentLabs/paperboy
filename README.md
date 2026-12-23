# paperboy

Rust CLI RSS/Atom feed reader built for LLMs, plus a Mycelium spore
face (`spore/`, `dev.fpl.paperboy`). Organize feeds into topics,
sync subscriptions from Feedly, import OPML (including captures from
Surf browser sessions), refresh with conditional GET, render
articles as markdown, and track read/saved state.

## Architecture

- **CLI core (canonical)** — state v2 in one JSON file
  (`~/.cache/paperboy/state.json`, `--state-file` to override,
  written atomically, mode 0600). Feeds are records
  `{url, title, html_url, topics[], source, sources[], etag,
  last_modified, last_fetch, last_error, consecutive_failures}`;
  articles are records with a **stable id** (sha256 of feed URL +
  guid-or-URL, 16 hex chars), `feed_url`, `topics[]`, author,
  summary, published, seen, saved. One feed can be in several
  topics and one article appears under each of them with a single
  shared read state. v1 state files migrate in place on load
  (original article ids and read state preserved); the next save
  writes v2.
- **Spore face** — `spore/` packages the node adapter
  (`tools/paperboy-node.js`, owns the source; the widget never
  talks to Feedly/feed servers), a tier-3 Canvas status surface
  (absent incl. counts in share/guest/TV), tiles/replication/
  selection assets, and typed operations (`paperboy.status`,
  `.latest`, `.topics`, `.search`, `.health` read;
  `.refresh`, `.mark_read`, `.feedly_sync`,
  `.source.surf_import` write, leader-only with fencing).
  The adapter publishes a projection JSON (status/latest/topics/
  health, staleness explicit) and deduped `paperboy.article.new`
  events as files — the records-shaped seam until live
  Unibus/Records publishing lands host-side. Unsigned-dev only
  until the Q6 sign/publish/selection gate; see `spore/docs/man.md`.
- **Sources**
  - Public feeds: conditional GET (`If-None-Match` /
    `If-Modified-Since`; 304 = no new), per-feed error isolation
    and health, 15s bounded timeout, latest sorted by published
    (fallback fetched).
  - Feedly API: `paperboy feedly sync` (below).
  - OPML: file or `--url`; multi-category feeds merge into one
    record, title/htmlUrl preserved; export round-trips them.
  - **Surf browser sessions** for Feedly sign-in/OPML export and
    any auth-walled or no-RSS source. Paperboy does not embed a
    browser and does not scrape with reqwest. The host requests a
    Surf session (`surf_open`/`surf_observe`/`surf_read`/
    `surf_act`, revision-bound; `surf_fill_credential`
    exact-origin through the host broker only), the peek stream
    (`media.video_stream.v1`) goes to Canvas — viewing is not
    control — and paperboy imports the resulting capture:
    `paperboy surf import <file>` (`paperboy.surf-import@1`
    envelope or raw OPML, provenance recorded, source `surf`).
    A capture carrying credential material is refused.

## Install

```bash
cargo install --path .
```

Fleet builds go through bob on boat.dev, not cargo on fleet hosts;
the spore package ships adapter + UI + assets, with the binary
host-placed for the node's arch.

## Usage

All commands support `--format <md|json|plain>` (default `md`).
JSON is the machine contract.

```bash
# Topics / feeds
paperboy topic add rust https://blog.rust-lang.org/feed.xml
paperboy topic list            # or: paperboy topics
paperboy topic remove-feed rust https://blog.rust-lang.org/feed.xml
paperboy topic remove rust

# Latest (refreshes first; --no-refresh reads state only)
paperboy latest
paperboy latest rust --unseen -n 10
paperboy --format json latest --no-refresh

# Refresh only, with per-feed report (new ids in JSON)
paperboy --format json refresh

# Health / status
paperboy --format json health
paperboy --format json status
paperboy summary

# Render articles as markdown (marks read)
paperboy fetch <id>[,<id>...]

# Search title + summary + author
paperboy search "async runtime" --topic rust

# Read / saved state
paperboy read <id> ; paperboy unread <id>
paperboy save <id> ; paperboy unsave <id>
```

### Feedly sync

```bash
# Token from the environment only. In the spore it is injected by
# the Geode lease geode://fungos/<person>/feedly at exec time.
# Paperboy never stores or prints it.
FEEDLY_ACCESS_TOKEN=… paperboy feedly sync --dry-run
FEEDLY_ACCESS_TOKEN=… paperboy --format json feedly sync
```

Sync reads `GET /v3/subscriptions` merged with
`GET /v3/collections` — that pair preserves feed title, website
(htmlUrl), and multi-category membership exactly. `GET /v3/opml`
is only a fallback if subscriptions fails (OPML outlines are
single-parent, so multi-category fidelity is weaker, and the
fallback is additive-only). Re-sync is idempotent and reports
`added / removed / updated / unchanged`: feeds gone from Feedly
lose exactly their Feedly topic memberships (manual/OPML/Surf
topics survive; a feed kept by nothing is deleted with its
articles). `--dry-run` reports without changing state.

No token yet? Import a Feedly OPML export instead — via a Surf
session capture (`paperboy surf import`) or a manual export
(`paperboy import feeds.opml`).

### OPML import / export

```bash
paperboy import feeds.opml
paperboy import --url https://example.com/feeds.opml
paperboy import feeds.opml --default-topic misc
paperboy export > my-feeds.opml
```

Categories become lowercase-slugged topics. A feed listed under
several categories becomes one record with all of those topics;
title and htmlUrl are preserved and exported back.

### Surf capture import

```bash
paperboy surf import feedly-capture.json   # paperboy.surf-import@1
paperboy surf import feedly-export.opml    # raw OPML from the session
```

Envelope: `{schema, source, origin, session_id, revision,
captured_at, opml}` or `{..., feeds: [{title, xml_url, html_url,
categories[]}]}`. Provenance is reported and logged by the spore
adapter; credential material in a capture is refused.

## Concepts

- **Topics** — named memberships on feed records; a feed/article
  can be in several at once.
- **Articles** — stable-id records; re-fetching never duplicates
  and never resets read/saved state.
- **Health** — every feed carries last fetch/error/failure count;
  one bad feed never sinks a refresh.
- **Tier 3** — reading data is personal: the spore projection and
  Canvas surface are absent (incl. counts) outside owner audience.

## Honest limits

- Feedly sync needs a token (Geode lease minting is Avery/host-side)
  or an OPML export; no subscriptions are bundled or invented.
- Spore is unsigned-dev shadow only (Q6: no sign/publish/selection
  consumer); projection/events are files until live Unibus/Records
  publishing lands; Canvas/Mu rendering and the live Surf Feedly
  session are separate lanes, not proven here.
- Search covers already-fetched articles (title/summary/author),
  not full-text of article bodies. `fetch` renders on demand.

## License

MIT
