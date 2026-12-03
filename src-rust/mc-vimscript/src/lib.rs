//! mc-vimscript — Vimscript minimal integration for plain Vim (no Neovim)
//!
//! Fallback plugin for users without Neovim.
//! Core commands: open note, run formatter, apply patch file, open quickfix from JSON.

/// Generate the Vimscript plugin content.
pub fn vim_plugin() -> &'static str {
    VIM_PLUGIN_SCRIPT
}

/// Generate the Vimscript autoload content.
pub fn vim_autoload() -> &'static str {
    VIM_AUTOLOAD_SCRIPT
}

const VIM_PLUGIN_SCRIPT: &str = r#"
" MacroCoder IDE — Vim Integration (minimal)
" Place in ~/.vim/plugin/macrocoder.vim
"
" Commands:
"   :MacroCoderPrompt    — Open prompt input
"   :MacroCoderReview    — Review current file with AI
"   :MacroCoderApplyPatch <file>  — Apply a patch file
"   :MacroCoderQuickfix  — Load diagnostics from JSON into quickfix
"   :MacroCoderPatchMethods — Show v157 ranked patch methods
"   :MacroCoderPluginCatalog — Request plugin catalog
"   :MacroCoderDeepLearnEvent — Emit sanitized keybinding outcome analytics
"   :MacroCoderNote      — Open .legacy_external_agent_workflow/voice/ note for current file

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

" Keybindings (leader-based, zero conflict by default)
if !exists('g:macrocoder_no_mappings') || !g:macrocoder_no_mappings
  nnoremap <silent> <leader>mp :MacroCoderPrompt<CR>
  nnoremap <silent> <leader>mr :MacroCoderReview<CR>
  nnoremap <silent> <leader>mq :MacroCoderQuickfix<CR>
  nnoremap <silent> <leader>mn :MacroCoderNote<CR>
endif
"#;

const VIM_AUTOLOAD_SCRIPT: &str = r#"
" MacroCoder IDE — Vim autoload functions
" Place in ~/.vim/autoload/macrocoder.vim

function! macrocoder#prompt()
  let l:input = input('MacroCoder > ')
  if empty(l:input)
    return
  endif
  call macrocoder#send_command('prompt', {'text': l:input})
endfunction

function! macrocoder#review()
  let l:file = expand('%:p')
  call macrocoder#send_command('review', {'file': l:file})
endfunction

function! macrocoder#apply_patch(patch_file)
  if !filereadable(a:patch_file)
    echohl ErrorMsg | echo 'Patch file not found: ' . a:patch_file | echohl None
    return
  endif
  let l:output = system('patch -p1 < ' . shellescape(a:patch_file))
  if v:shell_error
    echohl ErrorMsg | echo 'Patch failed: ' . l:output | echohl None
  else
    echo 'Patch applied successfully'
    edit
  endif
endfunction

function! macrocoder#load_quickfix()
  let l:qf_file = findfile('.legacy_external_agent_workflow/quickfix.json', '.;')
  if empty(l:qf_file)
    echohl WarningMsg | echo 'No .legacy_external_agent_workflow/quickfix.json found' | echohl None
    return
  endif
  let l:items = json_decode(readfile(l:qf_file)->join("\n"))
  if type(l:items) != v:t_list
    echohl ErrorMsg | echo 'Invalid quickfix JSON' | echohl None
    return
  endif
  call setqflist(l:items, 'r')
  copen
  echo 'Loaded ' . len(l:items) . ' items into quickfix'
endfunction

function! macrocoder#open_note()
  let l:dir = g:macrocoder_log_dir
  if !isdirectory(l:dir)
    call mkdir(l:dir, 'p')
  endif
  let l:file = expand('%:t')
  let l:note = l:dir . '/' . l:file . '.md'
  execute 'edit ' . fnameescape(l:note)
endfunction

function! macrocoder#send_command(method, params)
  " Simple HTTP POST to local MacroCoder RPC endpoint
  let l:url = 'http://localhost:' . g:macrocoder_rpc_port . '/' . a:method
  let l:data = json_encode(a:params)
  let l:cmd = 'curl -s -X POST -H "Content-Type: application/json" -d ' . shellescape(l:data) . ' ' . shellescape(l:url)
  let l:response = system(l:cmd)
  if v:shell_error
    echohl ErrorMsg | echo 'MacroCoder RPC error' | echohl None
  else
    try
      let l:result = json_decode(l:response)
      if has_key(l:result, 'message')
        echo l:result.message
      endif
    catch
      echo l:response
    endtry
  endif
endfunction
"#;
