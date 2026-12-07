"""Build a board from its SKiDL circuit.

    uv run tools/build.py <board>

1. Runs circuits/<board>.py (SKiDL code) and SKiDL's ERC.
2. Writes build/<board>/netlist.json (parts, footprints, pin->net map) and a KiCad .net file.
3. Draws the schematic (build/<board>/schematic/*.svg) for viewing.
4. Calls tools/kicad_sync.py in KiCad's Python to create/update boards/<board>/<board>.kicad_pcb,
   keeping existing placement and routing.

Optional names a circuit file may define at top level:
    BOARD = {"width": 50, "height": 30}   # mm, rectangular outline created if the board has none
    PLACEMENT = {"U1": [15, 10, 90], "J1": [3, 10, 0, "bottom"]}
        # mm from the board's top-left corner, rotation in degrees, optional side.
        # Applied only with --place, so moves made later in the KiCad GUI are not overwritten.

Flags: --place (apply PLACEMENT), --no-schematic
"""

import builtins
import json
import os
import runpy
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import CIRCUITS, KICAD_PY, ROOT, board_paths, run, setup_kicad_env  # noqa: E402

setup_kicad_env()

import skidl  # noqa: E402
from skidl import KICAD10, set_default_tool  # noqa: E402
from skidl.logger import erc_logger  # noqa: E402


def collect(circuit, board_cfg):
    parts = []
    for p in sorted(circuit.parts, key=lambda p: p.ref):
        if not p.footprint:
            raise SystemExit(f"Part {p.ref} ({p.name}) has no footprint")
        pins = {}
        for pin in p.pins:
            if pin.is_connected():
                pins[str(pin.num)] = pin.net.name
        parts.append(
            {
                "ref": p.ref,
                "symbol": f"{p.lib.filename if p.lib else ''}:{p.name}",
                "value": str(p.value),
                "footprint": p.footprint,
                "lcsc": str(getattr(p, "lcsc", "") or ""),
                "mpn": str(getattr(p, "mpn", "") or ""),
                "dnp": bool(getattr(p, "dnp", False)),
                "pins": pins,
            }
        )
    nets = sorted({n for part in parts for n in part["pins"].values()})
    return {"parts": parts, "nets": nets, "board": board_cfg}


def main():
    if len(sys.argv) < 2:
        raise SystemExit("usage: uv run tools/build.py <board> [--no-schematic]")
    name = sys.argv[1]
    src = CIRCUITS / f"{name}.py"
    if not src.exists():
        raise SystemExit(f"No circuit file {src}")
    paths = board_paths(name)
    paths["build"].mkdir(parents=True, exist_ok=True)
    paths["dir"].mkdir(parents=True, exist_ok=True)

    os.chdir(paths["build"])  # SKiDL drops .erc/.log/_sklib.py files in the working directory
    set_default_tool(KICAD10)
    skidl.reset()
    t0 = time.time()
    g = runpy.run_path(str(src), run_name="__circuit__")
    circuit = builtins.default_circuit  # SKiDL keeps the active circuit in builtins
    for p in circuit.parts:  # stable tags silence SKiDL's "missing tag" noise
        if not getattr(p, "tag", None):
            p.tag = p.ref

    circuit.ERC()
    erc_err, erc_warn = erc_logger.error.count, erc_logger.warning.count

    data = collect(circuit, g.get("BOARD"))
    data["placement"] = g.get("PLACEMENT")
    data["name"] = name
    data["erc"] = {"errors": erc_err, "warnings": erc_warn}
    paths["netlist_json"].write_text(json.dumps(data, indent=2), encoding="utf-8")
    circuit.generate_netlist(file_=str(paths["build"] / f"{name}.net"))

    if "--no-schematic" not in sys.argv:
        try:
            circuit.generate_svg(top_name=name, filepath=str(paths["build"] / "schematic"), flatness=1.0)
        except Exception as e:  # schematic drawing is a viewing aid; never block the board build
            print(f"WARNING: schematic SVG not generated: {e}")

    sync = [KICAD_PY, ROOT / "tools" / "kicad_sync.py", name]
    if "--place" in sys.argv:
        sync.append("--place")
    res = run(sync, check=False)
    sys.stdout.write(res.stdout)
    if res.returncode != 0:
        sys.stderr.write(res.stderr)
        raise SystemExit("kicad_sync failed")

    print(
        f"\nBUILD {name}: {len(data['parts'])} parts, {len(data['nets'])} nets, "
        f"ERC {erc_err} errors / {erc_warn} warnings ({time.time() - t0:.1f}s)"
    )
    sys.exit(1 if erc_err else 0)


if __name__ == "__main__":
    main()
