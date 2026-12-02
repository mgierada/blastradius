---`:checkhealth lens`
local M = {}

function M.check()
  local health = vim.health
  local config = require("lens.config")
  local install = require("lens.install")
  local runner = require("lens.runner")

  health.start("lens")
  if vim.fn.has("nvim-0.10") == 1 then
    health.ok("Neovim " .. tostring(vim.version()))
  else
    health.error("Neovim 0.10+ is required")
  end
  if vim.fn.executable("git") == 1 then
    health.ok("git found")
  else
    health.error("git is not installed")
  end

  local expected = install.version()
  local binary = runner.find_binary(config.options.cmd)
  if not binary then
    health.error("lens binary not found", { "Run :LensInstall", "or set `cmd` in setup()" })
  else
    local actual = install.binary_version(binary)
    if actual == expected then
      health.ok(("binary %s (%s)"):format(binary, actual))
    else
      health.warn(
        ("binary %s reports %s, plugin is %s"):format(binary, tostring(actual), tostring(expected)),
        { "Run :LensInstall to install the matching version" }
      )
    end
  end

  local target, err = install.target()
  if target then
    health.ok("prebuilt binaries available for " .. target)
  else
    health.info(err .. "; :LensInstall builds from source (needs cargo)")
  end
  for _, tool in ipairs({ "curl", "tar" }) do
    if vim.fn.executable(tool) ~= 1 then
      health.warn(tool .. " not found: :LensInstall cannot download binaries")
    end
  end
  if vim.fn.exists(":DiffviewOpen") == 2 then
    health.ok("diffview.nvim found (used for side-by-side diffs)")
  else
    health.info("diffview.nvim not found: built-in side-by-side diff is used")
  end
end

return M
