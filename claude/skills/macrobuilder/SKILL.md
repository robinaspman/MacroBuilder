---
name: macrobuilder
description: MacroBuilder, the IDE built for Claude (/macrobuilder). Use when the user types /macrobuilder, asks to open or work in MacroBuilder (formerly MacroCoder-IDE), wants Claude's edits shown live or undone in the IDE, or needs one change across several files to land all or none.
---

# MacroBuilder: working as Claude inside the IDE

MacroBuilder (`modules/macrobuilder`) is APIPlanner's IDE, built for Claude. MacroCoder (`modules/macrocoder`) is
the orchestrator; it schedules lanes and merges, and MacroBuilder is where the code is written and watched.

## 1. Make sure it follows your edits

    api-p ide claude status           # are MacroBuilder's Claude Code hooks on here?
    api-p ide claude install          # this project's .claude/settings.json (--scope user: every session)

With the hooks on, keep using your own Edit/Write/MultiEdit/NotebookEdit tools. Each edit is journaled: the person
sees it open at its lines, marked with your session (`claude:<first 8 of the session id>`), and can undo it.

## Which way is faster (measured 2026-12-03)

A tool call is a model turn (median: Edit 6.3 s, Read 2.2 s, Bash 5.2 s); Vim itself takes 0.05–0.3 s.

| Job | Use | Why |
|---|---|---|
| One edit at one known place | your Edit tool | same speed, clearer diff, already journaled |
| The same change in several files (rename, import, header) | one `macrobuilder vim --batch` / `bb vim` | 1 call instead of N reads + N edits: 10 files ≈ 5.5 s vs ≈ 85 s |
| An edit that will be needed again, by you or another AI | a Build Bundle, `cl bb-NAME --run --set …` | no read, same result for every AI |

Don't reach for vim or a bundle for a one-off single edit: that is only fancier, not faster.

## 2. When to use vim instead (or its MCP tools)

- **One change across several files that must land together** (a rename, an API change):
  `macrobuilder vim --batch -` with `[{file, expect, steps}, …]`, or the `mb_vim_batch` MCP tool. All files or none,
  one undo id.
- **An edit that must keep the tests green:** `macrobuilder vim FILE --expect HASH … --check "CMD"`: undone by
  itself when CMD fails, and the answer says why.
- **Looking before editing a big file:** `macrobuilder view FILE --line N` / `--find TEXT` / `macrobuilder outline
  FILE` (or `mb_view`): numbered lines and the hash for `--expect`.

`macrobuilder ai-guide` prints the whole vim reference.

## 3. Looking at and taking back edits

These work with or without the Rust build (same journal, same undo records, same file locks):

    api-p ide claude history [FILE] [claude:SESSION8] [--limit N]   # latest AI edits, ↺ = still undoable
    api-p ide claude show ID                    # the diff from before that edit to the file now
    api-p ide claude undo ID                    # refused (nothing changed) when the file changed since
    api-p ide claude rollback claude:SESSION8 [--dry-run]   # a whole session's edits, newest first;
                                                # stops at the first one someone built on

`macrobuilder history` / `macrobuilder undo ID` / the `mb_undo` MCP tool do the same once src-rust is built.
Undo your own mistake this way rather than editing it back by hand: the person sees one edit and its undo, not two
edits. Only Edit/Write/MultiEdit/NotebookEdit are journaled: a change you make through Bash (sed, a script) has no
undo here, so prefer the edit tools for code the person may want to take back.

## 4. Build Bundles: vim edits and CLILinker commands, for you and any other AI

