" MacroCoder IDE — Neovim plugin entry point
" Place in ~/.config/nvim/plugin/macrocoder.lua
"
" Auto-setup with defaults. Override with:
"   require('macrocoder').setup({ rpc_port = 8080 })

if vim.g.loaded_macrocoder then
  return
end
vim.g.loaded_macrocoder = true

require('macrocoder').setup()
