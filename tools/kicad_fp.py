"""Inspect one footprint and put it on a scratch board for rendering. Runs in KiCad's Python (needs pcbnew).

    python kicad_fp.py <Lib:Name> <out_dir>

Prints a JSON report (pads, layers, size, warnings) and writes <out_dir>/<Name>.kicad_pcb with the footprint
in the middle of a board just large enough to hold it. Called by tools/footprint.py.
"""

import json
import sys
from pathlib import Path

import pcbnew

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import footprint_dir  # noqa: E402

TO_MM = 1 / pcbnew.FromMM(1)


def mm(v):
    return round(v * TO_MM, 4)


def main():
    fpid, out_dir = sys.argv[1], Path(sys.argv[2])
    lib, _, name = fpid.partition(":")
    fp = pcbnew.FootprintLoad(str(footprint_dir(lib)), name)
    if fp is None:
        raise SystemExit(f"Footprint '{name}' not found in library '{lib}' ({footprint_dir(lib)})")
    fp.SetFPID(pcbnew.LIB_ID(lib, name))

    pads, warnings = [], []
    nums = {}
    for p in fp.Pads():
        attr = {pcbnew.PAD_ATTRIB_PTH: "thru_hole", pcbnew.PAD_ATTRIB_SMD: "smd",
                pcbnew.PAD_ATTRIB_NPTH: "np_thru_hole", pcbnew.PAD_ATTRIB_CONN: "connect"}.get(p.GetAttribute(), "?")
        size = p.GetSize(pcbnew.F_Cu) if hasattr(p, "GetSize") else p.GetSize()
        drill = p.GetDrillSize()
        pads.append({"num": p.GetNumber(), "type": attr, "pos": [mm(p.GetPosition().x), mm(p.GetPosition().y)],
                     "size": [mm(size.x), mm(size.y)], "drill": mm(drill.x) if drill.x else 0})
        nums[p.GetNumber()] = nums.get(p.GetNumber(), 0) + 1
        if attr in ("thru_hole", "np_thru_hole") and drill.x < pcbnew.FromMM(0.2):
            warnings.append(f"pad {p.GetNumber() or '-'} is a hole without a usable drill (add (drill 1.0) or similar; "
                            "JLCPCB's smallest is 0.2 mm)")
        if attr == "thru_hole" and drill.x and (size.x <= drill.x or size.y <= drill.y):
            warnings.append(f"pad {p.GetNumber()}: the copper is not larger than the drill, so there is no annular ring")
        if attr in ("thru_hole", "smd") and not p.GetNumber():
            warnings.append("a copper pad has no number, so no net can reach it")
    layers = sorted({fp.GetBoard().GetLayerName(g.GetLayer()) if fp.GetBoard() else pcbnew.LayerName(g.GetLayer())
                     for g in fp.GraphicalItems()})
    if not any("Courtyard" in ln or "CrtYd" in ln for ln in layers):
        warnings.append("no courtyard (F.Courtyard): DRC can't check part spacing")
    if not any("Silk" in ln for ln in layers):
        warnings.append("no silkscreen outline")
    if not pads:
        warnings.append("no pads")

    # scratch board with the footprint in the middle, for rendering
    bb = fp.GetBoundingBox(False)
    w, h = max(mm(bb.GetWidth()) + 4, 6), max(mm(bb.GetHeight()) + 4, 6)
    board = pcbnew.NewBoard(str(out_dir / f"{name}.kicad_pcb"))
    edge = pcbnew.PCB_SHAPE(board)
    edge.SetShape(pcbnew.SHAPE_T_RECT)
    edge.SetLayer(pcbnew.Edge_Cuts)
    edge.SetStart(pcbnew.VECTOR2I_MM(100, 100))
    edge.SetEnd(pcbnew.VECTOR2I_MM(100 + w, 100 + h))
    board.Add(edge)
    fp.SetReference("REF**")
    board.Add(fp)
    c = fp.GetBoundingBox(False).GetCenter()
    fp.Move(pcbnew.VECTOR2I_MM(100 + w / 2, 100 + h / 2) - c)
    out_dir.mkdir(parents=True, exist_ok=True)
    pcbnew.SaveBoard(str(out_dir / f"{name}.kicad_pcb"), board)

    print(json.dumps({"footprint": fpid, "pads": pads, "pad_count": len(pads),
                      "duplicate_pad_numbers": sorted(n for n, k in nums.items() if k > 1 and n),
                      "size_mm": [mm(bb.GetWidth()), mm(bb.GetHeight())], "layers": layers, "warnings": warnings}))


if __name__ == "__main__":
    main()