A Build Bundle is a named list of steps: MacroBuilder vim edits (real Vim, headless) and CLILinker commands, with
`{param}` slots, run in order, all or none (a failing step undoes the run's earlier edits). Each edit is in the
journal like yours, with an undo. No Rust build needed.

    api-p ide bundle vim FILE --steps '[{"ex":"%s/old/new/g"}]' [--expect HASH] [--check "pytest -q t.py"] [--dry-run]
    api-p ide bundle save bundle.json      # {"name","title","params":{"file":null},"steps":[{"edit":{"file":"{file}",
                                           #   "steps":[…]}} | {"cl":"REF"} | {"check":"CMD"}]}
    api-p ide bundle run NAME --set file=src/x.py [--dry-run]
    api-p ide bundle link NAME             # → the CLILinker command bb-NAME: cl bb-NAME --run --set file=…
    api-p ide bundle from-cl REF NAME      # a CLILinker command as a bundle step
    api-p ide bundle list | show NAME | rm NAME

Over MCP (agents without a shell): `build_bundle` (list · show · run, edits only inside the approved code
folders); `mb_view` / `mb_vim_edit` / `mb_vim_batch` / `mb_undo` work without the Rust build too.

Make a bundle when the same edit will be needed again (a version bump, a rename pattern, a header): then any AI
(Codex, OpenCode, Kilo) runs it with `cl bb-NAME --run --set …` and gets the same result.

## 5. MacroBuilder as an add-on: attach or import, work, export

MacroBuilder is an overlay on a project, not a place the code lives. What it holds gets one code per folder, file,
code structure and group, which is both its CLI address and its Vim keys. Taking it away removes the codes and
bindings and never touches the code.

    mb attach [DIR]                    # the whole project (its v-cli build) · mb detach: MacroBuilder off it
    mb import PATH | FOLDER | PATH::Class.method …   # only what this task needs (several people side by side)
    mb overlay                         # what is held, by whom
    mb at CODE | PATH::Name | FILE:LINE # where it is, what's in it, open suggestions
    mb keys                            # Vim: <leader>m CODE <Enter> jumps there · mb cl: cl mb --run --set at=CODE
    mb suggest edit REF --steps JSON|- | --from NEW_COPY --why "…"   # nothing is edited by hand
    mb suggest file NEW_PATH --from SOURCE --why "…"   # a whole new code file; --attach FILE on any suggestion
    mb suggest show ID · agree ID --note "…" · nay ID --note "why not"   # agree/nay: agents only (the rule)
    mb suggest next                       # review queue: oldest open one whole, and whether it applies
                                          # (clean · merges onto a changed file · conflicts → stale on agree)
    mb suggest agree ID --hunks 1,3       # keep only some hunks (show numbers them); the rest are rejected
    mb suggest comment ID "…" [--line N]  # talk it over with the person; read their comments before deciding
    mb suggest wait [--timeout S]         # block until a person posts one (run it in the background), then review it
    mb suggest try ID --check "CMD" [--scope D,D]   # before agreeing: apply it in a throwaway sparse worktree
                                          # (~1-5 s), run the check there; the project is never touched. The scope
                                          # is the check's dependencies (APIPlanner backend tests: backend,
                                          # modules/macrobuilder; PYTHONPATH=backend/src to test the worktree's code)
    mb suggest agree ID --check "CMD" [--scope …]   # try, then agree only if it passes (fails: stays open, output kept)
    mb suggest prompt|edit|file … --for codex     # for one agent; next|wait --as claude: only yours or anyone's
    mb review show UNDO                   # one agent edit's diff and the notes on it
    mb suggest redraft ID [--out F]       # a stale edit merged onto the file as it is now, conflict markers where it
                                          # clashes (show prints them): resolve, post anew; markers left are refused
    mb speed                              # SpeedMeistro's view: every mb command timed by phase (startup, map,
                                          # vim, diff, pack, merge, worktree, check) against its budget
    mb review edits · note UNDO "…" [--line N] · send · resolve NOTE   # notes on agents' edits, sent as ONE batch:
                                          # revise in one pass, then resolve each note you answered
    mb export REF… | --all             # let go; says what was edited while held, with undo ids

Engine work this way (2026-12-03): import 3 structures of a 10k-line file (0.4 s), view with `macrobuilder view
FILE --line N`, post the change as a suggestion (bottom-up vim steps, so line numbers hold), review the diff,
agree (0.8 s, hash-checked, undoable), export.

`bb` / `buildb` are Build Bundles: `buildb NAME --set K=V` runs a bundle; a `{"bb": "OTHER"}` step runs another
bundle as a layer (`bb layers NAME` shows the tree); a failure in any layer undoes every layer's edits.

## 6. Version control, conflicts, find and replace (Rust, `mb` or `macrobuilder`)

    mb git status | diff [FILE] [--staged] | stage FILE… | unstage FILE… | commit -m "…" | log [FILE] [-n N]
    mb git blame FILE LINE | branch [NAME] | switch NAME | stash list|push [-m …]|pop
    mb git conflicts FILE              # each block: ours / theirs, numbered
    mb git resolve FILE ours|theirs|both [--index N]   # through vim: journaled, undoable
    mb find TEXT [--in "*.rs"] [--case]                # the project's files (git grep: ignored ones skipped)
    mb replace FROM TO [--in GLOB] [--dry-run]          # every file in one vim batch, one undo id

    mb refs|def FILE LINE COL · mb calls FILE LINE COL [--in|--out]   # through the project's language server
    mb rename FILE LINE COL NEW_NAME [--dry-run]       # every real use (not comments), all files, one undo
    mb format FILE · mb actions FILE LINE [COL] · mb action FILE LINE COL N   # quick fixes, refactors: one undo

JSON answers, 0.04–0.1 s each (find over 63k files: 2.3 s). `refs/def/calls`: the first question in a project
starts a keeper that indexes once (a big Rust workspace: ~2 min; "still indexing, ask again" past --timeout),
later ones answer from it; it stops after 20 idle minutes. No push, reset, clean or force exists here.

## 7. Opening the IDE

    api-p ide launch macrobuilder --host claude-code --project DIR    # the IDE with Claude Code hosted inside
    modules/macrobuilder/macrobuilder                                 # directly (builds src-rust the first time)

Don't start a build of `src-rust` unasked: say it isn't built and give the command.
