"""Render a board for viewing.

    uv run tools/render.py <board> [--hq]

Outputs in build/<board>/render/:
  top.png, bottom.png   3D renders (Claude reads these to inspect placement)
  iso.png               isometric 3D view
  layout.svg            2D plot of copper, silkscreen and outline (open in a browser)
  copper_top.svg, copper_bottom.svg   one copper layer each
"""

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import KICAD_CLI, board_paths, run  # noqa: E402


def main():
    if len(sys.argv) < 2 or sys.argv[1] in ("-h", "--help"):
        raise SystemExit("usage: uv run tools/render.py <board> [--hq]")
    name = sys.argv[1]
    p = board_paths(name)
    out = p["build"] / "render"
    out.mkdir(parents=True, exist_ok=True)
    quality = "high" if "--hq" in sys.argv else "basic"
    pcb = p["pcb"]

    for side in ("top", "bottom"):
        run([KICAD_CLI, "pcb", "render", "--side", side, "--quality", quality, "--background", "opaque",
             "-w", "1600", "-h", "1200", "--zoom", "0.9", "-o", out / f"{side}.png", pcb])
    run([KICAD_CLI, "pcb", "render", "--side", "top", "--quality", quality, "--background", "opaque",
         "--rotate", "-45,0,30", "--perspective", "-w", "1600", "-h", "1200", "-o", out / "iso.png", pcb])

    svg = [KICAD_CLI, "pcb", "export", "svg", "--mode-single", "--fit-page-to-board", "--exclude-drawing-sheet",
           "--page-size-mode", "2"]
    run(svg + ["--layers", "F.Cu,B.Cu,F.Silkscreen,F.Fab,Edge.Cuts", "-o", out / "layout.svg", pcb])
    run(svg + ["--layers", "F.Cu,Edge.Cuts", "-o", out / "copper_top.svg", pcb])
    run(svg + ["--layers", "B.Cu,Edge.Cuts", "-o", out / "copper_bottom.svg", pcb])

    print(f"RENDER {name}: {out}")
    for f in sorted(out.iterdir()):
        print(f"  {f.name}")


if __name__ == "__main__":
    main()
