#!/usr/bin/env python3
"""MacroBuilder's Claude Code hook: Claude's own edits (Edit, Write, MultiEdit, NotebookEdit) land in the IDE.

MacroBuilder follows an edit journal (``ai-edits.jsonl``) and opens each edit at its lines, in the agent's
colour, with an undo. AIs that edit through ``macrobuilder vim`` write that journal themselves; Claude Code
edits with its own tools, so before this hook MacroBuilder never saw the AI it hosts most. Now:

* ``pre`` (PreToolUse): the file as it is before Claude's edit is kept aside, keyed by the tool call's id;
* ``post`` (PostToolUse): when the file changed, an undo record is written in MacroBuilder's own format (the
  same folder and ``record.json`` + ``N.before`` files as ``macrobuilder vim``), and one journal line: who
  (``claude`` + the session's first 8 characters), which file, the changed lines (the hunk) and the undo id.
  ``macrobuilder undo ID`` and the IDE's ``Ctrl-\\ u`` take Claude's edit back, refused when the file changed
  since.

Standard library only, no APIPlanner import: it runs on every edit and finishes in milliseconds (run it with
``python3 -I -S``). It never blocks Claude: any problem is skipped silently (exit 0). Paths follow
MacroBuilder's: ``MACROCODER_AI_JOURNAL``, else ``$XDG_STATE_HOME/macrocoder-ide/ai-edits.jsonl`` (the folder
kept its pre-split name, so older IDE builds follow too).
"""

from __future__ import annotations

import json
import os
import sys
import time
from pathlib import Path

# difflib and shutil are imported where they are needed: this runs before and after every edit.

TOOLS = {"Edit", "Write", "MultiEdit", "NotebookEdit"}
# A bigger file is not kept for undo (and not journaled): the pure-Python hash would slow Claude down.
MAX_BYTES = 1_000_000
UNDO_KEPT = 200  # as MacroBuilder keeps them (vimedit.rs UNDO_KEPT)


def journal_path() -> Path:
    if os.environ.get("MACROCODER_AI_JOURNAL"):
        return Path(os.environ["MACROCODER_AI_JOURNAL"])
    base = os.environ.get("XDG_STATE_HOME") or str(Path.home() / ".local" / "state")
    return Path(base) / "macrocoder-ide" / "ai-edits.jsonl"


def undo_dir() -> Path:
    return journal_path().with_name("undo")


def pending_dir() -> Path:
    return journal_path().with_name("claude-pending")


