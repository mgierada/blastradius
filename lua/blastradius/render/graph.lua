---Layered ASCII drawing of a small directed graph (a flow, a cluster, a symbol's neighbourhood).
---
---Layout: break cycles, assign layers by longest path, insert pass-through points for edges
---spanning several layers, order each layer by the barycenter of its neighbours, then draw boxes
---and edges on a character grid. Lines are stored as direction bits per cell and merged, so
---crossing or joining edges render as `┼`, `┬`, `├`, …
local builder = require("blastradius.render.builder")

local M = {}

---@class blastradius.GraphNode
---@field id string
---@field label string
---@field status "new"|"modified"|"moved"|"unchanged"|nil
---@field symbol integer|nil
---@field path string|nil
---@field line integer|nil

---@class blastradius.GraphEdge
---@field from string
---@field to string
---@field kind string|nil "call" draws ▼, anything else ▽

local MAX_LABEL = 30
local GAP = 3
local MAX_NODES = 40
local SWEEPS = 4

local UP, DOWN, LEFT, RIGHT = 1, 2, 4, 8
local LINE_CHARS = {
  [UP] = "│", [DOWN] = "│", [UP + DOWN] = "│",
  [LEFT] = "─", [RIGHT] = "─", [LEFT + RIGHT] = "─",
  [DOWN + RIGHT] = "┌", [DOWN + LEFT] = "┐", [UP + RIGHT] = "└", [UP + LEFT] = "┘",
  [UP + DOWN + RIGHT] = "├", [UP + DOWN + LEFT] = "┤",
  [DOWN + LEFT + RIGHT] = "┬", [UP + LEFT + RIGHT] = "┴",
  [UP + DOWN + LEFT + RIGHT] = "┼",
}
local PREFIX = { new = "+ ", modified = "~ ", moved = "> ", unchanged = "◦ " }
local GROUP = { new = "BlastAdded", modified = "BlastModified", moved = "BlastMoved", unchanged = "BlastDim" }

---@param text string
---@return string
local function truncate(text)
  if vim.fn.strchars(text) <= MAX_LABEL then
    return text
  end
  return vim.fn.strcharpart(text, 0, MAX_LABEL - 1) .. "…"
end

---Keep the graph readable: the first MAX_NODES nodes in breadth-first order from the roots.
---@param nodes blastradius.GraphNode[]
---@param edges blastradius.GraphEdge[]
---@return blastradius.GraphNode[], blastradius.GraphEdge[], integer hidden
local function limit(nodes, edges)
  if #nodes <= MAX_NODES then
    return nodes, edges, 0
  end
  local has_in, out = {}, {}
  for _, e in ipairs(edges) do
    has_in[e.to] = true
    out[e.from] = out[e.from] or {}
    table.insert(out[e.from], e.to)
  end
  local keep, order, queue = {}, {}, {}
  for _, n in ipairs(nodes) do
    if not has_in[n.id] then
      table.insert(queue, n.id)
    end
  end
  if #queue == 0 then
    queue = { nodes[1].id }
  end
  while #queue > 0 and #order < MAX_NODES do
    local id = table.remove(queue, 1)
    if not keep[id] then
      keep[id] = true
      table.insert(order, id)
      vim.list_extend(queue, out[id] or {})
    end
  end
  local kept_nodes = vim.tbl_filter(function(n)
    return keep[n.id]
  end, nodes)
  local kept_edges = vim.tbl_filter(function(e)
    return keep[e.from] and keep[e.to]
  end, edges)
  return kept_nodes, kept_edges, #nodes - #kept_nodes
end

---Layer of every node (longest path from a source), after reversing cycle-closing edges.
---@param ids string[]
---@param edges blastradius.GraphEdge[]
---@return table<string, integer> layer, {from: string, to: string, kind: string|nil}[] dag_edges
local function assign_layers(ids, edges)
  local out = {}
  for _, e in ipairs(edges) do
    out[e.from] = out[e.from] or {}
    table.insert(out[e.from], e)
  end
  local state, dag = {}, {}
  local function visit(id)
    state[id] = "active"
    for _, e in ipairs(out[id] or {}) do
      if state[e.to] == "active" then
        table.insert(dag, { from = e.to, to = e.from, kind = e.kind, reversed = true })
      else
        table.insert(dag, { from = e.from, to = e.to, kind = e.kind })
        if not state[e.to] then
          visit(e.to)
        end
      end
    end
    state[id] = "done"
  end
  for _, id in ipairs(ids) do
    if not state[id] then
      visit(id)
    end
  end
  local layer, indegree, succ = {}, {}, {}
  for _, id in ipairs(ids) do
    layer[id], indegree[id], succ[id] = 0, 0, {}
  end
  for _, e in ipairs(dag) do
    if e.from ~= e.to then
      indegree[e.to] = indegree[e.to] + 1
      table.insert(succ[e.from], e.to)
    end
  end
  local queue = vim.tbl_filter(function(id)
    return indegree[id] == 0
  end, ids)
  while #queue > 0 do
    local id = table.remove(queue, 1)
    for _, next_id in ipairs(succ[id]) do
      layer[next_id] = math.max(layer[next_id], layer[id] + 1)
      indegree[next_id] = indegree[next_id] - 1
      if indegree[next_id] == 0 then
        table.insert(queue, next_id)
      end
    end
  end
  return layer, dag
end

---@param nodes blastradius.GraphNode[]
---@param edges blastradius.GraphEdge[]
---@return table layout { layers: string[][], node: table<string, table>, segments: table[] }
function M.layout(nodes, edges)
  local ids = vim.tbl_map(function(n)
    return n.id
  end, nodes)
  local layer, dag = assign_layers(ids, edges)
  local node = {}
  for _, n in ipairs(nodes) do
    local label = (PREFIX[n.status or "unchanged"] or "") .. truncate(n.label)
    node[n.id] = { data = n, label = label, width = vim.fn.strdisplaywidth(label) + 4, layer = layer[n.id] }
  end
  -- Long edges pass through invisible one-column points in the layers they cross.
  local segments, dummy_count = {}, 0
  for _, e in ipairs(dag) do
    if e.from ~= e.to then
      local previous = e.from
      for l = layer[e.from] + 1, layer[e.to] - 1 do
        dummy_count = dummy_count + 1
        local id = "·" .. dummy_count
        node[id] = { dummy = true, width = 1, layer = l }
        table.insert(segments, { from = previous, to = id, kind = e.kind, reversed = e.reversed, first = previous == e.from })
        previous = id
      end
      table.insert(segments, { from = previous, to = e.to, kind = e.kind, reversed = e.reversed, first = previous == e.from, last = true })
    end
  end
  local layers = {}
  for id, n in pairs(node) do
    layers[n.layer + 1] = layers[n.layer + 1] or {}
    table.insert(layers[n.layer + 1], id)
  end
  -- Initial order: input order for real nodes, creation order for pass-through points.
  local order = {}
  for i, id in ipairs(ids) do
    order[id] = i
  end
  local function rank(id)
    return order[id] or (#ids + (tonumber(id:match("%d+$")) or 0))
  end
  for _, list in ipairs(layers) do
    table.sort(list, function(a, b)
      return rank(a) < rank(b)
    end)
  end
  M.order_layers(layers, segments)
  return { layers = layers, node = node, segments = segments }
end

---Barycenter sweeps: each node moves towards the average position of its neighbours.
---@param layers string[][]
---@param segments table[]
function M.order_layers(layers, segments)
  local preds, succs = {}, {}
  for _, s in ipairs(segments) do
    preds[s.to] = preds[s.to] or {}
    succs[s.from] = succs[s.from] or {}
    table.insert(preds[s.to], s.from)
    table.insert(succs[s.from], s.to)
  end
  local function positions(list)
    local pos = {}
    for i, id in ipairs(list) do
      pos[id] = i
    end
    return pos
  end
  local function sort_by(list, neighbours, pos)
    local keyed = {}
    for i, id in ipairs(list) do
      local sum, count = 0, 0
      for _, other in ipairs(neighbours[id] or {}) do
        if pos[other] then
          sum, count = sum + pos[other], count + 1
        end
      end
      keyed[i] = { id = id, key = count > 0 and sum / count or i, index = i }
    end
    table.sort(keyed, function(a, b)
      if a.key ~= b.key then
        return a.key < b.key
      end
      return a.index < b.index
    end)
    for i, entry in ipairs(keyed) do
      list[i] = entry.id
    end
  end
  for _ = 1, SWEEPS do
    for l = 2, #layers do
      sort_by(layers[l], preds, positions(layers[l - 1]))
    end
    for l = #layers - 1, 1, -1 do
      sort_by(layers[l], succs, positions(layers[l + 1]))
    end
  end
end

---A grid of cells holding either direction bits or literal text.
local Canvas = {}
Canvas.__index = Canvas

local function new_canvas(height)
  local rows = {}
  for r = 1, height do
    rows[r] = {}
  end
  return setmetatable({ rows = rows, spans = {}, highlights = {} }, Canvas)
end

function Canvas:bits(row, col, bits)
  local cell = self.rows[row][col]
  if type(cell) == "string" then
    return
  end
  self.rows[row][col] = bit.bor(cell or 0, bits)
end

function Canvas:text(row, col, text)
  for i, char in ipairs(vim.fn.split(text, "\\zs")) do
    self.rows[row][col + i - 1] = char
  end
end

---Row string plus byte offsets of each column (columns are 1 display cell wide).
function Canvas:render_row(row, width)
  local parts, offsets, byte = {}, {}, 0
  for col = 1, width do
    local cell = self.rows[row][col]
    local char = type(cell) == "string" and cell or (cell and LINE_CHARS[cell]) or " "
    offsets[col] = byte
    table.insert(parts, char)
    byte = byte + #char
  end
  offsets[width + 1] = byte
  return (table.concat(parts):gsub("%s+$", "")), offsets
end

---Draw the graph into a builder.
---@param title string
---@param nodes blastradius.GraphNode[]
---@param edges blastradius.GraphEdge[]
---@return blastradius.Builder
function M.render(title, nodes, edges)
  local b = builder.new()
  b:add({ { title, "BlastTitle" } }, { kind = "graph_title" })
  if #nodes == 0 then
    b:add({ { "Nothing to draw here.", "BlastDim" } })
    return b
  end
  local hidden
  nodes, edges, hidden = limit(nodes, edges)
  if hidden > 0 then
    b:add({ { ("%d more nodes not drawn (graph limited to %d)"):format(hidden, MAX_NODES), "BlastDim" } })
  end
  b:blank()
  local layout = M.layout(nodes, edges)
  -- x position of every node: layers centred on the widest one.
  local widths, max_width = {}, 0
  for l, list in ipairs(layout.layers) do
    local width = 0
    for _, id in ipairs(list) do
      width = width + layout.node[id].width + GAP
    end
    widths[l] = width - GAP
    max_width = math.max(max_width, widths[l])
  end
  for l, list in ipairs(layout.layers) do
    local x = 1 + math.floor((max_width - widths[l]) / 2)
    for _, id in ipairs(list) do
      local n = layout.node[id]
      n.left = x
      n.center = x + math.floor(n.width / 2)
      x = x + n.width + GAP
    end
  end
  local rows_per_layer = 6 -- 3 box rows + 3 routing rows
  local canvas = new_canvas(#layout.layers * rows_per_layer)
  local function top(l)
    return (l - 1) * rows_per_layer + 1
  end
  for l, list in ipairs(layout.layers) do
    local r = top(l)
    for _, id in ipairs(list) do
      local n = layout.node[id]
      if n.dummy then
        for dr = 0, 2 do
          canvas:bits(r + dr, n.center, UP + DOWN)
        end
      else
        local right = n.left + n.width - 1
        canvas:bits(r, n.left, DOWN + RIGHT)
        canvas:bits(r, right, DOWN + LEFT)
        canvas:bits(r + 2, n.left, UP + RIGHT)
        canvas:bits(r + 2, right, UP + LEFT)
        for c = n.left + 1, right - 1 do
          canvas:bits(r, c, LEFT + RIGHT)
          canvas:bits(r + 2, c, LEFT + RIGHT)
        end
        canvas:bits(r + 1, n.left, UP + DOWN)
        canvas:bits(r + 1, right, UP + DOWN)
        canvas:text(r + 1, n.left + 2, n.label)
        local label_end = n.left + 1 + vim.fn.strdisplaywidth(n.label)
        table.insert(canvas.spans, { row = r + 1, from = n.left, to = right, node = n.data, label = { n.left + 2, label_end } })
        table.insert(canvas.spans, { row = r, from = n.left, to = right, node = n.data })
        table.insert(canvas.spans, { row = r + 2, from = n.left, to = right, node = n.data })
      end
    end
  end
  for _, s in ipairs(layout.segments) do
    local from, to = layout.node[s.from], layout.node[s.to]
    local r = top(from.layer + 1)
    local bottom = r + 2
    -- A reversed (cycle-closing) edge leaves near the box's right edge and points back up at
    -- it, so it does not merge with the box's normal outgoing edges.
    local back = s.reversed and s.first and not from.dummy
    local sx = back and (from.left + from.width - 3) or from.center
    canvas:bits(bottom, sx, DOWN)
    if back then
      canvas:text(bottom + 1, sx, "▲")
    else
      canvas:bits(bottom + 1, sx, UP + DOWN)
    end
    local route = bottom + 2
    if sx == to.center then
      canvas:bits(route, sx, UP + DOWN)
    else
      local step = to.center > sx and RIGHT or LEFT
      local opposite = step == RIGHT and LEFT or RIGHT
      canvas:bits(route, sx, UP + step)
      for c = math.min(sx, to.center) + 1, math.max(sx, to.center) - 1 do
        canvas:bits(route, c, LEFT + RIGHT)
      end
      canvas:bits(route, to.center, opposite + DOWN)
    end
    if to.dummy or s.reversed then
      canvas:bits(route + 1, to.center, UP + DOWN)
      if not to.dummy then
        canvas:bits(route + 2, to.center, UP)
      end
    else
      canvas:text(route + 1, to.center, s.kind == "call" and "▼" or "▽")
    end
  end
  for r = 1, #canvas.rows do
    local text, offsets = canvas:render_row(r, max_width)
    local spans = {}
    for _, span in ipairs(canvas.spans) do
      if span.row == r then
        table.insert(spans, { from = offsets[span.from], to = offsets[span.to + 1], node = span.node, label = span.label })
      end
    end
    local row = b:add({ { text } }, #spans > 0 and { kind = "graph", spans = spans } or nil)
    for _, span in ipairs(spans) do
      if span.label then
        local group = GROUP[span.node.status or "unchanged"] or "BlastSymbol"
        local from, to = offsets[span.label[1]], offsets[span.label[2] + 1]
        table.insert(b.highlights, { row = row, col = from, end_col = to, group = group })
      end
    end
  end
  return b
end

---Node under a byte column of a graph line item, if any.
---@param item table|nil
---@param col integer 0-based byte column
---@return blastradius.GraphNode|nil
function M.node_at(item, col)
  if not item or item.kind ~= "graph" then
    return nil
  end
  for _, span in ipairs(item.spans) do
    if col >= span.from and col < span.to then
      return span.node
    end
  end
  return nil
end

return M
