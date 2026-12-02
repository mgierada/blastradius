local fixture = require("tests.nvim.fixture")
local config = require("blastradius.config")
local info = require("blastradius.render.info")
local model_mod = require("blastradius.model")
local panel = require("blastradius.render.panel")
local runner = require("blastradius.runner")
local stack = require("blastradius.render.stack")

local eq = MiniTest.expect.equality
local T = MiniTest.new_set()

local icons = config.defaults.icons

local function model()
  return model_mod.new(fixture())
end

---@param built blastradius.Builder
---@param needle string
---@return integer|nil 1-based line containing needle
local function find(built, needle)
  for i, text in ipairs(built.lines) do
    if text:find(needle, 1, true) then
      return i
    end
  end
  return nil
end

T["model"] = MiniTest.new_set()

T["model"]["assigns each hunk to its first symbol in review order"] = function()
  local m = model()
  eq(m.owned_hunks[0], { 0 })
  eq(m.owned_hunks[1], { 1 })
  eq(m.cluster_of[2], 0)
  eq(m.cluster_of[3], 1)
end

T["model"]["indexes edges and impact by symbol"] = function()
  local m = model()
  eq(#m.edges_in[0], 2)
  eq(m.edges_out[1][1].to, 0)
  eq(m.impact[0][1].qualname, "main")
end

T["panel"] = MiniTest.new_set()

T["panel"]["lists clusters and expands the current one"] = function()
  local built = panel.render(model(), { current = 0, expanded = { [0] = true }, viewed = {} }, icons)
  eq(find(built, "pkg/ · http.py, api.py +1 · fetch") ~= nil, true)
  local cluster_line = find(built, "[1] fetch (+2)")
  eq(built.items[cluster_line], { kind = "cluster", cluster = 0 })
  local symbol_line = find(built, "Client.load")
  eq(built.items[symbol_line].symbol, 1)
  eq(find(built, "lonely") ~= nil, true)
  eq(find(built, "test_fetch") ~= nil, true)
  eq(built.items[find(built, "README.md")], { kind = "file", path = "README.md" })
end

T["panel"]["collapsed clusters hide symbols and viewed clusters are marked"] = function()
  local state = { current = 0, expanded = {}, viewed = { [3] = true } }
  local built = panel.render(model(), state, icons)
  eq(find(built, "Client.load"), nil)
  eq(find(built, "lonely " .. icons.viewed) ~= nil, true)
end

T["stack"] = MiniTest.new_set()

T["stack"]["shows symbols in review order with relations and hunks"] = function()
  local built = stack.render(model(), 0, { expanded = {}, viewed = {} }, icons, function() end)
  local fetch = find(built, "fetch  function modified")
  local load = find(built, "Client.load  method")
  local test = find(built, "test_fetch  function added")
  eq(fetch < load and load < test, true)
  eq(find(built, "← used by Client.load, test_fetch? ✗") ~= nil, true)
  eq(find(built, "  pkg/ · http.py, api.py +1 · fetch") ~= nil, true)
  eq(find(built, "signature: +retries=3") ~= nil, true)
  eq(find(built, "flow: +raise ValueError") ~= nil, true)
  eq(find(built, "✗ 1 call(s) no longer match the signature") ~= nil, true)
  eq(find(built, "1 unchanged referrer(s)") ~= nil, true)
  eq(find(built, "Add retry to fetch") ~= nil, true)
  local added = find(built, "+def fetch(url, retries=3):")
  eq(built.items[added], { kind = "line", hunk = 0, symbol = 0, path = "pkg/http.py", line = 1 })
  local groups = {}
  for _, hl in ipairs(built.line_highlights) do
    groups[hl.group] = (groups[hl.group] or 0) + 1
  end
  eq(groups, { BlastAdd = 4, BlastDelete = 2 })
end

T["stack"]["expanded symbols show the full head body with removals interleaved"] = function()
  local file = { "def fetch(url, retries=3):", "    return get(url)", "", "def get(url):" }
  local read = function(path)
    eq(path, "pkg/http.py")
    return file
  end
  local built = stack.render(model(), 0, { expanded = { [0] = true }, viewed = {} }, icons, read)
  local header = find(built, "@@ fetch (full body) @@")
  eq(built.lines[header + 1], "-def fetch(url):")
  eq(built.lines[header + 2], "+def fetch(url, retries=3):")
  eq(built.lines[header + 3], "     return get(url)")
  eq(find(built, "def get(url)"), nil)
end

T["stack"]["renders an empty report"] = function()
  local report = fixture()
  report.clusters = {}
  local built = stack.render(model_mod.new(report), 0, { expanded = {}, viewed = {} }, icons, function() end)
  eq(built.lines, { "No clusters: nothing to review." })
end

T["info"] = MiniTest.new_set()

T["info"]["shows relations, impact and commits"] = function()
  local built = info.render(model(), 0)
  eq(find(built, "used by:") ~= nil, true)
  eq(find(built, "by name only") ~= nil, true)
  local impact = find(built, "pkg/cli.py:5 main")
  eq(built.items[impact], { kind = "impact", path = "pkg/cli.py", line = 5 })
  eq(find(built, "pkg/cli.py:5 main  ✓ matches new signature") ~= nil, true)
  eq(find(built, "✗ line 2: missing required argument 'url'") ~= nil, true)
  eq(find(built, "signature: +retries=3") ~= nil, true)
  eq(find(built, "Add retry to fetch") ~= nil, true)
end

T["runner"] = MiniTest.new_set()

T["runner"]["builds the CLI command"] = function()
  local cmd = runner.command("blast", "main..x", "/repo", { "--no-blame" })
  eq(cmd, { "blast", "analyze", "main..x", "--repo", "/repo", "--format", "json", "--no-blame" })
end

T["runner"]["decodes JSON null as nil"] = function()
  local report = runner.decode('{"a": null, "b": [1]}')
  eq(report, { b = { 1 } })
  local _, err = runner.decode("not json")
  eq(type(err), "string")
end


T["syntax"] = MiniTest.new_set()

local function snippet_builder(lines)
  local builder = require("blastradius.render.builder")
  local prefix = { added = "+", removed = "-", context = " " }
  local b = builder.new()
  b:begin_code("example.lua")
  for _, entry in ipairs(lines) do
    local row = b:add({ { prefix[entry[1]] .. entry[2] } })
    b:code_line(row, entry[1], entry[2])
  end
  return b
end

local function groups_at(b, row, col)
  local found = {}
  for _, h in ipairs(b.highlights) do
    if h.row == row and h.col == col then
      table.insert(found, h.group)
    end
  end
  return found
end

T["syntax"]["highlights old and new sides past the diff prefix"] = function()
  local syntax = require("blastradius.render.syntax")
  local b = snippet_builder({
    { "removed", "local a = 1" },
    { "added", "local b = 'x'" },
    { "context", "return a" },
  })
  syntax.highlight(b)
  eq(vim.tbl_contains(groups_at(b, 0, 1), "@keyword.lua"), true)
  eq(vim.tbl_contains(groups_at(b, 1, 1), "@keyword.lua"), true)
  eq(vim.tbl_contains(groups_at(b, 1, 11), "@string.lua"), true)
  -- Context lines are highlighted from the new side only.
  eq(#groups_at(b, 2, 1), 1)
end

T["syntax"]["skips files without a parser"] = function()
  local syntax = require("blastradius.render.syntax")
  eq(syntax.lang_for("notes.unknownext"), nil)
end


T["stack"]["groups text links by kind"] = function()
  local report = fixture()
  table.insert(report.edges, { from = 1, to = 3, kind = "mention", via = "other.py", confidence = "low", hub = false })
  table.insert(report.edges, { from = 0, to = 3, kind = "shared", via = "cycle_59", confidence = "low", hub = false })
  local relations = stack.relations(model_mod.new(report), 3)
  local by_label = {}
  for _, r in ipairs(relations) do
    by_label[r.label] = r.names
  end
  eq(by_label["← mentioned by"], { "Client.load" })
  eq(by_label["≈ shares"], { "cycle_59 with fetch" })
end


T["graph"] = MiniTest.new_set()

T["graph"]["embeds raw report JSON and focus into the template"] = function()
  local graph = require("blastradius.graph")
  local html = graph.page('{"clusters":[],"note":"</script>"}', 2)
  eq(html:find("const REPORT = {\"clusters\":[]", 1, true) ~= nil, true)
  eq(html:find("const FOCUS = 2;", 1, true) ~= nil, true)
  eq(html:find("\\u003c/script>", 1, true) ~= nil, true)
  eq(html:find("/*BLAST_REPORT*/", 1, true), nil)
end


T["overview"] = MiniTest.new_set()

T["overview"]["renders attention, interface, flows, side changes and tests"] = function()
  local overview = require("blastradius.render.overview")
  local built, flow_lines = overview.render(model())
  eq(find(built, "━━ NEEDS ATTENTION") ~= nil, true)
  local finding = find(built, "✗ tests/test_http.py:2")
  eq(built.items[finding].kind, "finding")
  eq(find(built, "API   ~ fetch  +retries=3") ~= nil, true)
  eq(built.lines[flow_lines[1]], " 1 pkg/cli.py  (2 changes)")
  local unchanged = find(built, "◦ CLI run  cli.py:4")
  local changed = find(built, "[mod] fetch  http.py:1  {+retries=3}")
  eq(unchanged < changed, true)
  eq(built.items[changed].symbol, 0)
  eq(find(built, "⚙ mentions pkg/other.py") ~= nil, true)
  eq(find(built, "━━ SIDE CHANGES") ~= nil, true)
  eq(find(built, " tests/test_http.py  +1 ~0 -0") ~= nil, true)
end


T["graph"]["draws boxes, arrows and clickable spans"] = function()
  local graph = require("blastradius.render.graph")
  local nodes = {
    { id = "a", label = "run", status = "unchanged", path = "cli.py", line = 4 },
    { id = "b", label = "fetch", status = "modified", symbol = 0 },
    { id = "c", label = "get", status = "new", symbol = 3 },
  }
  local edges = { { from = "a", to = "b", kind = "call" }, { from = "b", to = "c", kind = "call" }, { from = "a", to = "c", kind = "reference" } }
  local built = graph.render("flow", nodes, edges)
  local text = table.concat(built.lines, "\n")
  eq(text:find("│ ◦ run │", 1, true) ~= nil, true)
  eq(text:find("│ ~ fetch │", 1, true) ~= nil, true)
  eq(text:find("▼", 1, true) ~= nil, true)
  eq(text:find("▽", 1, true) ~= nil, true)
  local row = find(built, "~ fetch")
  local col = built.lines[row]:find("fetch", 1, true)
  eq(graph.node_at(built.items[row], col).symbol, 0)
  eq(graph.node_at(built.items[row], 10000), nil)
end

T["graph"]["flow graph shares repeated callees and links mentioned configs"] = function()
  local graph_data = require("blastradius.render.graph_data")
  local m = model()
  local nodes, edges = graph_data.flow(m, m.report.flows[1])
  eq(vim.tbl_map(function(n) return n.label end, nodes), { "CLI run", "Client.load", "fetch", "lonely" })
  eq(#edges, 3)
  local mention = vim.tbl_filter(function(e) return e.kind == "mention" end, edges)
  eq(#mention, 1)
  eq(mention[1].to, "s3")
end

T["graph"]["survives cycles"] = function()
  local graph = require("blastradius.render.graph")
  local nodes = { { id = "a", label = "a" }, { id = "b", label = "b" } }
  local built = graph.render("cycle", nodes, { { from = "a", to = "b", kind = "call" }, { from = "b", to = "a", kind = "call" } })
  eq(table.concat(built.lines, "\n"):find("▲", 1, true) ~= nil, true)
end


T["help"] = MiniTest.new_set()

T["help"]["lists configured keys, skips disabled ones and shows the legend"] = function()
  local help = require("blastradius.render.help")
  local keys = vim.deepcopy(config.defaults.keymaps)
  keys.ascii_graph = "<leader>g"
  keys.refresh = ""
  local built = help.render(keys)
  eq(find(built, "<leader>g") ~= nil, true)
  eq(find(built, "Press <leader>g to see a flow") ~= nil, true)
  eq(find(built, "Re-run the analysis"), nil)
  eq(find(built, "Back to the overview") ~= nil, true)
  eq(find(built, "Legend") ~= nil, true)
end

return T
