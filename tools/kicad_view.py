"""Export a simplified, render-ready view of a board as JSON for the aipcb Studio app.

    <kicad python> tools/kicad_view.py <board>      -> build/<board>/view.json

Runs inside KiCad's bundled Python (needs pcbnew). Also imported by kicad_sync.py / kicad_route.py so the
view is refreshed every time the board changes. All coordinates are mm in KiCad's frame (y grows downward).
"""

import json
import math
import sys
from pathlib import Path

import pcbnew

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import board_paths  # noqa: E402

TO_MM = 1e-6


def pt(p):
    return [round(p.x * TO_MM, 4), round(p.y * TO_MM, 4)]


def chain_pts(chain):
    return [pt(chain.CPoint(i)) for i in range(chain.PointCount())]


def poly_set(ps):
    """SHAPE_POLY_SET -> list of outlines (holes are fractured into outlines by KiCad for filled zones)."""
    out = []
    for i in range(ps.OutlineCount()):
        out.append(chain_pts(ps.Outline(i)))
    return out


def arc_pts(center, r, a0_deg, sweep_deg, seg_deg=10.0):
    n = max(2, int(abs(sweep_deg) / seg_deg) + 1)
    return [
        [round(center[0] + r * math.cos(math.radians(a0_deg + sweep_deg * k / n)), 4),
         round(center[1] + r * math.sin(math.radians(a0_deg + sweep_deg * k / n)), 4)]
        for k in range(n + 1)
    ]


def shape_lines(s):
    """PCB_SHAPE -> list of polylines (mm). Filled shapes are returned closed."""
    st = s.GetShape()
    if st == pcbnew.SHAPE_T_SEGMENT:
        return [[pt(s.GetStart()), pt(s.GetEnd())]]
    if st == pcbnew.SHAPE_T_RECT:
        c = [pt(p) for p in s.GetRectCorners()]
        return [c + [c[0]]]
    if st == pcbnew.SHAPE_T_CIRCLE:
        c = pt(s.GetCenter())
        return [arc_pts(c, s.GetRadius() * TO_MM, 0, 360)]
    if st == pcbnew.SHAPE_T_ARC:
        c = pt(s.GetCenter())
        a0 = s.GetArcAngleStart().AsDegrees()
        sweep = s.GetArcAngle().AsDegrees()
        return [arc_pts(c, s.GetRadius() * TO_MM, a0, sweep)]
    if st == pcbnew.SHAPE_T_POLY:
        lines = []
        for o in poly_set(s.GetPolyShape()):
            lines.append(o + [o[0]])
        return lines
    return []


def side_of(layer):
    return "B" if pcbnew.IsBackLayer(layer) else "F"


