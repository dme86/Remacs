-- LSP navigation keymaps. Language-specific server/installer policy is
-- centralized in plugins/mason.lua (loaded as vimacs.mason by the Rust host).

local M = {
  keys = {
    ["gd"] = "definition",
    ["K"] = "hover",
    ["gr"] = "references",
    ["gi"] = "implementation",
    ["gD"] = "peek",
    ["<leader> c r"] = "rename",
    ["<leader> c a"] = "actions",
  },
}

function M.server_for(extension)
  return require("vimacs.mason").server_for(extension)
end

function M.binding(keys)
  return M.keys[keys]
end

for _, action in ipairs({ "definition", "hover", "references", "implementation", "peek", "rename", "actions" }) do
  vimacs.commands.add("lsp-" .. action, function()
    vimacs.core("lsp", { action = action })
  end)
end
for keys, action in pairs(M.keys) do
  -- Multi-key normal-mode sequences use the public, space-separated notation.
  local sequence = keys:gsub("^g(.)$", "g %1")
  vimacs.keymap.set("normal", sequence, "lsp-" .. action)
end

return M
