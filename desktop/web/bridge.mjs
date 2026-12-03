// The bridge (FRust pattern): Rust (mb-ui.wasm) renders every view; this file only loads it, moves DOM events
// to the Tauri commands and puts Rust's HTML on the page. It holds no editing logic and writes no code: a draft
// leaves this page only as a suggestion, which agents agree to or not.
const invoke = window.__TAURI__?.core?.invoke;
const view = document.getElementById('view');
const side = document.getElementById('side');
const status = document.getElementById('status');
let rust = null;
let open = null; // { path, text, new_file }

async function loadRust() {
  const response = await fetch(new URL('./mb-ui.wasm', import.meta.url));
  if (!response.ok) throw new Error('mb-ui.wasm: HTTP ' + response.status);
  const { instance } = await WebAssembly.instantiate(await response.arrayBuffer(), {});
  rust = instance.exports;
}

function call(request) {
  const bytes = new TextEncoder().encode(JSON.stringify(request));
  const start = rust.mb_alloc(bytes.length);
  new Uint8Array(rust.memory.buffer, start, bytes.length).set(bytes);
  const len = rust.mb_dispatch(start, bytes.length);
  rust.mb_free(start, bytes.length);
  const reply = new Uint8Array(rust.memory.buffer, rust.mb_reply(), len);
  return JSON.parse(new TextDecoder().decode(reply));
}

const say = text => { status.textContent = text; };

async function refreshList() {
  try {
    side.innerHTML = call({ type: 'list', items: await invoke('suggestions') }).html;
  } catch (error) {
    side.innerHTML = '';
    say(String(error));
  }
}

async function openFile(path) {
  try {
    open = await invoke('open_file', { path });
    view.innerHTML = call({ type: 'editor', path: open.path, original: open.text, draft: open.text,
      new_file: open.new_file }).html;
    say(open.new_file ? 'New file: write it, then suggest it.' : 'Edit the draft, then suggest it.');
  } catch (error) {
    say(String(error));
  }
}

let pending = 0;
view.addEventListener('input', event => {
  if (event.target.id !== 'draft' || !open) return;
  clearTimeout(pending);
  pending = setTimeout(() => {
    const out = call({ type: 'diff', original: open.text, draft: event.target.value });
    document.getElementById('diff').innerHTML = out.html;
    document.getElementById('post').disabled = !out.changed;
  }, 120);
});

view.addEventListener('keydown', event => {
  if (event.target.id === 'draft' && event.key === 'Tab') {
    event.preventDefault();
    event.target.setRangeText('    ', event.target.selectionStart, event.target.selectionEnd, 'end');
    event.target.dispatchEvent(new Event('input', { bubbles: true }));
  }
});

view.addEventListener('click', async event => {
  if (event.target.id !== 'post' || !open) return;
  event.target.disabled = true;
  const attach = document.getElementById('attach').value.split(',').map(s => s.trim()).filter(Boolean);
  try {
    const posted = await invoke('suggest', { path: open.path, draft: document.getElementById('draft').value,
      newFile: open.new_file, why: document.getElementById('why').value, attach });
    say(posted.trim() + ' · waiting for an agent');
    await refreshList();
  } catch (error) {
    event.target.disabled = false;
    say(String(error));
  }
});

view.addEventListener('click', async event => {
  if (event.target.id !== 'ask' || !open) return;
  const text = document.getElementById('ask-text').value.trim();
  if (!text) return say('Say what an agent should do.');
  const attach = document.getElementById('attach').value.split(',').map(s => s.trim()).filter(Boolean);
  try {
    const posted = await invoke('suggest_prompt', { place: open.path, text, attach });
    document.getElementById('ask-text').value = '';
    say(posted.trim() + ' · an agent will pick it up');
    await refreshList();
  } catch (error) {
    say(String(error));
  }
});

async function showDetail(id) {
  view.innerHTML = call({ type: 'detail', item: await invoke('suggestion', { id }) }).html;
  open = null;
}

// A stale edit, drafted again: the editor opens on the current file with the old draft merged in (conflict
// markers where it clashed); the person resolves them and suggests anew.
view.addEventListener('click', async event => {
  if (event.target.id !== 'redraft') return;
  try {
    const again = await invoke('redraft', { id: event.target.dataset.id });
    open = { path: again.path, text: again.current, new_file: false };
    view.innerHTML = call({ type: 'editor', path: again.path, original: again.current, draft: again.draft,
      new_file: false }).html;
    document.getElementById('why').value = 'redraft of ' + again.id;
    say(again.conflicts
      ? `Resolve the ${again.conflicts} marked place(s) (<<<<<<< … >>>>>>>), then suggest it again.`
      : 'It merges cleanly now: check the draft and suggest it again.');
  } catch (error) {
    say(String(error));
  }
});

view.addEventListener('click', async event => {
  if (event.target.id !== 'comment') return;
  const id = event.target.dataset.id;
  const text = document.getElementById('comment-text').value.trim();
  const raw = document.getElementById('comment-line').value.trim();
  if (!text) return say('Write the comment first.');
  try {
    await invoke('comment', { id, text, line: raw ? Number(raw) : null });
    await showDetail(id);
    say('Comment added: the agents read it.');
  } catch (error) {
    say(String(error));
  }
});

side.addEventListener('click', async event => {
  const row = event.target.closest('li[data-id]');
  if (!row) return;
  try {
    await showDetail(row.dataset.id);
  } catch (error) {
    say(String(error));
  }
});

document.getElementById('open').addEventListener('click', () => {
  const path = document.getElementById('open-path').value.trim();
  if (path) openFile(path);
});
document.getElementById('open-path').addEventListener('keydown', event => {
  if (event.key === 'Enter') document.getElementById('open').click();
});
document.getElementById('show-list').addEventListener('click', refreshList);

// The way back: what the agents changed, notes on it, sent as one batch.
async function showReview() {
  try {
    const data = await invoke('agent_edits');
    view.innerHTML = call({ type: 'edits', items: data.items, notes: data.notes }).html;
    open = null;
  } catch (error) {
    say(String(error));
  }
}

async function showAgentEdit(undo) {
  view.innerHTML = call({ type: 'edit', record: await invoke('agent_edit', { undo }) }).html;
  open = null;
}

document.getElementById('show-review').addEventListener('click', showReview);

view.addEventListener('click', async event => {
  const row = event.target.closest('li[data-undo]');
  try {
    if (row) return await showAgentEdit(row.dataset.undo);
    if (event.target.id === 'add-note') {
      const text = document.getElementById('note-text').value.trim();
      const raw = document.getElementById('note-line').value.trim();
      if (!text) return say('Write the note first.');
      await invoke('review_note', { undo: event.target.dataset.undo, text, line: raw ? Number(raw) : null });
      await showAgentEdit(event.target.dataset.undo);
      say('Note added. Send all notes from "Review agents\' edits" when you are done.');
    } else if (event.target.id === 'send-notes') {
      const sent = await invoke('review_send');
      say(sent.trim());
      await showReview();
      await refreshList();
    }
  } catch (error) {
    say(String(error));
  }
});

(async () => {
  if (!invoke) {
    say('Run this page inside MacroBuilder desktop (Tauri).');
    return;
  }
  await loadRust();
  const info = await invoke('project_info');
  document.getElementById('project').textContent = info.root;
  await refreshList();
  setInterval(refreshList, 5000);
})().catch(error => say(String(error)));
