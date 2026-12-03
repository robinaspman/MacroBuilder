"""Build MacroBuilder desktop: the Rust UI to WebAssembly (web/mb-ui.wasm), then the Tauri shell.

    python3 modules/macrobuilder/desktop/scripts/build.py [--ui-only] [--release]

Both crates are their own small workspaces with one shared target folder outside the repository
(~/.cache/mb-desktop-target), so neither the IDE workspace nor the engine rebuilds because of them.

Each cargo build draws a green bar in Claude Code's status line (the engine builds' ``build_bar``): cargo's own
done/total once it counts, before that the crates the last build of the same part compiled. Without APIPlanner's
backend beside it the build runs as before, with no bar.
"""

from __future__ import annotations

import contextlib
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

desk = Path(__file__).resolve().parents[1]
# The bar comes from APIPlanner's backend, which needs its own Python (3.14): run under it when it is there.
venv = desk.parents[2] / "backend" / ".venv" / "bin" / "python"
if venv.is_file() and Path(sys.executable).resolve() != venv.resolve() and not os.environ.get("MB_BUILD_REEXEC"):
    os.environ["MB_BUILD_REEXEC"] = "1"
    os.execv(str(venv), [str(venv), __file__, *sys.argv[1:]])
target = Path(os.environ.get("MB_DESKTOP_TARGET", Path.home() / ".cache" / "mb-desktop-target"))
triple = "wasm32-unknown-unknown"
totals_file = target / "bar-totals.json"


def _bar(part: str, total: int):
    """A build bar named for the part, or None (no backend, or a bar that can't be set up)."""
    sys.path.insert(0, str(desk.parents[2] / "backend" / "src"))
    try:
        from apiplanner_api import build_bar

        expect = {"total": total, "heavy": {}, "source": "last desktop build" if total else "first build"}
        return build_bar.BuildBar(f"macrobuilder-{part}", expect)
    except Exception:  # noqa: BLE001 - a bar never stops a build
        return None


def _safe(call, *args) -> bool:
    """A bar call that never stops the build: False (and the bar is dropped) when it fails."""
    try:
        call(*args)
        return True
    except Exception:  # noqa: BLE001
        return False


def cargo(folder: Path, part: str, *args: str) -> None:
    totals: dict[str, int] = {}
    with contextlib.suppress(OSError, ValueError):
        totals = json.loads(totals_file.read_text())
    bar = _bar(part, int(totals.get(part, 0)))
    env = {**os.environ, "CARGO_TERM_PROGRESS_WHEN": "always", "CARGO_TERM_PROGRESS_WIDTH": "100"}
    proc = subprocess.Popen(
        ["cargo", *args, "--target-dir", str(target)],
        cwd=folder, env=env, stderr=subprocess.PIPE, text=True, errors="replace",
    )
    assert proc.stderr is not None
    piece = ""
    while chunk := proc.stderr.read(1):
        if chunk not in "\r\n":
            piece += chunk
            continue
        if bar is not None and not (_safe(bar.progress, piece) and _safe(bar.line, piece)):
            bar = None
        if chunk == "\n" and "Building [" not in piece:
            print(piece, file=sys.stderr)  # cargo's own lines, without its progress redraws
        piece = ""
    code = proc.wait()
    if bar is not None and _safe(bar.close, code):
        if code == 0 and bar.bar.total:
            totals[part] = bar.bar.total
            with contextlib.suppress(OSError):
                totals_file.parent.mkdir(parents=True, exist_ok=True)
                totals_file.write_text(json.dumps(totals))
    if code != 0:
        raise SystemExit(f"cargo {' '.join(args)} failed (exit {code})")


cargo(desk / "ui", "ui", "build", "--release", "--lib", "--target", triple)
shutil.copyfile(target / triple / "release" / "mb_ui.wasm", desk / "web" / "mb-ui.wasm")
print(f"web/mb-ui.wasm: {(desk / 'web' / 'mb-ui.wasm').stat().st_size} bytes")
if "--ui-only" not in sys.argv:
    profile = ["--release"] if "--release" in sys.argv else []
    cargo(desk / "src-tauri", "desktop" + ("-release" if profile else ""), "build", *profile)
    built = target / ("release" if profile else "debug") / "macrobuilder-desktop"
    print(f"desktop: {built}")
