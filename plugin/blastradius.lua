if vim.g.loaded_blastradius then
  return
end
vim.g.loaded_blastradius = true

vim.api.nvim_create_user_command("Blast", function(cmd)
  require("blastradius").open(cmd.args)
end, {
  nargs = "?",
  desc = "Review branch changes as logical clusters (e.g. :Blast main..feature)",
  complete = function(lead)
    return require("blastradius").complete(lead)
  end,
})

vim.api.nvim_create_user_command("BlastRefresh", function()
  require("blastradius").refresh()
end, { desc = "Re-run the blastradius analysis" })

vim.api.nvim_create_user_command("BlastClose", function()
  require("blastradius").close()
end, { desc = "Close the blastradius review tab" })

vim.api.nvim_create_user_command("BlastInstall", function()
  require("blastradius.install").run()
end, { desc = "Install the blastradius binary matching this plugin (download, or build with cargo)" })
