---Help window content: workflow, key bindings (as configured) and symbol legend.
local builder = require("blastradius.render.builder")

local M = {}

---Display width of the legend's symbol column.
local LEGEND_WIDTH = 22

---Key bindings by section: config key name and what it does.
M.SECTIONS = {
  {
    title = "Navigate",
    keys = {
      { "select", "Open the item under the cursor (finding, flow node, config reader, cluster, symbol, graph box)" },
      { "back", "Back to the overview" },
      { "focus", "Cycle focus: panel → main → info" },
      { "next_cluster", "Next cluster" },
      { "prev_cluster", "Previous cluster" },
      { "next_hunk", "Next hunk" },
      { "prev_hunk", "Previous hunk" },
      { "next_symbol", "Next symbol" },
      { "prev_symbol", "Previous symbol" },
    },
  },
  {
    title = "Views",
    keys = {
      { "ascii_graph", "ASCII graph of the flow under the cursor, the open definition or the cluster" },
      { "graph", "Interactive graph in the browser" },
      { "hover", "Floating details of the symbol under the cursor" },
      { "expand", "Show a definition's full body instead of its hunks" },
      { "toggle_info", "Show / hide the info window" },
    },
  },
  {
    title = "Code",
    keys = {
      { "open_diff", "Side-by-side diff of the file (Diffview when installed)" },
      { "open_file", "Open the file at the reviewed head revision" },
    },
  },
  {
    title = "Review",
    keys = {
      { "toggle_viewed", "Mark viewed (a symbol, or a whole cluster on its line)" },
      { "refresh", "Re-run the analysis (viewed marks are kept)" },
      { "close", "Close blastradius" },
      { "help", "This help" },
    },
  },
}

---Workflow steps; `{select}`-style placeholders are replaced by the configured keys.
M.WORKFLOW = {
  "Start in the overview: resolve ✗ findings, then read the interface changes.",
  "Follow each flow from its entry point; {select} opens a definition with its diff.",
  "Press {ascii_graph} to see a flow, definition or cluster as a graph; {back} returns to the overview.",
}

M.LEGEND = {
  { "[new] [mod] [moved]", "changed definitions;  ◦  unchanged code shown as context" },
  { "✗  !  ⚑", "error (broken call, removed name in use) · warning · note" },
  { "↑ above", "already expanded earlier in the same flow" },
  { "⚙", "config file; ← reader of its keys, ⇐ entry point reaching the reader" },
  { "▼  ▽  ▲", "graph: call · reference or mention · call back up a cycle" },
  { "+  ~  -  >", "added · modified · removed · moved" },
  { "{docs only}", "cosmetic change: formatting / docs / names only" },
}

---@param keymaps table<string, string> configured keys
---@return blastradius.Builder
function M.render(keymaps)
  local b = builder.new()
  b:add({ { "blastradius", "BlastTitle" }, { " — review a branch: overview → flows → definitions", "BlastDim" } })
  b:blank()
  for i, step in ipairs(M.WORKFLOW) do
    local text = step:gsub("{([%w_]+)}", function(name)
      local key = keymaps[name]
      return (key and key ~= "") and key or ("<" .. name .. ">")
    end)
    b:add({ { (" %d. "):format(i), "BlastDim" }, { text } })
  end
  local width = 0
  for _, key in pairs(keymaps) do
    width = math.max(width, vim.fn.strdisplaywidth(key))
  end
  for _, section in ipairs(M.SECTIONS) do
    b:blank()
    b:add({ { section.title, "BlastTitle" } })
    for _, entry in ipairs(section.keys) do
      local key = keymaps[entry[1]]
      if key and key ~= "" then
        local pad = string.rep(" ", width - vim.fn.strdisplaywidth(key))
        b:add({ { "  " .. key .. pad, "BlastCommit" }, { "  " .. entry[2] } })
      end
    end
  end
  b:blank()
  b:add({ { "Legend", "BlastTitle" } })
  for _, entry in ipairs(M.LEGEND) do
    local pad = string.rep(" ", math.max(1, LEGEND_WIDTH - vim.fn.strdisplaywidth(entry[1])))
    b:add({ { "  " .. entry[1] .. pad, "BlastSymbol" }, { entry[2], "BlastDim" } })
  end
  return b
end

return M
