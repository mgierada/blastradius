---Nodes and edges to draw for a flow, a symbol's neighbourhood or a cluster.
local M = {}

local MAX_CALLERS = 8

local STATUS_OF_CHANGE = { added = "new", modified = "modified", moved = "moved", deleted = "modified" }

---@param model blastradius.Model
---@param id integer
---@return blastradius.GraphNode
local function symbol_node(model, id)
  local symbol = model:symbol(id)
  return {
    id = "s" .. id,
    label = model:symbol_name(id),
    status = STATUS_OF_CHANGE[symbol.change] or "modified",
    symbol = id,
    path = symbol.path,
    line = model:symbol_line(id),
  }
end

---Collects unique nodes in insertion order.
local function collector()
  local nodes, seen, edges, edge_seen = {}, {}, {}, {}
  return {
    node = function(n)
      if not seen[n.id] then
        seen[n.id] = true
        table.insert(nodes, n)
      end
      return n.id
    end,
    edge = function(from, to, kind)
      local key = from .. ">" .. to
      if from ~= to and not edge_seen[key] then
        edge_seen[key] = true
        table.insert(edges, { from = from, to = to, kind = kind })
      end
    end,
    result = function()
      return nodes, edges
    end,
  }
end

---The call trees of one flow as a graph (shared callees become shared nodes).
---@param model blastradius.Model
---@param flow table report flow
---@return blastradius.GraphNode[], blastradius.GraphEdge[]
function M.flow(model, flow)
  local c = collector()
  local function add(n)
    local id = n.symbol and ("s" .. n.symbol) or (n.path .. ":" .. n.label)
    return c.node({
      id = id,
      label = n.label,
      status = n.status,
      symbol = n.symbol,
      path = n.path,
      line = n.line,
    })
  end
  local function walk(n)
    local id = add(n)
    for _, mentioned in ipairs(n.mentions or {}) do
      c.edge(id, c.node(symbol_node(model, mentioned)), "mention")
    end
    for _, child in ipairs(n.children or {}) do
      c.edge(id, walk(child), "call")
    end
    return id
  end
  for _, entry in ipairs(flow.entries) do
    walk(entry)
  end
  return c.result()
end

---Callers (changed and unchanged) → the symbol → what it uses and mentions.
---@param model blastradius.Model
---@param id integer
---@return blastradius.GraphNode[], blastradius.GraphEdge[]
function M.symbol(model, id)
  local c = collector()
  local center = c.node(symbol_node(model, id))
  for _, edge in ipairs(model.edges_in[id] or {}) do
    if edge.kind ~= "shared" then
      c.edge(c.node(symbol_node(model, edge.from)), center, edge.kind)
    end
  end
  for i, impact in ipairs(model.impact[id] or {}) do
    if i > MAX_CALLERS then
      break
    end
    local caller = c.node({
      id = impact.path .. ":" .. (impact.qualname or "<module>"),
      label = impact.qualname or (vim.fn.fnamemodify(impact.path, ":t") .. " <module>"),
      status = "unchanged",
      path = impact.path,
      line = impact.line,
    })
    c.edge(caller, center, "call")
  end
  for _, edge in ipairs(model.edges_out[id] or {}) do
    if edge.kind ~= "shared" then
      c.edge(center, c.node(symbol_node(model, edge.to)), edge.kind)
    end
  end
  return c.result()
end

---Symbols of a cluster and the links between them.
---@param model blastradius.Model
---@param cluster table
---@return blastradius.GraphNode[], blastradius.GraphEdge[]
function M.cluster(model, cluster)
  local c = collector()
  local inside = {}
  for _, id in ipairs(cluster.symbols) do
    inside[id] = true
    c.node(symbol_node(model, id))
  end
  for _, edge in ipairs(model.report.edges) do
    if inside[edge.from] and inside[edge.to] and edge.kind ~= "shared" then
      c.edge("s" .. edge.from, "s" .. edge.to, edge.kind)
    end
  end
  return c.result()
end

return M
