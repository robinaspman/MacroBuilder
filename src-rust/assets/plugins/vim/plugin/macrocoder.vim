" MacroCoder IDE — Vim Integration (minimal fallback)
" Place in ~/.vim/plugin/macrocoder.vim
"
" For users without Neovim. Core commands only.

if exists('g:loaded_macrocoder')
  finish
endif
let g:loaded_macrocoder = 1

let g:macrocoder_rpc_port = get(g:, 'macrocoder_rpc_port', 7890)
let g:macrocoder_log_dir = get(g:, 'macrocoder_log_dir', '.legacy_external_agent_workflow/voice')

command! -nargs=0 MacroCoderPrompt call macrocoder#prompt()
command! -nargs=0 MacroCoderReview call macrocoder#review()
command! -nargs=1 MacroCoderApplyPatch call macrocoder#apply_patch(<f-args>)
command! -nargs=0 MacroCoderQuickfix call macrocoder#load_quickfix()
command! -nargs=0 MacroCoderNote call macrocoder#open_note()

if !exists('g:macrocoder_no_mappings') || !g:macrocoder_no_mappings
  nnoremap <silent> <leader>mp :MacroCoderPrompt<CR>
  nnoremap <silent> <leader>mr :MacroCoderReview<CR>
  nnoremap <silent> <leader>mq :MacroCoderQuickfix<CR>
  nnoremap <silent> <leader>mn :MacroCoderNote<CR>
endif
