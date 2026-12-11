"""Run KiCad DRC on a board and print a compact summary.

    uv run tools/check.py <board> [--strict] [--no-power] [--no-parts]

Writes the full report to build/<board>/drc.json.
Exit code: 0 = no errors (and, with --strict, no warnings, no unrouted nets and no unconnected pins from the
SKiDL ERC), 1 otherwise. Unrouted connections are listed separately so placement-only boards can still be checked.
Then tools/power.py reports current, voltage drop and copper heating (build/<board>/power.json); its findings do
not change the exit code. Positions are printed in mm from the board's top-left corner, like PLACEMENT (drc.json keeps KiCad's own
coordinates and gets a "board_origin" entry).
"""

import json
import sys
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import KICAD_CLI, board_paths, run  # noqa: E402


ORIGIN = [0.0, 0.0]


def fmt_item(it):
    pos = it.get("pos") or {}
    where = f" @({pos.get('x', 0) - ORIGIN[0]:.2f},{pos.get('y', 0) - ORIGIN[1]:.2f})" if pos else ""
    return f"{it.get('description', '?')}{where}"


def board_origin(build):
    """Top-left of the outline in KiCad coordinates, from view.json (written by every sync, route and edit)."""
    try:
        bb = json.loads((build / "view.json").read_text(encoding="utf-8"))["bbox"]
        return [float(bb[0]), float(bb[1])]
    except (OSError, ValueError, KeyError, IndexError):
        return [0.0, 0.0]


def main():
    if len(sys.argv) < 2 or sys.argv[1] in ("-h", "--help"):
        raise SystemExit(__doc__)
    name, strict = sys.argv[1], "--strict" in sys.argv
    p = board_paths(name)
    if not p["pcb"].exists():
        raise SystemExit(f"No board at {p['pcb']}; run tools/build.py {name} first")
    p["build"].mkdir(parents=True, exist_ok=True)
    out = p["build"] / "drc.json"
    run([KICAD_CLI, "pcb", "drc", "--format", "json", "--severity-all", "--units", "mm",
         "--refill-zones", "-o", out, p["pcb"]], check=False)
    rep = json.loads(out.read_text(encoding="utf-8"))
    ORIGIN[:] = board_origin(p["build"])
    rep["board_origin"] = ORIGIN
    out.write_text(json.dumps(rep, indent=2), encoding="utf-8")
    try:
        erc = json.loads(p["netlist_json"].read_text(encoding="utf-8")).get("erc", {})
    except (OSError, ValueError):
        erc = {}
    unconnected = erc.get("unconnected", [])

    by_sev = defaultdict(lambda: defaultdict(list))
    for v in rep.get("violations", []):
        by_sev[v.get("severity", "error")][v.get("type", "?")].append(v)
    unrouted = rep.get("unconnected_items", [])

    n_err = sum(len(v) for v in by_sev["error"].values())
    n_warn = sum(len(v) for v in by_sev["warning"].values())
    print(f"DRC {name}: {n_err} errors, {n_warn} warnings, {len(unrouted)} unrouted connections"
          f" (positions in mm from the board's top-left corner)")

    for sev in ("error", "warning"):
        for typ, vs in sorted(by_sev[sev].items()):
            print(f"\n[{sev.upper()}] {typ} x{len(vs)}: {vs[0].get('description', '')}")
            for v in vs[:8]:
                print("   - " + " | ".join(fmt_item(i) for i in v.get("items", [])))
            if len(vs) > 8:
                print(f"   ... {len(vs) - 8} more (see {out})")

    if unrouted:
        nets = defaultdict(int)
        for u in unrouted:
            desc = " | ".join(i.get("description", "") for i in u.get("items", []))
            net = desc.split("[", 1)[1].split("]", 1)[0] if "[" in desc else "?"
            nets[net] += 1
        print("\n[UNROUTED] " + ", ".join(f"{n} x{c}" for n, c in sorted(nets.items())))

    if unconnected:
        print(f"\n[ERC] {len(unconnected)} unconnected pin(s) in the circuit (connect them or mark them NC):")
        for m in unconnected[:12]:
            print("   - " + m)
    if "--no-power" not in sys.argv:
        # current, IR drop and copper heating (tools/power.py); reported, never part of the exit code
        print()
        try:
            import power
            power.main([name, "--quiet"])
        except Exception as e:  # noqa: BLE001  (a missing or odd board must not break the DRC result)
            print(f"POWER: skipped ({type(e).__name__}: {e})")
    if "--no-parts" not in sys.argv:
        # datasheet rules and simulated benches for the parts the Parts Lab knows (tools/partlab.py)
        print()
        try:
            import partlab
            partlab.main([name, "--quiet"])
        except Exception as e:  # noqa: BLE001
            print(f"PARTS: skipped ({type(e).__name__}: {e})")
    bad = n_err > 0 or (strict and (n_warn > 0 or unrouted or unconnected))
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
