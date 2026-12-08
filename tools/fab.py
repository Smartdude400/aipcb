"""Export manufacturing files (JLCPCB-style).

    uv run tools/fab.py <board>

Refuses to run if DRC has errors or unrouted connections.
Outputs build/<board>/fab/:
  gerbers/ + drill files, <board>-gerbers.zip   upload to the PCB fab
  bom.csv           Comment, Designator, Footprint, LCSC  (JLCPCB assembly format)
  cpl.csv           Designator, Mid X, Mid Y, Layer, Rotation
Coordinates in all files are mm from the board's bottom-left corner (the drill/place origin the sync sets), so the
Gerbers, drill files and CPL line up and are positive.
"""

import csv
import json
import shutil
import sys
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import KICAD_CLI, ROOT, board_paths, run  # noqa: E402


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

    pos_csv = out / "pos_raw.csv"
    run([KICAD_CLI, "pcb", "export", "pos", "--format", "csv", "--units", "mm", "--side", "both",
         "--exclude-dnp", "--use-drill-file-origin", "-o", pos_csv, p["pcb"]])
    with pos_csv.open(encoding="utf-8") as f, (out / "cpl.csv").open("w", newline="", encoding="utf-8") as g:
        w = csv.writer(g)
        w.writerow(["Designator", "Mid X", "Mid Y", "Layer", "Rotation"])
        for r in csv.DictReader(f):
            w.writerow([r["Ref"], f"{float(r['PosX']):.3f}mm", f"{float(r['PosY']):.3f}mm",
                        "Top" if r["Side"] == "top" else "Bottom", r["Rot"]])
    pos_csv.unlink()

    data = json.loads(p["netlist_json"].read_text(encoding="utf-8"))
    groups = defaultdict(list)
    for part in data["parts"]:
        if part.get("dnp"):
            continue
        groups[(part["value"], part["footprint"].split(":")[-1], part.get("lcsc", ""))].append(part["ref"])
    missing = []
    with (out / "bom.csv").open("w", newline="", encoding="utf-8") as g:
        w = csv.writer(g)
        w.writerow(["Comment", "Designator", "Footprint", "LCSC"])
        for (val, fp, lcsc), refs in sorted(groups.items(), key=lambda kv: kv[1][0]):
            w.writerow([val, ",".join(refs), fp, lcsc])
            if not lcsc:
                missing += refs
    if missing:
        print(f"WARNING: no LCSC part number for {', '.join(missing)} (needed for JLCPCB assembly)")
    print(f"FAB {name}: {out}")


if __name__ == "__main__":
    main()
