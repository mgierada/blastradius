---Left panel: cluster tree plus files without symbol-level analysis.
local builder = require("blastradius.render.builder")
local hl = require("blastradius.highlights")

local M = {}

---@class blastradius.PanelState
---@field mode "overview"|"cluster"|"symbol" what the main view shows
---@field current integer|nil cluster shown in the main view
---@field expanded table<integer, boolean> clusters unfolded in the tree
---@field viewed table<integer, boolean> symbols marked as viewed

---@param cluster table
---@param viewed table<integer, boolean>
---@return boolean
local function cluster_viewed(cluster, viewed)
  for _, id in ipairs(cluster.symbols) do
    if not viewed[id] then
      return false
    end
  end
  return #cluster.symbols > 0
end

---@param model blastradius.Model
---@param state blastradius.PanelState
---@param icons table<string, string>
---@return blastradius.Builder
function M.render(model, state, icons)
  local b = builder.new()
  local report = model.report
  b:add({ { "BLAST RADIUS ", "BlastTitle" }, { report.base.rev .. "..." .. report.head.rev, "BlastTitle" } })
  local stats = report.stats
  b:add({
    {
      ("%d clusters · %d symbols · +%d -%d"):format(
        stats.clusters,
        stats.symbols,
        stats.additions,
        stats.deletions
      ),
      "BlastDim",
    },
  })
  b:blank()
  local overview_row = b:add({ { "◆ Overview", "BlastSymbol" } }, { kind = "overview" })
  if state.mode == "overview" then
    b:line_highlight(overview_row, "BlastCurrent")
  end
  for index, flow in ipairs(report.flows or {}) do
    b:add({
      { ("   %d "):format(index), "BlastDim" },
      { vim.fn.fnamemodify(flow.title, ":h:t") .. "/" .. vim.fn.fnamemodify(flow.title, ":t") },
      { ("  (%d)"):format(#flow.changes), "BlastDim" },
    }, { kind = "flow", flow = index })
  end
  b:blank()
  b:add({ { "Clusters", "BlastTitle" } })
  for _, cluster in ipairs(report.clusters) do
    M.render_cluster(b, model, cluster, state, icons)
  end
  if #report.unclustered_files > 0 then
    b:blank()
    b:add({ { ("Not analysed (%d)"):format(#report.unclustered_files), "BlastTitle" } })
    for _, path in ipairs(report.unclustered_files) do
      b:add({ { "    " }, { path, "BlastPath" } }, { kind = "file", path = path })
    end
  end
  return b
end

---@param b blastradius.Builder
---@param model blastradius.Model
---@param cluster table
---@param state blastradius.PanelState
---@param icons table<string, string>
function M.render_cluster(b, model, cluster, state, icons)
  local open = state.expanded[cluster.id]
  local done = cluster_viewed(cluster, state.viewed)
  local row = b:add({
    { (open and icons.expanded or icons.collapsed) .. " " },
    { ("[%d] "):format(cluster.id + 1), "BlastDim" },
    { cluster.title, done and "BlastViewed" or "BlastSymbol" },
    { done and (" " .. icons.viewed) or "", "BlastAdded" },
  }, { kind = "cluster", cluster = cluster.id })
  if state.mode == "cluster" and state.current == cluster.id then
    b:line_highlight(row, "BlastCurrent")
  end
  if not open then
    return
  end
  if cluster.subtitle and cluster.subtitle ~= "" then
    b:add({ { "    " .. cluster.subtitle, "BlastDim" } }, { kind = "cluster", cluster = cluster.id })
  end
  for _, id in ipairs(cluster.symbols) do
    local symbol = model:symbol(id)
    local viewed = state.viewed[id]
    local named_by_file = symbol.kind == "module" or symbol.kind == "file"
    local file = named_by_file and "" or ("  " .. vim.fn.fnamemodify(symbol.path, ":t"))
    b:add({
      { "    " },
      { icons[symbol.change] .. " ", hl.for_change(symbol.change) },
      { model:symbol_name(id), viewed and "BlastViewed" or nil },
      { file, "BlastDim" },
      { (symbol.broken_calls or 0) > 0 and " ✗" or "", "BlastDangling" },
      { viewed and (" " .. icons.viewed) or "", "BlastAdded" },
    }, { kind = "symbol", cluster = cluster.id, symbol = id })
  end
end

return M