def export(board, name, out_path):
    layer_name = board.GetLayerName

    ol = pcbnew.SHAPE_POLY_SET()
    board.GetBoardPolygonOutlines(ol, True)
    outline = poly_set(ol)
    # holes and cutouts inside each outline, so the app can leave them open
    holes = [[chain_pts(ol.Hole(i, j)) for j in range(ol.HoleCount(i))] for i in range(ol.OutlineCount())]
    # bbox of the outline shape (not the edge-cuts drawing, which adds half the line width)
    bbox = ol.BBox() if ol.OutlineCount() else board.GetBoardEdgesBoundingBox()

    footprints = []
    for fp in board.GetFootprints():
        side = "B" if fp.IsFlipped() else "F"
        pads = []
        for pad in fp.Pads():
            ls = pad.GetLayerSet()
            on_f, on_b = ls.Contains(pcbnew.F_Cu), ls.Contains(pcbnew.B_Cu)
            layer = pcbnew.F_Cu if on_f else pcbnew.B_Cu
            poly = poly_set(pad.GetEffectivePolygon(layer, pcbnew.ERROR_INSIDE))
            drill = pad.GetDrillSize()
            pads.append({
                "num": pad.GetNumber(),
                "net": pad.GetNetname(),
                "layers": "FB" if (on_f and on_b) else ("F" if on_f else "B"),
                "poly": poly[0] if poly else [],
                "pos": pt(pad.GetPosition()),
                "drill": round(min(drill.x, drill.y) * TO_MM, 4) if drill.x > 0 else 0,
            })
        graphics = []
        for g in fp.GraphicalItems():
            if g.GetClass() != "PCB_SHAPE":
                continue
            ln = layer_name(g.GetLayer())
            if not any(k in ln for k in ("Silkscreen", "Fab")):
                continue
            for line in shape_lines(g):
                graphics.append({"layer": ln, "w": round(max(g.GetWidth(), 50000) * TO_MM, 3), "pts": line})
        cy = fp.GetCourtyard(pcbnew.B_CrtYd if fp.IsFlipped() else pcbnew.F_CrtYd)
        court = poly_set(cy)
        fb = fp.GetBoundingBox(False)
        ref = fp.Reference()
        fields = {}
        for f in fp.GetFields():
            if f.GetName() not in ("Reference", "Value", "Footprint", "Datasheet", "Description") and f.GetText():
                fields[f.GetName()] = f.GetText()
        footprints.append({
            "ref": fp.GetReference(),
            "value": fp.GetValue(),
            "footprint": fp.GetFPIDAsString(),
            "description": fp.GetLibDescription(),
            "side": side,
            "pos": pt(fp.GetPosition()),
            "rot": round(fp.GetOrientationDegrees(), 2),
            "dnp": bool(fp.IsDNP()),
            "fields": fields,
            "bbox": [round(fb.GetLeft() * TO_MM, 4), round(fb.GetTop() * TO_MM, 4),
                     round(fb.GetRight() * TO_MM, 4), round(fb.GetBottom() * TO_MM, 4)],
            "courtyard": court[0] if court else [],
            "ref_pos": pt(ref.GetPosition()),
            "ref_size": round(ref.GetTextHeight() * TO_MM, 3),
            "ref_visible": bool(ref.IsVisible()),
            "pads": pads,
            "graphics": graphics,
        })

    tracks, vias = [], []
    for t in board.GetTracks():
        cls = t.GetClass()
        if cls == "PCB_VIA":
            vias.append({"pos": pt(t.GetPosition()), "d": round(t.GetWidth(pcbnew.F_Cu) * TO_MM, 4),
                         "drill": round(t.GetDrillValue() * TO_MM, 4), "net": t.GetNetname()})
        elif cls == "PCB_ARC":
            c = pt(t.GetCenter())
            r = t.GetRadius() * TO_MM
            a0 = t.GetArcAngleStart().AsDegrees()
            sweep = t.GetAngle().AsDegrees()
            tracks.append({"layer": side_of(t.GetLayer()), "net": t.GetNetname(),
                           "w": round(t.GetWidth() * TO_MM, 4), "pts": arc_pts(c, r, a0, sweep)})
        else:
            tracks.append({"layer": side_of(t.GetLayer()), "net": t.GetNetname(),
                           "w": round(t.GetWidth() * TO_MM, 4), "pts": [pt(t.GetStart()), pt(t.GetEnd())]})

    zones = []
    for z in board.Zones():
        if z.GetIsRuleArea():
            continue
        for layer in z.GetLayerSet().Seq():
            if not pcbnew.IsCopperLayer(layer):
                continue
            filled = z.GetFilledPolysList(layer) if z.IsFilled() else None
            polys, holes = [], []
            if filled:
                # KiCad stores fills "fractured": holes joined to the outline by zero-width bridges, which show as
                # thin lines when drawn translucent. Unfracture into outlines with holes instead.
                ps = pcbnew.SHAPE_POLY_SET(filled)
                try:
                    ps.Unfracture()
                except Exception:  # noqa: BLE001  (older API: keep the fractured shape)
                    pass
                for i in range(ps.OutlineCount()):
                    polys.append(chain_pts(ps.Outline(i)))
                    holes.append([chain_pts(ps.Hole(i, j)) for j in range(ps.HoleCount(i))])
            zones.append({"layer": side_of(layer), "net": z.GetNetname(), "name": z.GetZoneName(),
                          "polys": polys, "holes": holes,
                          "outline": poly_set(z.Outline())[0] if z.Outline().OutlineCount() else []})

    board_graphics = []
    for d in board.GetDrawings():
        ln = layer_name(d.GetLayer())
        if not any(k in ln for k in ("Silkscreen", ".Cu", "Mask")):
            continue
        if d.GetClass() == "PCB_SHAPE":
            filled = (d.IsSolidFill() if hasattr(d, "IsSolidFill") else d.IsFilled()) and d.GetShape() in (pcbnew.SHAPE_T_POLY, pcbnew.SHAPE_T_CIRCLE, pcbnew.SHAPE_T_RECT)
            for line in shape_lines(d):
                board_graphics.append({"layer": ln, "w": round(d.GetWidth() * TO_MM, 3), "pts": line, "fill": filled})
        elif d.GetClass() in ("PCB_TEXT", "PCB_TEXTBOX"):
            ps = pcbnew.SHAPE_POLY_SET()
            d.TransformTextToPolySet(ps, 0, pcbnew.FromMM(0.005), pcbnew.ERROR_INSIDE)
            ps.Fracture()
            for o in poly_set(ps):
                board_graphics.append({"layer": ln, "w": 0, "pts": o, "fill": True})

    nets = sorted({n for n in (board.GetNetInfo().GetNetItem(i).GetNetname()
                               for i in range(1, board.GetNetCount())) if n})
    data = {
        "name": name,
        "bbox": [round(bbox.GetLeft() * TO_MM, 4), round(bbox.GetTop() * TO_MM, 4),
                 round(bbox.GetRight() * TO_MM, 4), round(bbox.GetBottom() * TO_MM, 4)],
        "outline": outline,
        "holes": holes,
        "footprints": sorted(footprints, key=lambda f: f["ref"]),
        "tracks": tracks,
        "vias": vias,
        "zones": zones,
        "graphics": board_graphics,
        "nets": nets,
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    tmp = out_path.with_suffix(".tmp")
    tmp.write_text(json.dumps(data, separators=(",", ":")), encoding="utf-8")
    tmp.replace(out_path)  # atomic swap so the app never reads a half-written file
    return data


def export_board(name, board=None):
    p = board_paths(name)
    if board is None:
        board = pcbnew.LoadBoard(str(p["pcb"]))
    return export(board, name, p["build"] / "view.json")


if __name__ == "__main__":
    d = export_board(sys.argv[1])
    print(f"VIEW {d['name']}: {len(d['footprints'])} footprints, {len(d['tracks'])} tracks, "
          f"{len(d['vias'])} vias, {len(d['zones'])} zone layers")
