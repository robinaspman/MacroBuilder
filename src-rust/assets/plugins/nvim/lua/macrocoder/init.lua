-- MacroCoder IDE — Neovim Lua Plugin
-- Place in ~/.config/nvim/lua/macrocoder/init.lua
--
-- Commands:
--   :MacroCoderPrompt    — Open AI prompt
--   :MacroCoderApplyPatch <file>  — Apply patch
--   :MacroCoderReview    — Review current file
--   :MacroCoderSendQuickfix  — Send problems to nvim quickfix
--   :MacroCoderReadQuickfix  — Read quickfix back into MacroCoder

local M = {}

M.config = {
  rpc_port = 7890,
  log_dir = ".legacy_external_agent_workflow/voice",
  quickfix_file = ".legacy_external_agent_workflow/quickfix.json",
  sandbox = true,
}

function M.setup(opts)
  M.config = vim.tbl_deep_extend("force", M.config, opts or {})
  M.register_commands()
  M.register_keybindings()
  M.register_autocmds()
end

function M.register_commands()
  vim.api.nvim_create_user_command("MacroCoderPrompt", function()
    M.prompt()
  end, { desc = "Open MacroCoder AI prompt" })

  vim.api.nvim_create_user_command("MacroCoderApplyPatch", function(args)
    M.apply_patch(args.args)
  end, { nargs = 1, desc = "Apply MacroCoder patch file" })

  vim.api.nvim_create_user_command("MacroCoderReview", function()
    M.review()
  end, { desc = "Review current file with AI" })

  vim.api.nvim_create_user_command("MacroCoderSendQuickfix", function()
    M.send_quickfix()
  end, { desc = "Send diagnostics to MacroCoder" })

  vim.api.nvim_create_user_command("MacroCoderReadQuickfix", function()
    M.read_quickfix()
  end, { desc = "Load MacroCoder diagnostics into quickfix" })

  vim.api.nvim_create_user_command("MacroCoderNote", function()
    M.open_note()
  end, { desc = "Open .legacy_external_agent_workflow/voice/ note for current file" })
end

function M.register_keybindings()
  local map = vim.keymap.set
  local opts = { silent = true, desc = "MacroCoder" }
  map("n", "<leader>mp", ":MacroCoderPrompt<CR>", opts)
  map("n", "<leader>mr", ":MacroCoderReview<CR>", opts)
  map("n", "<leader>mq", ":MacroCoderSendQuickfix<CR>", opts)
  map("n", "<leader>mn", ":MacroCoderNote<CR>", opts)
  map("n", "<leader>ml", ":MacroCoderReadQuickfix<CR>", opts)
end

function M.register_autocmds()
  -- AI repair loop: on BufWritePost, notify MacroCoder
  vim.api.nvim_create_autocmd("BufWritePost", {
    callback = function(ev)
      local file = ev.file
      M.rpc_notify("buf_write", { file = file })
    end,
  })

  -- Quickfix interop: on QuickFixCmdPost, sync to MacroCoder
  vim.api.nvim_create_autocmd("QuickFixCmdPost", {
    pattern = "*",
    callback = function()
      M.send_quickfix()
    end,
  })
end

-- ── RPC Layer ──────────────────────────────────────────────

function M.rpc_notify(method, params)
  local url = "http://localhost:" .. M.config.rpc_port .. "/" .. method
  local data = vim.fn.json_encode(params)
  vim.fn.jobstart({
    "curl", "-s", "-X", "POST",
    "-H", "Content-Type: application/json",
    "-d", data,
    url,
  }, { detach = true })
end

function M.rpc_request(method, params, callback)
  local url = "http://localhost:" .. M.config.rpc_port .. "/" .. method
  local data = vim.fn.json_encode(params)
  vim.fn.jobstart({
    "curl", "-s", "-X", "POST",
    "-H", "Content-Type: application/json",
    "-d", data,
    url,
  }, {
    on_stdout = function(_, result)
      if callback and result and result[1] then
        local ok, decoded = pcall(vim.fn.json_decode, result[1])
        if ok then
          callback(decoded)
        end
      end
    end,
  })
end

-- ── Commands ───────────────────────────────────────────────

function M.prompt()
  vim.ui.input({ prompt = "MacroCoder > " }, function(input)
    if input and input ~= "" then
      M.rpc_notify("prompt", { text = input })
      vim.notify("MacroCoder: prompt sent", vim.log.levels.INFO)
    end
  end)
end

function M.apply_patch(patch_file)
  if vim.fn.filereadable(patch_file) == 0 then
    vim.notify("MacroCoder: patch file not found: " .. patch_file, vim.log.levels.ERROR)
    return
  end
  local result = vim.fn.system("patch -p1 < " .. vim.fn.shellescape(patch_file))
  if vim.v.shell_error == 0 then
    vim.notify("MacroCoder: patch applied", vim.log.levels.INFO)
    vim.cmd("edit")
  else
    vim.notify("MacroCoder: patch failed: " .. result, vim.log.levels.ERROR)
  end
end

function M.review()
  local file = vim.api.nvim_buf_get_name(0)
  if file == "" then
    vim.notify("MacroCoder: no file in current buffer", vim.log.levels.WARN)
    return
  end
  M.rpc_notify("review", { file = file })
  vim.notify("MacroCoder: review requested for " .. vim.fn.fnamemodify(file, ":t"), vim.log.levels.INFO)
end

function M.send_quickfix()
  local qf = vim.fn.getqflist()
  if #qf == 0 then
    vim.notify("MacroCoder: quickfix is empty", vim.log.levels.WARN)
    return
  end
  local items = {}
  for _, item in ipairs(qf) do
    table.insert(items, {
      filename = vim.fn.bufname(item.bufnr),
      lnum = item.lnum,
      col = item.col,
      text = item.text,
      type = item.type,
    })
  end
  M.rpc_notify("quickfix", { items = items })
  vim.notify("MacroCoder: sent " .. #items .. " quickfix items", vim.log.levels.INFO)
end

function M.read_quickfix()
  local qf_file = vim.fn.findfile(M.config.quickfix_file, ".;")
  if qf_file == "" then
    vim.notify("MacroCoder: no " .. M.config.quickfix_file .. " found", vim.log.levels.WARN)
    return
  end
  local content = vim.fn.readfile(qf_file)
  local ok, items = pcall(vim.fn.json_decode, table.concat(content, "\n"))
  if not ok or type(items) ~= "table" then
    vim.notify("MacroCoder: invalid quickfix JSON", vim.log.levels.ERROR)
    return
  end
  vim.fn.setqflist(items, "r")
  vim.cmd("copen")
  vim.notify("MacroCoder: loaded " .. #items .. " items into quickfix", vim.log.levels.INFO)
end

function M.open_note()
  local dir = M.config.log_dir
  vim.fn.mkdir(dir, "p")
  local filename = vim.fn.expand("%:t")
  local note = dir .. "/" .. filename .. ".md"
  vim.cmd("edit " .. vim.fn.fnameescape(note))
end

return M
