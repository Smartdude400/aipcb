"""Build a board from its SKiDL circuit.

    uv run tools/build.py <board>

1. Runs circuits/<board>.py (SKiDL code) and SKiDL's ERC.
2. Writes build/<board>/netlist.json (parts, footprints, pin->net map) and a KiCad .net file.
3. Draws the schematic (build/<board>/schematic/*.svg) for viewing.
4. Calls tools/kicad_sync.py in KiCad's Python to create/update boards/<board>/<board>.kicad_pcb,
   keeping existing placement and routing.

Optional names a circuit file may define at top level:
    BOARD = {"width": 50, "height": 30}   # mm. The outline is redrawn when BOARD changes. Also:
        #   "corner_radius": 2            rounded corners
        #   "shape": "circle", "diameter": 40
        #   "shape": "polygon", "points": [[0, 0], [40, 0], [40, 20], [20, 30], [0, 20]]
        #   "holes": [{"at": [3, 3], "d": 3.2}]   mounting holes, drilled (non-plated); "pad": 6 adds a GND ring
        #   "cutouts": [[[10, 10], [20, 10], [20, 15], [10, 15]]]
        #   "thickness": 1.6
    SILKSCREEN = [                        # board text, lines, shapes and logos (mm from the top-left corner)
        {"text": "MyBoard v1.0", "at": [25, 28], "size": 1.2},
        {"text": "BACK", "at": [25, 5], "side": "bottom"},
        {"rect": [1, 1, 49, 29], "width": 0.15}, {"line": [[0, 0], [5, 5]]}, {"circle": [5, 5, 1], "fill": True},
        {"poly": [[10, 10], [12, 10], [11, 12]], "fill": True}, {"text": "GND", "at": [3, 26], "layer": "F.Cu"},
    ]
    LABELS = {"size": 0.8, "hide": ["C*"]}  # reference designator size; hide some (or True for all)
    RULES = {"track": 0.2, "clearance": 0.15, "via": 0.6, "drill": 0.3}  # default net class (these are the defaults)
        # also board minimums: "min_track", "min_clearance", "min_via", "min_drill", "edge_clearance", "min_annular"
    NETCLASSES = {"Power": {"nets": ["VBUS", "+5V", "VSERVO*"], "track": 1.0, "clearance": 0.25, "via": 0.8,
                            "drill": 0.4}}  # wider tracks for named nets (patterns allowed); the router follows them
    POURS = [{"net": "GND", "layers": ["top", "bottom"], "stitch": 5},   # whole board, GND vias every 5 mm
             {"net": "VSERVO", "layer": "top", "area": [2, 30, 58, 43], "priority": 1, "connect": "solid"}]
        # area [x1, y1, x2, y2] or "points"; higher priority wins where pours overlap; connect: tht_thermal (default:
        # solid on SMD pads, thermal reliefs on through-hole pads), solid or thermal. Pours fill during autoroute/check.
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
from common import CIRCUITS, KICAD_PY, LOCAL_SYMBOLS, ROOT, board_paths, run, setup_kicad_env  # noqa: E402

setup_kicad_env()

import skidl  # noqa: E402
from skidl import KICAD10, set_default_tool  # noqa: E402
from skidl.logger import erc_logger  # noqa: E402


def _num(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool)


def _pt(v):
    return isinstance(v, (list, tuple)) and len(v) >= 2 and _num(v[0]) and _num(v[1])


def check_layout(board, silk, labels):
    """Validate BOARD / SILKSCREEN / LABELS before KiCad sees them. Returns (errors, warnings)."""
    err, warn = [], []
    size = None
    if board is not None:
        if not isinstance(board, dict):
            return ["BOARD must be a dict like {\"width\": 50, \"height\": 30}"], warn
        shape = str(board.get("shape", "rect")).lower()
        if shape not in ("rect", "rectangle", "circle", "round", "polygon", "poly", "custom"):
            err.append(f"BOARD shape {shape!r} is not known: use \"rect\", \"circle\" or \"polygon\"")
        elif shape in ("circle", "round"):
            d = board.get("diameter") or board.get("width")
            if not (_num(d) and d > 0):
                err.append("a circular BOARD needs a positive \"diameter\" (mm)")
            else:
                size = (d, d)
        elif shape in ("polygon", "poly", "custom"):
            pts = board.get("points")
            if not (isinstance(pts, (list, tuple)) and len(pts) >= 3 and all(_pt(p) for p in pts)):
                err.append("a polygon BOARD needs \"points\": at least 3 [x, y] pairs")
            else:
                xs, ys = [p[0] for p in pts], [p[1] for p in pts]
                size = (max(xs) - min(xs), max(ys) - min(ys))
                if size[0] <= 0 or size[1] <= 0:
                    err.append("the BOARD polygon has no area")
        else:
            w, h = board.get("width"), board.get("height")
            if not (_num(w) and w > 0 and _num(h) and h > 0):
                err.append("BOARD needs a positive \"width\" and \"height\" (mm)")
            else:
                size = (w, h)
                r = board.get("corner_radius", 0) or 0
                if not _num(r) or r < 0 or r > min(w, h) / 2:
                    err.append(f"BOARD corner_radius must be between 0 and {min(w, h) / 2:g}")
        if board.get("thickness") is not None and not (_num(board["thickness"]) and 0.2 <= board["thickness"] <= 3.2):
            err.append("BOARD thickness must be a number of mm between 0.2 and 3.2 (1.6 is standard)")
        for i, hole in enumerate(board.get("holes") or []):
            at = hole.get("at") if isinstance(hole, dict) else (hole[:2] if isinstance(hole, (list, tuple)) else None)
            d = hole.get("d", 3.2) if isinstance(hole, dict) else (hole[2] if isinstance(hole, (list, tuple)) and len(hole) > 2 else 3.2)
            if not _pt(at) or not (_num(d) and d > 0):
                err.append(f"BOARD holes[{i}] must be {{\"at\": [x, y], \"d\": 3.2}}")
            elif size and not (d / 2 <= at[0] <= size[0] - d / 2 and d / 2 <= at[1] <= size[1] - d / 2):
                err.append(f"BOARD holes[{i}] at {list(at)} is not inside the {size[0]:g} x {size[1]:g} mm board")
        for i, cut in enumerate(board.get("cutouts") or []):
            if not (isinstance(cut, (list, tuple)) and len(cut) >= 3 and all(_pt(p) for p in cut)):
                err.append(f"BOARD cutouts[{i}] needs at least 3 [x, y] points")
    if silk is not None:
        if not isinstance(silk, (list, tuple)):
            return err + ["SILKSCREEN must be a list of items"], warn
        kinds = ("text", "line", "rect", "circle", "poly")
        for i, it in enumerate(silk):
            where = f"SILKSCREEN[{i}]"
            if not isinstance(it, dict) or not any(k in it for k in kinds):
                err.append(f"{where} needs one of the keys {', '.join(kinds)}")
                continue
            side = str(it.get("side", "top")).lower()
            if side not in ("top", "bottom", "front", "back"):
                err.append(f"{where} side {side!r}: use \"top\" or \"bottom\"")
            for k in ("size", "width", "thickness", "radius"):
                if k in it and not (_num(it[k]) and (it[k] > 0 or (k == "radius" and it[k] == 0))):
                    err.append(f"{where} {k} must be a positive number (mm)")
            pts = []
            if "text" in it:
                if not _pt(it.get("at")):
                    err.append(f"{where} text needs \"at\": [x, y]")
                else:
                    pts = [it["at"]]
            elif "line" in it or "poly" in it:
                k = "line" if "line" in it else "poly"
                need = 2 if k == "line" else 3
                v = it[k]
                if not (isinstance(v, (list, tuple)) and len(v) >= need and all(_pt(p) for p in v)):
                    err.append(f"{where} {k} needs at least {need} [x, y] points")
                else:
                    pts = list(v)
            elif "rect" in it:
                v = it["rect"]
                if not (isinstance(v, (list, tuple)) and len(v) == 4 and all(_num(x) for x in v)):
                    err.append(f"{where} rect must be [x1, y1, x2, y2]")
                else:
                    pts = [v[:2], v[2:]]
            elif "circle" in it:
                v = it["circle"]
                if not (isinstance(v, (list, tuple)) and len(v) == 3 and all(_num(x) for x in v) and v[2] > 0):
                    err.append(f"{where} circle must be [x, y, radius] with a positive radius")
                else:
                    pts = [v[:2]]
            if size and any(not (-0.01 <= p[0] <= size[0] + 0.01 and -0.01 <= p[1] <= size[1] + 0.01) for p in pts):
                warn.append(f"{where} is outside the {size[0]:g} x {size[1]:g} mm board, so it won't be printed")
    if labels is not None:
        if not isinstance(labels, dict):
            err.append("LABELS must be a dict like {\"size\": 0.8, \"hide\": [\"C*\"]}")
        else:
            for k in ("size", "thickness"):
                if k in labels and not (_num(labels[k]) and labels[k] > 0):
                    err.append(f"LABELS {k} must be a positive number (mm)")
    return err, warn


RULE_KEYS = {"track", "clearance", "via", "drill", "diff_width", "diff_gap", "min_track", "min_clearance", "min_via",
             "min_drill", "edge_clearance", "min_annular", "hole_clearance"}


def check_rules(rules, netclasses, pours, net_names):
    """Validate RULES / NETCLASSES / POURS. Returns a list of errors."""
    import fnmatch

    err = []
    if rules is not None:
        if not isinstance(rules, dict):
            return ["RULES must be a dict like {\"track\": 0.2, \"clearance\": 0.15}"]
        for k, v in rules.items():
            if k not in RULE_KEYS:
                err.append(f"RULES key {k!r} is not known: use {', '.join(sorted(RULE_KEYS))}")
            elif not (_num(v) and 0 < v < 10):
                err.append(f"RULES {k} must be a positive number of mm")
        if rules.get("track", 0.2) < 0.127 or rules.get("clearance", 0.15) < 0.127:
            err.append("RULES track/clearance below 0.127 mm can't be made by JLCPCB's standard process")
    if netclasses is not None:
        if not isinstance(netclasses, dict):
            return err + ["NETCLASSES must be a dict: {\"Power\": {\"nets\": [\"VBUS\"], \"track\": 1.0}}"]
        for name, spec in netclasses.items():
            if name == "Default" or not isinstance(spec, dict):
                err.append(f"NETCLASSES {name!r}: give each class a new name and a dict of settings")
                continue
            nets = spec.get("nets") or []
            if not nets:
                err.append(f"NETCLASSES {name}: list its nets, e.g. \"nets\": [\"VBUS\"]")
            for pat in nets:
                if not any(fnmatch.fnmatchcase(n, str(pat)) for n in net_names):
                    err.append(f"NETCLASSES {name}: no net matches {pat!r} (nets: {', '.join(sorted(net_names)[:20])})")
            for k, v in spec.items():
                if k != "nets" and (k not in RULE_KEYS or not (_num(v) and 0 < v < 10)):
                    err.append(f"NETCLASSES {name}: {k} must be one of track, clearance, via, drill (mm)")
    if pours is not None:
        if not isinstance(pours, (list, tuple)):
            return err + ["POURS must be a list of dicts like {\"net\": \"GND\", \"layers\": [\"top\", \"bottom\"]}"]
        for i, p in enumerate(pours):
            if not isinstance(p, dict) or "net" not in p:
                err.append(f"POURS[{i}] needs a \"net\"")
                continue
            if p["net"] not in net_names:
                err.append(f"POURS[{i}]: no net named {p['net']!r}")
            layers = p.get("layers") or [p.get("layer", "both")]
            for ln in ([layers] if isinstance(layers, str) else layers):
                if str(ln).lower() not in ("top", "bottom", "both", "f.cu", "b.cu"):
                    err.append(f"POURS[{i}]: layer {ln!r} must be top, bottom or both")
            if "area" in p and not (isinstance(p["area"], (list, tuple)) and len(p["area"]) == 4 and all(_num(x) for x in p["area"])):
                err.append(f"POURS[{i}]: area must be [x1, y1, x2, y2]")
            if "points" in p and not (isinstance(p["points"], (list, tuple)) and len(p["points"]) >= 3 and all(_pt(x) for x in p["points"])):
                err.append(f"POURS[{i}]: points needs at least 3 [x, y] pairs")
            if str(p.get("connect", "tht_thermal")).lower() not in ("tht_thermal", "solid", "thermal", "none"):
                err.append(f"POURS[{i}]: connect must be tht_thermal, solid, thermal or none")
            if "stitch" in p and not (_num(p["stitch"]) and p["stitch"] >= 2):
                err.append(f"POURS[{i}]: stitch is the via spacing in mm (2 or more)")
    return err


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
    if len(sys.argv) < 2 or sys.argv[1] in ("-h", "--help"):
        raise SystemExit(__doc__)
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
    if LOCAL_SYMBOLS.is_dir():  # project symbol libraries (libs/symbols/*.kicad_sym) win over stock ones
        sym_paths = skidl.lib_search_paths[KICAD10]
        if str(LOCAL_SYMBOLS) not in sym_paths:
            sym_paths.insert(0, str(LOCAL_SYMBOLS))
    t0 = time.time()
    g = runpy.run_path(str(src), run_name="__circuit__")
    circuit = builtins.default_circuit  # SKiDL keeps the active circuit in builtins
    for p in circuit.parts:  # stable tags silence SKiDL's "missing tag" noise
        if not getattr(p, "tag", None):
            p.tag = p.ref

    circuit.ERC()
    erc_err, erc_warn = erc_logger.error.count, erc_logger.warning.count

    problems, notes = check_layout(g.get("BOARD"), g.get("SILKSCREEN"), g.get("LABELS"))
    problems += check_rules(g.get("RULES"), g.get("NETCLASSES"), g.get("POURS"), {n.name for n in circuit.nets})
    for w in notes:
        print(f"WARNING: {w}")
    if problems:
        raise SystemExit(f"Fix these in circuits/{name}.py (the board was not changed):\n  - " + "\n  - ".join(problems))

    data = collect(circuit, g.get("BOARD"))
    data["placement"] = g.get("PLACEMENT")
    data["silkscreen"] = g.get("SILKSCREEN")
    data["labels"] = g.get("LABELS")
    data["rules"] = g.get("RULES")
    data["netclasses"] = g.get("NETCLASSES")
    data["pours"] = g.get("POURS")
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
