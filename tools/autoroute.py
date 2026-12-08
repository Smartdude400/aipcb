"""Autoroute a board with Freerouting, then run DRC.

    uv run tools/autoroute.py <board> [--clean] [--pour GND] [--passes N]

  --clean      delete existing tracks/vias before routing (default: keep them, route only what is missing)
  --pour NETS  add copper pours for these nets on both layers (e.g. GND) before routing
  --passes N   max Freerouting passes (default 100)

The board before routing is saved as build/<board>/pre_route.kicad_pcb.
"""

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import KICAD_PY, ROOT, run  # noqa: E402


def main():
    if len(sys.argv) < 2 or sys.argv[1] in ("-h", "--help"):
        raise SystemExit(__doc__)
    res = run([KICAD_PY, ROOT / "tools" / "kicad_route.py", *sys.argv[1:]], check=False)
    sys.stdout.write(res.stdout)
    if res.returncode != 0:
        sys.stderr.write(res.stderr)
        raise SystemExit(f"kicad_route.py failed with exit code {res.returncode}"
                         + (" (KiCad Python crashed)" if res.returncode < 0 or res.returncode > 255 else ""))
    chk = run([sys.executable, ROOT / "tools" / "check.py", sys.argv[1]], check=False)
    sys.stdout.write("\n" + chk.stdout)
    sys.exit(chk.returncode)


if __name__ == "__main__":
    main()
