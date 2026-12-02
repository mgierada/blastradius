local install = require("blastradius.install")

local eq = MiniTest.expect.equality
local T = MiniTest.new_set()

T["reads version and repository from Cargo.toml"] = function()
  eq(install.version():match("^%d+%.%d+%.%d+") ~= nil, true)
  eq(install.repository(), "mgierada/blastradius")
end

T["maps platforms to release targets"] = function()
  eq(install.TARGETS.Darwin.arm64, "aarch64-apple-darwin")
  eq(install.TARGETS.Linux.x86_64, "x86_64-unknown-linux-musl")
  eq(install.TARGETS.Linux.aarch64, "aarch64-unknown-linux-musl")
  local target = install.target()
  eq(target ~= nil, true)
end

T["builds release asset urls"] = function()
  local archive, checksum = install.asset_urls("mgierada/blastradius", "0.2.0", "aarch64-apple-darwin")
  eq(archive, "https://github.com/mgierada/blastradius/releases/download/v0.2.0/blastradius-v0.2.0-aarch64-apple-darwin.tar.gz")
  eq(checksum, archive .. ".sha256")
end

T["reads the version of the built binary"] = function()
  local binary = install.plugin_root() .. "/target/release/blast"
  if not vim.uv.fs_stat(binary) then
    MiniTest.skip("release binary not built")
  end
  eq(install.binary_version(binary), install.version())
end

return T
