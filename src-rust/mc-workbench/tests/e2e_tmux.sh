#!/usr/bin/env bash
# MacroCoder-IDE end to end, as a person uses it: the real TUI in a real terminal (tmux), keys typed,
# the screen read back. Usage: tests/e2e_tmux.sh [path/to/macrocoder-ide]   (needs tmux and vim)
set -euo pipefail

BIN="$(realpath "${1:-$(dirname "$0")/../../target/debug/macrocoder-ide}")"
command -v tmux >/dev/null || { echo "skip: tmux isn't installed"; exit 0; }
WORK="$(mktemp -d)"
SESSION="mc-e2e-$$"
export MACROCODER_AI_JOURNAL="$WORK/journal.jsonl"
trap 'tmux kill-session -t "$SESSION" 2>/dev/null || true; rm -rf "$WORK"' EXIT
printf 'fn greet() {\n    println!("hi");\n}\n' > "$WORK/app.rs"

screen() { tmux capture-pane -p -t "$SESSION"; }
fail() { echo "FAIL: $1"; echo "----- screen -----"; screen; exit 1; }
wait_for() { # wait_for TEXT WHAT
  for _ in $(seq 1 60); do screen | grep -qF -- "$1" && return 0; sleep 0.1; done
  fail "$2 (no \"$1\" on screen)"
}
pass() { echo "ok: $1"; }

cd "$WORK"
tmux new-session -d -s "$SESSION" -x 160 -y 45 \
  "MACROCODER_AI_JOURNAL='$MACROCODER_AI_JOURNAL' '$BIN' --host shell app.rs; echo MIDE_EXITED=\$?; sleep 30"

wait_for "1 Shell" "the shell is hosted at start (--host shell)"
wait_for "IDE hosted" "the title bar counts the hosted IDE"
pass "started with a shell hosted inside"

tmux send-keys -t "$SESSION" "echo E2E_\$((40+2))" Enter
wait_for "E2E_42" "typed keys reach the hosted shell and its output shows"
pass "keys go to the hosted program, its screen is drawn"

tmux send-keys -t "$SESSION" 'C-\' n
wait_for "NORMAL" "Ctrl-\\ n gives the keyboard back to the editor"
pass "Ctrl-\\ n: back in MacroCoder-IDE"

# An AI edits with vim from outside; the IDE follows it (journal) and shows the new code.
"$BIN" vim "$WORK/app.rs" --agent e2e-agent --normal '2Gci"hello from vim<Esc>' --brief >/dev/null
wait_for "hello from vim" "an AI's vim edit appears in the open file"
pass "an AI's vim edit shows up live"

tmux send-keys -t "$SESSION" 'C-\'
wait_for "1 Shell" "Ctrl-\\ brings the hosts back"
tmux send-keys -t "$SESSION" 'C-\' t
# While a hosted program has the keyboard, Ctrl-P is the program's: the palette is Ctrl-\\ p.
tmux send-keys -t "$SESSION" 'C-\' p
tmux send-keys -t "$SESSION" "Host: Vim"
sleep 0.3
tmux send-keys -t "$SESSION" Enter
wait_for "Vim · app.rs" "the palette hosts Vim on the open file"
wait_for "hello from vim" "hosted Vim shows the file the AI edited"
[ "$(screen | grep -c '╭\|┏')" -ge 1 ] || fail "panes are framed"
pass "two IDEs hosted and tiled (shell + Vim on the same file)"

tmux send-keys -t "$SESSION" ':q!' Enter
wait_for "exited 0" "Vim's pane says it exited"
tmux send-keys -t "$SESSION" 'C-\' q
wait_for "MIDE_EXITED=0" "Ctrl-\\ q quits MacroCoder-IDE cleanly"
sleep 0.5
if pgrep -f -- "$WORK" | grep -v "^$$\$" | xargs -r ps -o pid=,cmd= -p 2>/dev/null | grep -v -e tmux -e "sleep 30" -e e2e_tmux | grep -q .; then
  fail "processes started inside are still running"
fi
pass "quit closed everything hosted"
echo "e2e: all passed"
