-- dev.fpl.paperboy 0.2.0 owner-audience Canvas status surface.
-- Tier 3 personal reading: renders nothing (not even counts)
-- outside private audience. The widget reads the projection the
-- node adapter publishes; it never talks to Feedly or feed servers.
--
-- Expected projection: paperboy.projection@1
-- { generated_at, staleness_seconds, stale, status={...},
--   latest={ {id,title,topics,published,seen,saved}, ... },
--   topics={ {name,articles,unread}, ... }, health={...} }

local M = {}

M.id = "dev.fpl.paperboy"
M.audience = "owner"
M.tier = 3
M.health = "paperboy.health@1"

local function is_private(audience)
  return audience == "private" or audience == "tv-private"
end

-- projection: decoded paperboy.projection@1 table or nil.
-- audience: "private" | "tv-private" | "shared" | "guest" | "tv-shared"
-- Returns a widget description, or nil to render nothing.
function M.render(projection, audience)
  if not is_private(audience) then
    return nil -- tier 3 absent incl. counts in share/guest/TV
  end
  if not projection or not projection.status then
    return nil
  end
  local items = {}
  for _, a in ipairs(projection.latest or {}) do
    if not a.seen then
      items[#items + 1] = {
        id = a.id,
        title = a.title,
        topics = a.topics,
        published = a.published,
        saved = a.saved and true or false,
        url = a.url,
      }
      if #items >= 10 then break end
    end
  end
  return {
    kind = "paperboy-latest",
    audience = "owner",
    tier = 3,
    unread = projection.status.unread_articles,
    total_feeds = projection.status.total_feeds,
    failing_feeds = projection.status.failing_feeds,
    staleness_seconds = projection.staleness_seconds,
    stale = projection.stale and true or false,
    items = items,
  }
end

return M
