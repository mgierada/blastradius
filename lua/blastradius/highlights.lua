---Highlight groups, all linked to standard groups so colorschemes apply.
local M = {}

M.groups = {
  BlastTitle = "Title",
  BlastDim = "Comment",
  BlastPath = "Directory",
  BlastCommit = "Constant",
  BlastHunkHeader = "DiffText",
  BlastAdd = "DiffAdd",
  BlastDelete = "DiffDelete",
  BlastAdded = "DiagnosticOk",
  BlastModified = "DiagnosticWarn",
  BlastDeleted = "DiagnosticError",
  BlastMoved = "DiagnosticInfo",
  BlastSymbol = "Function",
  BlastCurrent = "CursorLine",
  BlastViewed = "Comment",
  BlastImpact = "DiagnosticHint",
  BlastDangling = "DiagnosticError",
}

---Highlight group for a change kind.
---@param change string
---@return string
function M.for_change(change)
  return ({
    added = "BlastAdded",
    modified = "BlastModified",
    deleted = "BlastDeleted",
    moved = "BlastMoved",
  })[change] or "BlastDim"
end

function M.setup()
  for group, link in pairs(M.groups) do
    vim.api.nvim_set_hl(0, group, { link = link, default = true })
  end
end

return M
