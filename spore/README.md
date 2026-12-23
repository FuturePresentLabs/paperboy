# Paperboy spore

Installable package (schema=1), unsigned-dev only. Q6 gate: no
sign/publish CLI, command packages unsignable, no publisher pin, no
selection consumer in enrollment yet — so this never auto-populates
beyond an explicitly selected shadow scope, and only on Avery's
word naming the host.

Full manual: [docs/man.md](docs/man.md). Proof:
`proof/run-proof.sh` (disposable loam root, fixtures only).

## Roles (HA)

- **Read replica** (default): stateless, any eligible owner-trust
  node, serves the last projection with `staleness_seconds`
  explicit. Health-qualified before counting toward replica count.
  Tier 3: absent incl. counts in share/guest/TV.
- **Writer leader** (exactly one): owns the per-person state dir;
  refresh/mark-read/Feedly-sync/Surf-import are leader-only under a
  lease + monotonic fencing token; events carry idempotency keys,
  so failover cannot double-emit `paperboy.article.new`. Feedly
  token bound to a Geode lease (`geode://fungos/<person>/feedly`),
  injected at exec, never in guest/state/logs.

## Sources

Public feeds + Feedly API over `soil:http`; OPML file/URL; and
Surf browser sessions (`surf:session`) for Feedly sign-in/export
and auth-walled/no-RSS sources — revision-bound
`surf_open/observe/read/act`, credential fill via host broker only,
peek `media.video_stream.v1` to Canvas (viewing != control),
paperboy imports the capture with provenance. No embedded browser,
no reqwest scraping of auth-walled sources, no raw credentials.

## Operations

`tools/paperboy-node.js health|status|latest|topics|search|refresh|mark-read|feedly-sync|surf-import|projection|loop`
with `--audience private|tv-private|shared|guest|tv-shared`
(default shared = tier-3 absent incl. counts). Data:
`$PAPERBOY_DATA_DIR` (state/projection/events), else the fictional
fixture projection in `fixtures/projection.json`. No real reading
data ships here.
