---Runs the `blast` CLI and decodes its JSON report.
local M = {}

---Directory of this plugin checkout (two levels above lua/blastradius/).
---@return string
local function plugin_root()
  local source = debug.getinfo(1, "S").source:sub(2)
  return vim.fn.fnamemodify(source, ":p:h:h:h")
end

---JSON report layout this plugin understands (the CLI's `schema_version`).
M.SCHEMA_VERSION = 1

---Locate the binary: configured path, then the newest of the downloaded (`bin/blast`) and locally
---built (`target/release/blast`) binaries in this checkout, then PATH. Plugin-local binaries win
---over PATH because unrelated tools are also called `blast`.
---@param cmd string|nil
---@return string|nil
function M.find_binary(cmd)
  if cmd then
    return cmd
  end
  local newest, newest_time = nil, -1
  for _, candidate in ipairs({ plugin_root() .. "/bin/blast", plugin_root() .. "/target/release/blast" }) do
    local stat = vim.uv.fs_stat(candidate)
    if stat and stat.mtime.sec > newest_time then
      newest, newest_time = candidate, stat.mtime.sec
    end
  end
  if newest then
    return newest
  end
  if vim.fn.executable("blast") == 1 then
    return "blast"
  end
  return nil
end

---CLI arguments for an analysis.
---@param binary string
---@param range string e.g. "main..feature" or "main"
---@param repo string
---@param extra string[]
---@return string[]
function M.command(binary, range, repo, extra)
  local cmd = { binary, "analyze", range, "--repo", repo, "--format", "json" }
  return vim.list_extend(cmd, extra or {})
end

---Decode a report, mapping JSON null to nil.
---@param json string
---@return table|nil report, string|nil err
function M.decode(json)
  local ok, report = pcall(vim.json.decode, json, { luanil = { object = true, array = true } })
  if not ok then
    return nil, "invalid JSON from blastradius: " .. tostring(report)
  end
  return report, nil
end

---Run an analysis asynchronously; `callback(err, report, json)` runs on the main loop.
---`json` is the raw output, kept for the graph page (re-encoding would turn `[]` into `{}`).
---@param cmd string[]
---@param callback fun(err: string|nil, report: table|nil, json: string|nil)
function M.run(cmd, callback)
  vim.system(cmd, { text = true }, function(result)
    vim.schedule(function()
      if result.code ~= 0 then
        local message = vim.trim(result.stderr ~= "" and result.stderr or result.stdout or "")
        callback(message ~= "" and message or ("blastradius exited with " .. result.code), nil)
        return
      end
      local report, err = M.decode(result.stdout)
      callback(err, report, result.stdout)
    end)
  end)
end

return M
