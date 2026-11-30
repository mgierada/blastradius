---Overview: needs attention → interface changes → flows → side changes → tests.
local builder = require("lens.render.builder")

local M = {}

local SEVERITY = {
  error = { "✗", "LensDangling" },
  warning = { "!", "LensModified" },
  note = { "⚑", "LensDim" },
}
local INTERFACE_KIND = {
  command = "CLI",
  route = "HTTP",
  setting = "ENV",
  make_target = "MAKE",
  infra = "INFRA",
  dependency = "DEPS",
  api = "API",
}
local DELTA = {
  added = { "+", "LensAdded" },
  changed = { "~", "LensModified" },
  removed = { "-", "LensDeleted" },
}
local STATUS = {
  new = { "[new]", "LensAdded" },
  modified = { "[mod]", "LensModified" },
  moved = { "[moved]", "LensMoved" },
  unchanged = { "◦", "LensDim" },
}

---@param b lens.Builder
---@param title string
local function section(b, title)
  b:blank()
  b:add({ { "━━ " .. title, "LensTitle" } }, { kind = "section" })
end

---@param path string
---@return string
local function basename(path)
  return vim.fn.fnamemodify(path, ":t")
end

---@param model lens.Model
---@return lens.Builder builder, table<integer, integer> flow_lines line of each flow (1-based index)
function M.render(model)
  local b = builder.new()
  local report = model.report
  local stats = report.stats
  b:add({
    { "LENS ", "LensTitle" },
    { report.base.rev .. "..." .. report.head.rev, "LensTitle" },
    { ("   %d files · +%d -%d · %d commits"):format(stats.files, stats.additions, stats.deletions, #report.commits), "LensDim" },
  }, { kind = "overview" })
  M.render_attention(b, report.attention or {})
  M.render_interface(b, report.interface or {})
  local flow_lines = M.render_flows(b, model, report.flows or {})
  M.render_configs(b, report.configs or {})
  M.render_side(b, model, report.side_changes or {})
  M.render_tests(b, model)
  return b, flow_lines
end

---@param b lens.Builder
---@param findings table[]
function M.render_attention(b, findings)
  if #findings == 0 then
    return
  end
  section(b, "NEEDS ATTENTION")
  for _, finding in ipairs(findings) do
    local mark = SEVERITY[finding.severity] or SEVERITY.note
    b:add({
      { " " .. mark[1] .. " ", mark[2] },
      { ("%s:%d"):format(finding.path, finding.line), "LensPath" },
      { "  " .. finding.message },
    }, { kind = "finding", path = finding.path, line = finding.line, symbol = finding.symbol })
  end
end

---@param b lens.Builder
---@param changes table[]
function M.render_interface(b, changes)
  if #changes == 0 then
    return
  end
  section(b, "INTERFACE CHANGES")
  for _, change in ipairs(changes) do
    local delta = DELTA[change.delta] or DELTA.changed
    b:add({
      { (" %-5s "):format(INTERFACE_KIND[change.kind] or change.kind), "LensDim" },
      { delta[1] .. " ", delta[2] },
      { change.name, "LensSymbol" },
      { change.detail ~= "" and ("  " .. change.detail) or "", "LensDim" },
    }, { kind = "interface", path = change.path, line = change.line, symbol = change.symbol })
  end
end

---@param b lens.Builder
---@param model lens.Model
---@param flows table[]
---@return table<integer, integer>
function M.render_flows(b, model, flows)
  local lines = {}
  if #flows == 0 then
    return lines
  end
  section(b, "FLOWS  (◦ = unchanged code shown as context)")
  for index, flow in ipairs(flows) do
    b:blank()
    local row = b:add({
      { (" %d "):format(index), "LensDim" },
      { flow.title, "LensPath" },
      { ("  (%d changes)"):format(#flow.changes), "LensDim" },
    }, { kind = "flow", flow = index })
    lines[index] = row + 1
    for _, entry in ipairs(flow.entries) do
      M.render_node(b, model, entry, "   ")
    end
    if #flow.also > 0 then
      local labels = vim.tbl_map(function(n)
        return n.label
      end, flow.also)
      b:add({ { "   also reached from: ", "LensDim" }, { table.concat(labels, "; ") } }, { kind = "flow", flow = index })
    end
  end
  return lines
end

---@param b lens.Builder
---@param model lens.Model
---@param node table
---@param indent string
function M.render_node(b, model, node, indent)
  local status = STATUS[node.status] or STATUS.unchanged
  b:add({
    { indent .. status[1] .. " ", status[2] },
    { node.label, node.status == "unchanged" and "LensDim" or "LensSymbol" },
    { ("  %s:%d"):format(basename(node.path), node.line), "LensDim" },
    { node.note and ("  {" .. node.note .. "}") or "", "LensModified" },
    { node.repeated and "  ↑ above" or "", "LensDim" },
  }, { kind = "flow_node", path = node.path, line = node.line, symbol = node.symbol })
  for _, mentioned in ipairs(node.mentions or {}) do
    local target = model:symbol(mentioned)
    b:add({ { indent .. "  ⚙ mentions ", "LensDim" }, { target.path, "LensPath" } }, {
      kind = "flow_node",
      path = target.path,
      line = 1,
      symbol = mentioned,
    })
  end
  for _, child in ipairs(node.children or {}) do
    M.render_node(b, model, child, indent .. "  ")
  end
end

---Config files grouped by identical readers, with the code reading their changed keys.
---@param b lens.Builder
---@param links table[]
function M.render_configs(b, links)
  if #links == 0 then
    return
  end
  section(b, "CONFIGS  (changed config files and the code reading them)")
  local groups = {}
  for _, link in ipairs(links) do
    local signature = table.concat(vim.tbl_map(function(r)
      return r.path .. ":" .. r.qualname
    end, link.readers), ";")
    local group = vim.iter(groups):find(function(g)
      return g.signature == signature
    end)
    if group then
      table.insert(group.links, link)
    else
      table.insert(groups, { signature = signature, links = { link } })
    end
  end
  for _, group in ipairs(groups) do
    local first = group.links[1]
    local names = vim.tbl_map(function(l)
      return basename(l.path)
    end, group.links)
    local title = #names == 1 and names[1] or ("%d files: %s"):format(#names, table.concat(names, ", "))
    local unread = vim.tbl_map(function(k)
      return k.key
    end, vim.tbl_filter(function(k)
      return not k.read
    end, first.keys))
    b:blank()
    b:add({
      { " ⚙ ", "LensDim" },
      { title, "LensPath" },
      { ("  %d changed keys"):format(#first.keys), "LensDim" },
      { #unread > 0 and ("  (not read in this repo: " .. table.concat(unread, ", ") .. ")") or "", "LensDim" },
    }, { kind = "symbol", symbol = first.symbol, path = first.path, line = 1 })
    for _, reader in ipairs(first.readers) do
      local status = reader.symbol and STATUS.modified or STATUS.unchanged
      b:add({
        { "   ← " .. status[1] .. " ", status[2] },
        { reader.qualname, reader.symbol and "LensSymbol" or "LensDim" },
        { ("  %s:%d  "):format(basename(reader.path), reader.line), "LensDim" },
        { table.concat(reader.keys, ", ") },
        { reader.entry and ("  ⇐ " .. reader.entry) or "", "LensCommit" },
      }, { kind = "config_reader", path = reader.path, line = reader.line, symbol = reader.symbol })
    end
  end
end

---@param b lens.Builder
---@param model lens.Model
---@param ids integer[]
function M.render_side(b, model, ids)
  if #ids == 0 then
    return
  end
  section(b, "SIDE CHANGES  (not on any flow)")
  for _, id in ipairs(ids) do
    local symbol = model:symbol(id)
    local name = symbol.kind == "file" and "" or ("  " .. model:symbol_name(id))
    local nature = symbol.nature and ("  (" .. symbol.nature .. " only)") or ""
    b:add({
      { " " .. symbol.path, "LensPath" },
      { name, "LensSymbol" },
      { nature, "LensDim" },
    }, { kind = "symbol", symbol = id, path = symbol.path, line = model:symbol_line(id) })
  end
end

---@param b lens.Builder
---@param model lens.Model
function M.render_tests(b, model)
  local files, order = {}, {}
  for _, symbol in ipairs(model.report.symbols) do
    if symbol.is_test then
      if not files[symbol.path] then
        files[symbol.path] = { added = 0, modified = 0, deleted = 0, first = symbol.id }
        table.insert(order, symbol.path)
      end
      local counts = files[symbol.path]
      local key = symbol.change == "added" and "added" or symbol.change == "deleted" and "deleted" or "modified"
      counts[key] = counts[key] + 1
    end
  end
  if #order == 0 then
    return
  end
  table.sort(order)
  section(b, "TESTS")
  for _, path in ipairs(order) do
    local c = files[path]
    b:add({
      { " " .. path, "LensPath" },
      { ("  +%d ~%d -%d"):format(c.added, c.modified, c.deleted), "LensDim" },
    }, { kind = "symbol", symbol = c.first, path = path, line = 1 })
  end
end

return M
