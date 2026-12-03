" MacroCoder IDE — Vim autoload functions
" Place in ~/.vim/autoload/macrocoder.vim

function! macrocoder#prompt()
  let l:input = input('MacroCoder > ')
  if empty(l:input)
    return
  endif
  call macrocoder#send_command('prompt', {'text': l:input})
  echo 'MacroCoder: prompt sent'
endfunction

function! macrocoder#review()
  let l:file = expand('%:p')
  if empty(l:file)
    echohl WarningMsg | echo 'No file in current buffer' | echohl None
    return
  endif
  call macrocoder#send_command('review', {'file': l:file})
  echo 'MacroCoder: review requested for ' . expand('%:t')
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
    echo 'MacroCoder: patch applied'
    edit
  endif
endfunction

function! macrocoder#load_quickfix()
  let l:qf_file = findfile('.legacy_external_agent_workflow/quickfix.json', '.;')
  if empty(l:qf_file)
    echohl WarningMsg | echo 'No .legacy_external_agent_workflow/quickfix.json found' | echohl None
    return
  endif
  let l:items = json_decode(join(readfile(l:qf_file), "\n"))
  if type(l:items) != v:t_list
    echohl ErrorMsg | echo 'Invalid quickfix JSON' | echohl None
    return
  endif
  call setqflist(l:items, 'r')
  copen
  echo 'MacroCoder: loaded ' . len(l:items) . ' items into quickfix'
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
  let l:url = 'http://localhost:' . g:macrocoder_rpc_port . '/' . a:method
  let l:data = json_encode(a:params)
  let l:cmd = 'curl -s -X POST -H "Content-Type: application/json" -d ' . shellescape(l:data) . ' ' . shellescape(l:url)
  let l:response = system(l:cmd)
  if v:shell_error
    echohl ErrorMsg | echo 'MacroCoder RPC error' | echohl None
  else
    try
      let l:result = json_decode(l:response)
      if type(l:result) == v:t_dict && has_key(l:result, 'message')
        echo l:result.message
      endif
    catch
    endtry
  endif
endfunction
