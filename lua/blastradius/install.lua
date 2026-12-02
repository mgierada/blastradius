---Installs the `blast` binary matching this plugin: the prebuilt release asset for this platform
---(checksum verified), or a local `cargo build` when no asset fits or the download fails.
---
---Used as the lazy.nvim build step (`build = function() require("blastradius.install").run() end`) and
---by `:BlastInstall`.
local M = {}

---Rust target triples of the published binaries, by `uname` system and machine.
M.TARGETS = {
  Darwin = { arm64 = "aarch64-apple-darwin", x86_64 = "x86_64-apple-darwin" },
  Linux = {
    aarch64 = "aarch64-unknown-linux-musl",
    arm64 = "aarch64-unknown-linux-musl",
    x86_64 = "x86_64-unknown-linux-musl",
  },
}

---Directory of this plugin checkout.
---@return string
function M.plugin_root()
  local source = debug.getinfo(1, "S").source:sub(2)
  return vim.fn.fnamemodify(source, ":p:h:h:h")
end

---Where the downloaded binary lives.
---@return string
function M.binary_path()
  return M.plugin_root() .. "/bin/blast"
end

---A `key = "value"` field of the [package] table in the plugin's Cargo.toml.
---@param key string
---@return string|nil
local function cargo_field(key)
  local file = io.open(M.plugin_root() .. "/Cargo.toml", "r")
  if not file then
    return nil
  end
  local text = file:read("*a")
  file:close()
  return text:match("\n" .. key .. '%s*=%s*"([^"]+)"')
end

---Version of this plugin checkout (shared with the crate: one version for both).
---@return string|nil
function M.version()
  return cargo_field("version")
end

---GitHub `owner/repo` the releases are published under.
---@return string|nil
function M.repository()
  local url = cargo_field("repository")
  return url and url:match("github%.com/([^/]+/[^/]+)$")
end

---Target triple of this machine, or nil with the reason.
---@return string|nil target, string|nil err
function M.target()
  local uname = vim.uv.os_uname()
  local by_machine = M.TARGETS[uname.sysname]
  local target = by_machine and by_machine[uname.machine]
  if not target then
    return nil, ("no prebuilt binary for %s %s"):format(uname.sysname, uname.machine)
  end
  return target, nil
end

---Release asset URLs for a version and target.
---@param repository string
---@param version string
---@param target string
---@return string archive, string checksum
function M.asset_urls(repository, version, target)
  local name = ("blastradius-v%s-%s.tar.gz"):format(version, target)
  local base = ("https://github.com/%s/releases/download/v%s/"):format(repository, version)
  return base .. name, base .. name .. ".sha256"
end

---@param cmd string[]
---@param cwd string|nil
---@return boolean ok, string output
local function run(cmd, cwd)
  local ok, result = pcall(function()
    return vim.system(cmd, { text = true, cwd = cwd }):wait()
  end)
  if not ok then
    return false, tostring(result)
  end
  return result.code == 0, vim.trim((result.stdout or "") .. (result.stderr or ""))
end

---SHA-256 of a file with whichever tool the system has.
---@param path string
---@return string|nil
local function sha256(path)
  for _, cmd in ipairs({ { "sha256sum", path }, { "shasum", "-a", "256", path } }) do
    if vim.fn.executable(cmd[1]) == 1 then
      local ok, output = run(cmd)
      if ok then
        return output:match("^(%x+)")
      end
    end
  end
  return nil
end

---Version reported by a binary (`blast --version` prints `blast X.Y.Z`).
---@param binary string
---@return string|nil
function M.binary_version(binary)
  local ok, output = run({ binary, "--version" })
  return ok and output:match("^blast%s+(%S+)") or nil
end

---Download, verify and unpack the release binary.
---@return boolean ok, string message
function M.download()
  local version, repository = M.version(), M.repository()
  if not version or not repository then
    return false, "cannot read version/repository from Cargo.toml"
  end
  local target, err = M.target()
  if not target then
    return false, err
  end
  for _, tool in ipairs({ "curl", "tar" }) do
    if vim.fn.executable(tool) ~= 1 then
      return false, tool .. " is not installed"
    end
  end
  local archive_url, checksum_url = M.asset_urls(repository, version, target)
  local dir = vim.fn.tempname()
  vim.fn.mkdir(dir, "p")
  local archive = dir .. "/blast.tar.gz"
  local ok, output = run({ "curl", "-fsSL", "-o", archive, archive_url })
  if not ok then
    return false, "download failed (" .. archive_url .. "): " .. output
  end
  local fetched, checksum = run({ "curl", "-fsSL", checksum_url })
  local expected = fetched and checksum:match("^(%x+)")
  local actual = sha256(archive)
  if not expected or not actual or expected:lower() ~= actual:lower() then
    return false, "checksum mismatch for " .. archive_url
  end
  local bin = vim.fn.fnamemodify(M.binary_path(), ":h")
  vim.fn.mkdir(bin, "p")
  ok, output = run({ "tar", "-xzf", archive, "-C", bin })
  vim.fn.delete(dir, "rf")
  if not ok then
    return false, "unpacking failed: " .. output
  end
  local installed = M.binary_version(M.binary_path())
  if installed ~= version then
    return false, ("installed binary reports %s, expected %s"):format(tostring(installed), version)
  end
  return true, ("installed blastradius %s (%s)"):format(version, target)
end

---Build from source with cargo (plugin checkout as the crate).
---@return boolean ok, string message
function M.build()
  if vim.fn.executable("cargo") ~= 1 then
    return false, "cargo is not installed"
  end
  local ok, output = run({ "cargo", "build", "--release", "--locked" }, M.plugin_root())
  if not ok then
    return false, "cargo build failed: " .. output:sub(-500)
  end
  return true, "built blastradius from source"
end

---Install the binary: download the release asset, falling back to building from source.
---@return boolean ok, string message
function M.run()
  local ok, message = M.download()
  if not ok then
    local reason = message
    ok, message = M.build()
    if not ok then
      message = ("could not install blastradius: %s; %s"):format(reason, message)
    else
      message = message .. " (download: " .. reason .. ")"
    end
  end
  vim.notify("blastradius: " .. message, ok and vim.log.levels.INFO or vim.log.levels.ERROR)
  return ok, message
end

return M
