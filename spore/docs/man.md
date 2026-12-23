# paperboy spore — manual

`dev.fpl.paperboy` 0.2.0. RSS/Atom feeder spore: Feedly + OPML +
Surf-capture subscriptions, conditional-GET refresh, tier-3 reading
projection, deduped new-article events. Unsigned-dev only until the
Q6 sign/publish/selection gate lands; never auto-populates beyond an
explicitly selected shadow scope.

## Shape

- **CLI core is canonical** (repo root, Rust): topics/feeds/articles
  state v2, Feedly sync, OPML import/export, Surf-capture import,
  refresh with ETag/If-Modified-Since, search, read/save state.
  `--format json` is the machine contract.
- **Node adapter** (`tools/paperboy-node.js`) owns the source: runs
  the host-placed paperboy binary (bob-built for fleet arch, not
  shipped in this package) with state under `PAPERBOY_DATA_DIR`,
  publishes `projection.json` (tier 3, staleness explicit) and
  `events.jsonl` (`paperboy.article.new`, idempotency key per stable
  article id). Live Unibus/Records publishing is host-side and
  blocked today; these files are the records-shaped seam.
- **Widget** (`ui/status.lua`) reads the projection only. It never
  talks to Feedly, feed servers, or Surf. Tier 3: absent incl.
  counts in share/guest/TV audiences.

## Sources

1. **Public feeds + Feedly API** — `soil:http`. Feedly sync reads
   `GET /v3/subscriptions` + `GET /v3/collections` (OPML fallback),
   token from `FEEDLY_ACCESS_TOKEN`, injected by the Geode lease
   `geode://fungos/<person>/feedly` at exec. Never stored or logged.
2. **OPML** — file or `--url` import; multi-category feeds merge
   into one record with all topics, title/htmlUrl preserved.
3. **Surf browser sessions** — `surf:session`. For Feedly
   sign-in/OPML export and any auth-walled or no-RSS source,
   paperboy does not embed a browser or scrape with reqwest. The
   host requests a Surf session (`surf_open`/`surf_observe`/
   `surf_read`/`surf_act`, revision-bound; `surf_fill_credential`
   exact-origin through the host broker only, no secret in or out),
   the peek stream (`media.video_stream.v1`) goes to Canvas —
   viewing is not control — and paperboy imports the resulting
   capture via `paperboy.source.surf_import`
   (`paperboy surf import <file>`, `paperboy.surf-import@1`
   envelope or raw OPML, provenance recorded). A capture carrying
   credential material is refused.

## Operations

Read (owner audience only; shared/guest = absent incl. counts):
`paperboy.status`, `paperboy.latest` (unread/topic/limit),
`paperboy.topics`, `paperboy.search`, `paperboy.health` (health
answers ok/staleness without counts outside private audience, for
replica qualification).

Write (single writer leader, fencing token, idempotent):
`paperboy.refresh`, `paperboy.mark_read`, `paperboy.feedly_sync`,
`paperboy.source.surf_import`.

Adapter CLI mirrors these:
`paperboy-node.js health|status|latest|topics|search <term>|refresh|mark-read <ids>|feedly-sync [--dry-run]|surf-import <file>|projection|loop [--audience private|shared|guest]`.
`loop` is the Pulse-style refresh interval
(`PAPERBOY_REFRESH_INTERVAL_SECONDS`, default 900) under the leader
lease.

## Replication / HA

3 replicas, one writer leader, anti-affinity one-per-node,
health-qualified before counting, `auto_populate: false`
(Q6-blocked). Read replicas serve the last projection with
`staleness_seconds` explicit; stale is labelled, never fresh.
See `replication.json` and `selection.json` (declared assets; the
loam manifest is deny-unknown-fields).

## Install / lifecycle (shadow only, on Avery's word naming the host)

```sh
loam plugin pack spore/                      # digest
loam install spore/ --root <root> --allow-unsigned-dev
loam status --root <root> --json
loam operations --root <root> --json
loam update spore/ --root <root> --allow-unsigned-dev   # retains previous generation
loam rollback dev.fpl.paperboy --root <root>            # exact previous digest
loam uninstall dev.fpl.paperboy --root <root>           # preserves user data
```

Known loam bug: exports-declaring spores can sit at
`registration_missing_or_stale` in doctor (receipt `registered_at`
equality); health qualification uses the health operation +
operations catalog, not doctor-ok.

Feedly token setup: mint the Geode lease
`geode://fungos/<person>/feedly` host-side (Avery), inject as
`FEEDLY_ACCESS_TOKEN` when exec'ing the adapter/binary. Until then,
import a Feedly OPML export (via Surf session or manual export)
with `paperboy import` / `paperboy surf import`.

## Honest limits

- No sign/publish/selection consumer (Q6): unsigned-dev shadow only.
- Binary is host-placed (bob build for fleet arch owed); the package
  ships adapter + UI + assets, not an arch binary.
- Projection/events are files today; live Unibus/Records publish,
  Canvas/Mu rendering proof, and the live Surf Feedly session on
  Neo are separate lanes, unverified here.

## Placement (Mycelium-owned, Soil-managed)

Desired state authority is Soil/Records: collection
`personal:paperboy`, id `selection`, schema
`paperboy.spore.selection@1` (placement metadata only; tier-3
reading data never enters that book). Load `soil/paperboy.soil`
in the Loam image, then one REPL form edits placement:

    (paperboy/set-refresh-interval! 600)
    (paperboy/set-replicas! 3)
    (paperboy/desired)

Each edit is a Records compare-and-swap; the revision bumps and
node adapters reconcile interval/role from the desired document
delivered over the Loam IPC seam (`desired.json` in the data dir
today, written by the host publisher; typed operations are the
contract). Adapters report `observed.json` (revision applied,
role, freshness TTL, provenance) and never decide placement.
Rollback: remove `desired.json`; the adapter returns to
env/systemd defaults exactly. Q6 remainder: sign/publish,
selection consumer in enrollment, lease gossip, personal-book
binding into the image, operations invocation over Loam IPC.
