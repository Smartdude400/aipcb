"""Shared paths and helpers. Imported by both the project Python (uv) and KiCad's bundled Python."""

import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CIRCUITS = ROOT / "circuits"
BOARDS = ROOT / "boards"
BUILD = ROOT / "build"
LOCAL_FOOTPRINTS = ROOT / "libs" / "footprints"  # project-specific <Lib>.pretty folders
LOCAL_SYMBOLS = ROOT / "libs" / "symbols"  # project-specific .kicad_sym files

LOCAL_CONFIG = ROOT / "aipcb.local.json"  # tool paths for this machine, written by setup.ps1 (not committed)


def _load_local_config():
    """Use the tool paths saved by setup.ps1. An environment variable that is already set wins."""
    try:
        data = json.loads(LOCAL_CONFIG.read_text(encoding="utf-8-sig"))
    except (OSError, ValueError):
        return
    for key, value in data.items():
        if not key.startswith("_") and isinstance(value, str) and value:
            os.environ.setdefault(key, value)


def _kicad_home() -> Path:
    if os.environ.get("KICAD_HOME"):
        return Path(os.environ["KICAD_HOME"])
    # The KiCad installer offers a per-user install (LOCALAPPDATA) and an all-users one (Program Files).
    candidates = [
        Path(os.environ.get("LOCALAPPDATA", "")) / "Programs" / "KiCad" / "10.0",
        Path(os.environ.get("ProgramFiles", r"C:\Program Files")) / "KiCad" / "10.0",
    ]
    return next((c for c in candidates if (c / "bin" / "kicad-cli.exe").exists()), candidates[0])


_load_local_config()
KICAD_HOME = _kicad_home()
KICAD_BIN = KICAD_HOME / "bin"
KICAD_CLI = KICAD_BIN / "kicad-cli.exe"
KICAD_PY = KICAD_BIN / "python.exe"
KICAD_SHARE = KICAD_HOME / "share" / "kicad"
FREEROUTING_CLI = Path(
    os.environ.get(
        "FREEROUTING_CLI",
        Path(os.environ.get("LOCALAPPDATA", "")) / "Programs" / "freerouting" / "cli" / "freerouting-cli.exe",
    )
)


def setup_kicad_env():
    """Point SKiDL (and anything else) at KiCad 10's stock libraries without touching system settings."""
    sym = str(KICAD_SHARE / "symbols")
    fp = str(KICAD_SHARE / "footprints")
    for v in ("", "6", "7", "8", "9", "10"):
        os.environ.setdefault(f"KICAD{v}_SYMBOL_DIR", sym)
        os.environ.setdefault(f"KICAD{v}_FOOTPRINT_DIR", fp)


def footprint_dir(lib: str) -> Path:
    """Resolve a footprint library nickname to its .pretty folder (project libs win over stock)."""
    local = LOCAL_FOOTPRINTS / f"{lib}.pretty"
    if local.is_dir():
        return local
    stock = KICAD_SHARE / "footprints" / f"{lib}.pretty"
    if stock.is_dir():
        return stock
    raise FileNotFoundError(f"Footprint library '{lib}' not found in {LOCAL_FOOTPRINTS} or stock KiCad libs")


def board_paths(name: str):
    d = BOARDS / name
    return {
        "dir": d,
        "pcb": d / f"{name}.kicad_pcb",
        "pro": d / f"{name}.kicad_pro",
        "build": BUILD / name,
        "netlist_json": BUILD / name / "netlist.json",
    }


def run(cmd, check=True, **kw):
    cmd = [str(c) for c in cmd]
    res = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace", **kw)
    if check and res.returncode != 0:
        sys.stderr.write(res.stdout + res.stderr)
        raise SystemExit(f"Command failed ({res.returncode}): {' '.join(cmd)}")
    return res
