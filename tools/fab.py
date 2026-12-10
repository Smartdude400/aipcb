"""Export manufacturing files (JLCPCB-style).

    uv run tools/fab.py <board>

Refuses to run if DRC has errors or unrouted connections.
Outputs build/<board>/fab/:
  gerbers/ + drill files, <board>-gerbers.zip   upload to the PCB fab
  bom.csv           Comment, Designator, Footprint, LCSC  (JLCPCB assembly format)
  cpl.csv           Designator, Mid X, Mid Y, Layer, Rotation
Coordinates in all files are mm from the board's bottom-left corner (the drill/place origin the sync sets), so the
Gerbers, drill files and CPL line up and are positive. Rotations are 0-359 degrees, counter-clockwise.

Parts without an LCSC number (and dnp=True parts) are left out of bom.csv and cpl.csv: JLCPCB doesn't place them, you
solder them yourself. The list is printed.

JLCPCB's placement preview shows some footprints rotated (SOT-223, SOT-23, some connectors). After checking the preview
on the order page, correct them in the circuit file; the angle is added to the CPL rotation:
    ROTATIONS = {"U3": 180, "SOT-23*": 180}      # by reference, or by footprint name (globs allowed)
"""

import csv
import fnmatch
import json
import re
import shutil
import sys
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import KICAD_CLI, ROOT, board_paths, run  # noqa: E402


def natural(ref):
    return [int(t) if t.isdigit() else t for t in re.split(r"(\d+)", ref)]


def correction(ref, footprint, rotations):
    """Degrees to add for JLCPCB: a reference entry wins over a footprint pattern."""
    if ref in rotations:
        return float(rotations[ref])
    fp = footprint.split(":")[-1]
    for pat, deg in rotations.items():
        if fnmatch.fnmatchcase(fp, pat):
            return float(deg)
    return 0.0


def main():
    if len(sys.argv) < 2 or sys.argv[1] in ("-h", "--help"):
        raise SystemExit(__doc__)
    name = sys.argv[1]
    p = board_paths(name)

    chk = run(["uv", "run", ROOT / "tools" / "check.py", name, "--strict"], check=False)
    print(chk.stdout)
    if chk.returncode != 0:
        raise SystemExit("Not exporting: fix DRC errors/warnings and unrouted nets first.")

    out = p["build"] / "fab"
    if out.exists():
        shutil.rmtree(out)
    gerb = out / "gerbers"
    gerb.mkdir(parents=True)

    layers = "F.Cu,B.Cu,F.Paste,B.Paste,F.Silkscreen,B.Silkscreen,F.Mask,B.Mask,Edge.Cuts"
    run([KICAD_CLI, "pcb", "export", "gerbers", "--no-protel-ext", "--use-drill-file-origin", "--layers", layers,
         "-o", gerb, p["pcb"]])
    run([KICAD_CLI, "pcb", "export", "drill", "--format", "excellon", "--excellon-separate-th", "--drill-origin", "plot",
         "-o", gerb, p["pcb"]])
    shutil.make_archive(str(out / f"{name}-gerbers"), "zip", gerb)

    data = json.loads(p["netlist_json"].read_text(encoding="utf-8"))
    rotations = data.get("rotations") or {}
    by_ref = {part["ref"]: part for part in data["parts"]}
    skip = sorted((r for r, part in by_ref.items() if part.get("dnp") or not part.get("lcsc")), key=natural)

    pos_csv = out / "pos_raw.csv"
    run([KICAD_CLI, "pcb", "export", "pos", "--format", "csv", "--units", "mm", "--side", "both",
         "--exclude-dnp", "--use-drill-file-origin", "-o", pos_csv, p["pcb"]])
    with pos_csv.open(encoding="utf-8") as f, (out / "cpl.csv").open("w", newline="", encoding="utf-8") as g:
        w = csv.writer(g)
        w.writerow(["Designator", "Mid X", "Mid Y", "Layer", "Rotation"])
        rows = sorted(csv.DictReader(f), key=lambda r: natural(r["Ref"]))
        for r in rows:
            part = by_ref.get(r["Ref"])
            if part is None or r["Ref"] in skip:
                continue
            rot = (float(r["Rot"]) + correction(r["Ref"], part["footprint"], rotations)) % 360
            w.writerow([r["Ref"], f"{float(r['PosX']):.3f}mm", f"{float(r['PosY']):.3f}mm",
                        "Top" if r["Side"] == "top" else "Bottom", f"{rot:g}"])
    pos_csv.unlink()

    groups = defaultdict(list)
    for part in data["parts"]:
        if part["ref"] in skip:
            continue
        groups[(part["value"], part["footprint"].split(":")[-1], part.get("lcsc", ""))].append(part["ref"])
    with (out / "bom.csv").open("w", newline="", encoding="utf-8") as g:
        w = csv.writer(g)
        w.writerow(["Comment", "Designator", "Footprint", "LCSC"])
        for (val, fp, lcsc), refs in sorted(groups.items(), key=lambda kv: natural(min(kv[1], key=natural))):
            w.writerow([val, ",".join(sorted(refs, key=natural)), fp, lcsc])
    if skip:
        print(f"NOT ASSEMBLED (no LCSC number or dnp, left out of bom.csv/cpl.csv; solder them yourself): "
              f"{', '.join(skip)}")
    print("Check the part rotations in JLCPCB's placement preview; fix any with ROTATIONS in the circuit file.")
    print(f"FAB {name}: {out}")


if __name__ == "__main__":
    main()