def content_hash(data: bytes) -> str:
    """FNV-1a 64, as MacroBuilder's vimedit.rs content_hash: undo compares it with the file."""
    value = 0xCBF29CE484222325
    for byte in data:
        value ^= byte
        value = (value * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return f"{value:016x}"


def _target(payload: dict) -> Path | None:
    if payload.get("tool_name") not in TOOLS:
        return None
    tool_input = payload.get("tool_input") or {}
    raw = tool_input.get("file_path") or tool_input.get("notebook_path")
    if not isinstance(raw, str) or not raw:
        return None
    path = Path(raw)
    if not path.is_absolute():
        path = Path(payload.get("cwd") or os.getcwd()) / path
    return path


def _key(payload: dict) -> str:
    file_path = (payload.get("tool_input") or {}).get("file_path")
    seed = f"{payload.get('session_id')}:{payload.get('tool_use_id')}:{file_path}"
    return content_hash(seed.encode())


def _private_dir(path: Path) -> None:
    path.mkdir(parents=True, exist_ok=True, mode=0o700)


def pre(payload: dict) -> None:
    path = _target(payload)
    if path is None:
        return
    keep = pending_dir() / _key(payload)
    _private_dir(pending_dir())
    # A failed edit gets no PostToolUse: its snapshot would stay. Those older than a day go.
    cutoff = time.time() - 86400
    for left in pending_dir().iterdir():
        try:
            if left.stat().st_mtime < cutoff:
                left.unlink()
        except OSError:
            continue
    if path.is_file():
        if path.stat().st_size > MAX_BYTES:
            return
        keep.with_suffix(".before").write_bytes(path.read_bytes())
    else:
        keep.with_suffix(".new").write_bytes(b"")


def hunk(before: bytes, after: bytes) -> dict | None:
    """First changed line and how many lines it covered before and covers now (MacroBuilder's Hunk).

    The lines both versions share at the start and at the end are trimmed; what is left is the span the edit
    touched. Linear: difflib's matcher was quadratic on big files of repeated lines (minutes on 1 MB, far past
    the hook's 10 s timeout, so those edits were never journaled and Claude waited on every one)."""
    old = before.decode("utf-8", "replace").splitlines()
    new = after.decode("utf-8", "replace").splitlines()
    shortest = min(len(old), len(new))
    head = 0
    while head < shortest and old[head] == new[head]:
        head += 1
    if head == len(old) == len(new):
        return None
    tail = 0
    while tail < shortest - head and old[-1 - tail] == new[-1 - tail]:
        tail += 1
    return {"start": head + 1, "before": len(old) - head - tail, "after": len(new) - head - tail}


def _summary(payload: dict, created: bool) -> str:
    tool = payload.get("tool_name")
    data = payload.get("tool_input") or {}
    if tool == "Write":
        return "Write (new file)" if created else "Write (whole file)"
    if tool == "MultiEdit":
        return f"MultiEdit: {len(data.get('edits') or [])} replacement(s)"
    if tool == "NotebookEdit":
        return f"NotebookEdit: {data.get('edit_mode') or 'replace'} cell"
    old = str(data.get("old_string") or "").strip().splitlines()
    shown = (old[0][:60] + ("…" if len(old[0]) > 60 or len(old) > 1 else "")) if old else ""
    return f"Edit{' (all)' if data.get('replace_all') else ''}: {shown}"


def _prune(folder: Path) -> None:
    import shutil

    try:
        records = sorted((p.stat().st_mtime, p) for p in folder.iterdir() if p.is_dir())
    except OSError:
        return
    for _, old in records[: max(0, len(records) - UNDO_KEPT)]:
        shutil.rmtree(old, ignore_errors=True)


def post(payload: dict) -> dict | None:
    path = _target(payload)
    if path is None:
        return None
    keep = pending_dir() / _key(payload)
    before_file, new_file = keep.with_suffix(".before"), keep.with_suffix(".new")
    created = new_file.exists()
    if not created and not before_file.exists():
        return None  # no snapshot (the pre hook was off, or the file was too big): nothing to undo to
    try:
        before = b"" if created else before_file.read_bytes()
        if not path.is_file() or path.stat().st_size > MAX_BYTES:
            return None
        after = path.read_bytes()
        if after == before and not created:
            return None
        at = int(time.time())
        undo_id = "c" + content_hash(f"{path}:{time.time_ns()}:{os.getpid()}".encode())[:12]
        record_dir = undo_dir() / undo_id
        _private_dir(undo_dir())
        record_dir.mkdir(mode=0o700)
        (record_dir / "0.before").write_bytes(before)
        files = [{"file": str(path.resolve()), "created": created, "hash_after": content_hash(after)}]
        record = {"id": undo_id, "at": at, "files": files}
        (record_dir / "record.json").write_text(json.dumps(record, indent=1))
        _prune(undo_dir())
        session = str(payload.get("session_id") or "")[:8]
        entry = {
            "at": at,
            "agent": f"claude{':' + session if session else ''}",
            "file": str(path.resolve()),
            "hunk": hunk(before, after),
            "summary": _summary(payload, created),
            "undo": undo_id,
        }
        _private_dir(journal_path().parent)
        with journal_path().open("a", encoding="utf-8") as journal:
            journal.write(json.dumps(entry, ensure_ascii=False) + "\n")
        return entry
    finally:
        before_file.unlink(missing_ok=True)
        new_file.unlink(missing_ok=True)


def main(argv: list[str]) -> int:
    phase = argv[1] if len(argv) > 1 else ""
    try:
        payload = json.load(sys.stdin)
        if phase == "pre":
            pre(payload)
        elif phase == "post":
            post(payload)
    except Exception:  # noqa: BLE001 - a hook must never stop Claude's edit; the journal is a convenience
        return 0
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
