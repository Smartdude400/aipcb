"""Create or update boards/<board>/<board>.kicad_pcb from build/<board>/netlist.json.

Runs inside KiCad's bundled Python (needs pcbnew). Called by tools/build.py.

Sync rules (keyed by reference designator):
  * new part            -> footprint added, parked in a grid below the board outline
  * footprint changed   -> footprint swapped, position/rotation/side kept
  * part removed        -> footprint deleted
  * every pad           -> net set from the netlist (pads with no connection get no net)
  * tracks, vias, zones and existing positions are left alone
  * BOARD draws the outline (shape, size, rounded corners, holes, cutouts) and SILKSCREEN the board's own
    silkscreen and copper art. Both live in KiCad groups named "aipcb-outline:<hash>" / "aipcb-silkscreen:<hash>"
    and are redrawn when the spec changes. An outline drawn by hand in KiCad (not in the group) is left alone.
  * LABELS sets size and visibility of the reference designators.
  * RULES / NETCLASSES go into the .kicad_pro (KiCad keeps design rules and net classes there, not in the board).
  * POURS become copper zones named "aipcb:<net>:<layer>:<hash>", replaced when their spec changes.
  * BOARD holes become non-plated drill holes: footprints MH1, MH2, ... marked with the field aipcb=hole.
  * The drill/place origin is set to the outline's bottom-left corner (fab files are exported from it).
"""

import fnmatch
import hashlib
import json
import math
import os
import shutil
import sys
from pathlib import Path

import pcbnew

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import KICAD_SHARE, LOCAL_FOOTPRINTS, board_paths, footprint_dir  # noqa: E402
from kicad_view import export_board  # noqa: E402

MM = pcbnew.FromMM
ORIGIN = (100.0, 100.0)  # board top-left in mm (keeps the board on the KiCad page)

# JLCPCB standard 2-layer capabilities, with a little margin.
RULES = {
    "m_MinClearance": 0.15,
    "m_TrackMinWidth": 0.15,
    "m_ViasMinSize": 0.5,
    "m_MinThroughDrill": 0.3,
    "m_ViasMinAnnularWidth": 0.13,
    "m_HoleClearance": 0.25,
    "m_HoleToHoleMin": 0.5,
    "m_CopperEdgeClearance": 0.3,
    "m_SilkClearance": 0.0,
}


DEFAULT_CLASS = {"track": 0.2, "clearance": 0.15, "via": 0.6, "drill": 0.3}
CLASS_KEYS = {"track": "track_width", "clearance": "clearance", "via": "via_diameter", "drill": "via_drill",
              "diff_width": "diff_pair_width", "diff_gap": "diff_pair_gap"}
MIN_KEYS = {"min_track": "min_track_width", "min_clearance": "min_clearance", "min_via": "min_via_diameter",
            "min_drill": "min_through_hole_diameter", "edge_clearance": "min_copper_edge_clearance",
            "min_annular": "min_via_annular_width", "hole_clearance": "min_hole_clearance"}


def sync_project_rules(pro_path, rules, netclasses):
    """Write RULES (default net class + board minimums) and NETCLASSES (+ their net patterns) into the .kicad_pro.
    Without RULES the default class gets DEFAULT_CLASS. Without NETCLASSES, classes made in KiCad are kept.
    Returns a note, or ''."""
    pro = json.loads(pro_path.read_text(encoding="utf-8"))

    def managed(d):
        ns_ = d.get("net_settings", {})
        classes_ = sorted(ns_.get("classes") or [], key=lambda c: c.get("name", ""))  # KiCad sorts them by name
        return json.dumps([classes_, ns_.get("netclass_patterns"),
                           d.get("board", {}).get("design_settings", {}).get("rules")], sort_keys=True)

    before = managed(pro)
    ns = pro.setdefault("net_settings", {})
    classes = ns.setdefault("classes", [])
    default = next((c for c in classes if c.get("name") == "Default"), None)
    if default is None:
        default = {"name": "Default", "priority": 2147483647}
        classes.insert(0, default)
    rules = rules or {}
    for k, v in {**DEFAULT_CLASS, **{k: v for k, v in rules.items() if k in CLASS_KEYS}}.items():
        default[CLASS_KEYS[k]] = float(v)
    dr = pro.setdefault("board", {}).setdefault("design_settings", {}).setdefault("rules", {})
    for k, v in rules.items():
        if k in MIN_KEYS:
            dr[MIN_KEYS[k]] = float(v)
    if netclasses is not None:
        keep = [c for c in classes if c.get("name") == "Default"]
        patterns = []
        for prio, (name, spec) in enumerate(netclasses.items()):
            c = {k: v for k, v in default.items() if k not in ("name", "priority")}
            c.update({"name": name, "priority": prio})
            for k, v in spec.items():
                if k in CLASS_KEYS:
                    c[CLASS_KEYS[k]] = float(v)
            keep.append(c)
            patterns += [{"netclass": name, "pattern": str(n)} for n in spec.get("nets", [])]
        ns["classes"] = keep
        ns["netclass_patterns"] = patterns
    if managed(pro) == before:
        return ""
    pro_path.write_text(json.dumps(pro, indent=2) + "\n", encoding="utf-8")
    return "design rules / net classes updated"


def apply_rules(board):
    ds = board.GetDesignSettings()
    for attr, mm in RULES.items():
        if hasattr(ds, attr):
            setattr(ds, attr, MM(mm))
    nc = ds.m_NetSettings.GetDefaultNetclass()
    nc.SetClearance(MM(0.2))
    nc.SetTrackWidth(MM(0.25))
    nc.SetViaDiameter(MM(0.6))
    nc.SetViaDrill(MM(0.3))


def load_fp(fpid):
    lib, _, name = fpid.partition(":")
    fp = pcbnew.FootprintLoad(str(footprint_dir(lib)), name)
    if fp is None:
        raise SystemExit(f"Footprint '{name}' not found in library '{lib}'")
    fp.SetFPID(pcbnew.LIB_ID(lib, name))  # FootprintLoad leaves the library nickname empty
    return fp


def same_fpid(fp, fpid):
    have = fp.GetFPIDAsString()
    return have == fpid or (":" not in have and have == fpid.partition(":")[2])


OUTLINE_GROUP = "aipcb-outline"
SILK_GROUP = "aipcb-silkscreen"


def spec_hash(spec):
    return hashlib.sha1(json.dumps(spec, sort_keys=True, default=str).encode()).hexdigest()[:10]


def find_group(board, prefix):
    for g in board.Groups():
        n = g.GetName()
        if n == prefix or n.startswith(prefix + ":"):
            return g
    return None


def clear_group(board, g):
    for item in list(g.GetItems()):
        g.RemoveItem(item)
        board.Delete(item)
    board.Delete(g)


def new_group(board, name, items):
    g = pcbnew.PCB_GROUP(board)
    g.SetName(name)
    board.Add(g)
    for it in items:
        g.AddItem(it)
    return g


def edge_items(board):
    return [d for d in board.GetDrawings() if d.GetLayer() == pcbnew.Edge_Cuts]


def outline_is_managed(board):
    """True if the board has no outline, or only the one aipcb drew (its group, or an old single rectangle)."""
    items = edge_items(board)
    if not items:
        return True
    g = find_group(board, OUTLINE_GROUP)
    if g is not None:
        ids = {it.m_Uuid.AsString() for it in g.GetItems()}
        return all(it.m_Uuid.AsString() in ids for it in items)
    return len(items) == 1 and items[0].GetClass() == "PCB_SHAPE" and items[0].GetShape() == pcbnew.SHAPE_T_RECT


def _shape(board, kind, layer, width, fill=False):
    s = pcbnew.PCB_SHAPE(board)
    s.SetShape(kind)
    s.SetLayer(layer)
    s.SetWidth(MM(width))
    if fill:
        s.SetFilled(True)
    return s


def segment(board, layer, a, b, width):
    s = _shape(board, pcbnew.SHAPE_T_SEGMENT, layer, width)
    s.SetStart(pcbnew.VECTOR2I_MM(*a))
    s.SetEnd(pcbnew.VECTOR2I_MM(*b))
    return s


def arc(board, layer, start, mid, end, width):
    s = _shape(board, pcbnew.SHAPE_T_ARC, layer, width)
    s.SetArcGeometry(pcbnew.VECTOR2I_MM(*start), pcbnew.VECTOR2I_MM(*mid), pcbnew.VECTOR2I_MM(*end))
    return s


def circle(board, layer, c, r, width, fill=False):
    s = _shape(board, pcbnew.SHAPE_T_CIRCLE, layer, width, fill)
    s.SetCenter(pcbnew.VECTOR2I_MM(*c))
    s.SetEnd(pcbnew.VECTOR2I_MM(c[0] + r, c[1]))
    return s


def polygon(board, layer, pts, width, fill):
    s = _shape(board, pcbnew.SHAPE_T_POLY, layer, width, fill)
    s.SetPolyPoints([pcbnew.VECTOR2I_MM(*p) for p in pts])
    return s


def rounded_rect(board, layer, x0, y0, x1, y1, r, width):
    """Rectangle with arc corners (r = 0 gives sharp corners), as separate edges."""
    r = max(0.0, min(r, (x1 - x0) / 2, (y1 - y0) / 2))
    if r == 0:
        pts = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
        return [segment(board, layer, pts[i], pts[(i + 1) % 4], width) for i in range(4)]
    k = r * (1 - math.sqrt(0.5))
    items = [
        segment(board, layer, (x0 + r, y0), (x1 - r, y0), width),
        segment(board, layer, (x1, y0 + r), (x1, y1 - r), width),
        segment(board, layer, (x1 - r, y1), (x0 + r, y1), width),
        segment(board, layer, (x0, y1 - r), (x0, y0 + r), width),
        arc(board, layer, (x1 - r, y0), (x1 - k, y0 + k), (x1, y0 + r), width),
        arc(board, layer, (x1, y1 - r), (x1 - k, y1 - k), (x1 - r, y1), width),
        arc(board, layer, (x0 + r, y1), (x0 + k, y1 - k), (x0, y1 - r), width),
        arc(board, layer, (x0, y0 + r), (x0 + k, y0 + k), (x0 + r, y0), width),
    ]
    return items


def outline_items(board, cfg, ox, oy):
    """Edge.Cuts items for BOARD. Coordinates are mm from the top-left of the outline's bounding box."""
    E, W = pcbnew.Edge_Cuts, 0.1
    shape = str(cfg.get("shape", "rect")).lower()
    items = []
    if shape in ("circle", "round"):
        d = float(cfg.get("diameter") or cfg.get("width"))
        items.append(circle(board, E, (ox + d / 2, oy + d / 2), d / 2, W))
    elif shape in ("polygon", "poly", "custom"):
        pts = [tuple(map(float, p)) for p in cfg["points"]]
        mx, my = min(p[0] for p in pts), min(p[1] for p in pts)
        pts = [(ox + x - mx, oy + y - my) for x, y in pts]
        items += [segment(board, E, pts[i], pts[(i + 1) % len(pts)], W) for i in range(len(pts))]
    else:
        w, h = float(cfg["width"]), float(cfg["height"])
        items += rounded_rect(board, E, ox, oy, ox + w, oy + h, float(cfg.get("corner_radius", 0) or 0), W)
    for cut in cfg.get("cutouts") or []:  # polygon cutouts: [[x, y], ...]
        pts = [(ox + float(x), oy + float(y)) for x, y in cut]
        items += [segment(board, E, pts[i], pts[(i + 1) % len(pts)], W) for i in range(len(pts))]
    return items


def sync_outline(board, cfg):
    """Draw or redraw the outline from BOARD. Returns a short note for the SYNC line, or ''."""
    if not cfg or not (cfg.get("width") or cfg.get("diameter") or cfg.get("points")):
        return ""
    if cfg.get("thickness"):
        board.GetDesignSettings().SetBoardThickness(MM(float(cfg["thickness"])))
    if not outline_is_managed(board):
        return "outline drawn in KiCad kept (BOARD shape not applied)"
    spec = {k: cfg.get(k) for k in ("shape", "width", "height", "diameter", "points", "corner_radius", "cutouts")}
    spec["v"] = 2  # holes are drill hits now, not outline circles
    name = f"{OUTLINE_GROUP}:{spec_hash(spec)}"
    g = find_group(board, OUTLINE_GROUP)
    if g is not None and g.GetName() == name:
        return ""
    ox, oy = board_origin(board) if edge_items(board) else ORIGIN
    if g is not None:
        clear_group(board, g)
    for it in edge_items(board):  # an old ungrouped rectangle
        board.Delete(it)
    items = outline_items(board, cfg, ox, oy)
    for it in items:
        board.Add(it)
    new_group(board, name, items)
    return "outline drawn"


HOLE_FIELD = "aipcb"


def hole_specs(cfg):
    out = []
    for hole in (cfg or {}).get("holes") or []:
        if isinstance(hole, dict):
            out.append((float(hole["at"][0]), float(hole["at"][1]), float(hole.get("d", 3.2)), hole.get("pad")))
        else:
            out.append((float(hole[0]), float(hole[1]), float(hole[2]) if len(hole) > 2 else 3.2, None))
    return out


def is_managed_hole(fp):
    return fp.HasField(HOLE_FIELD) and fp.GetFieldText(HOLE_FIELD) == "hole"


def sync_holes(board, cfg):
    """BOARD holes -> MH1.. footprints with one non-plated hole (a real drill hit, excluded from BOM and CPL).
    "pad": <diameter> makes it a plated hole with a copper ring on GND instead."""
    specs = hole_specs(cfg)
    old = [fp for fp in board.GetFootprints() if is_managed_hole(fp)]
    ox, oy = board_origin(board)
    want = [(round(ox + x, 4), round(oy + y, 4), d, pad) for x, y, d, pad in specs]
    have = sorted((round(pcbnew.ToMM(fp.GetPosition().x), 4), round(pcbnew.ToMM(fp.GetPosition().y), 4),
                   fp.GetFieldText("aipcb_d")) for fp in old)
    if have == sorted((x, y, f"{d}:{pad}:2") for x, y, d, pad in want):
        return ""
    for fp in old:
        board.Delete(fp)
    gnd = board.FindNet("GND")
    for i, (x, y, d, pad) in enumerate(want, 1):
        fp = pcbnew.FOOTPRINT(board)
        fp.SetReference(f"MH{i}")
        fp.SetValue(f"hole {d:g} mm")
        fp.Reference().SetVisible(False)
        fp.Value().SetVisible(False)
        fp.SetAttributes(pcbnew.FP_EXCLUDE_FROM_BOM | pcbnew.FP_EXCLUDE_FROM_POS_FILES | pcbnew.FP_BOARD_ONLY)
        p = pcbnew.PAD(fp)
        p.SetShape(pcbnew.PAD_SHAPE_CIRCLE)
        p.SetDrillShape(pcbnew.PAD_DRILL_SHAPE_CIRCLE)
        if pad:
            p.SetAttribute(pcbnew.PAD_ATTRIB_PTH)
            p.SetLayerSet(pcbnew.PAD.PTHMask())
            p.SetSize(pcbnew.VECTOR2I_MM(float(pad), float(pad)))
            p.SetNumber("1")
            if gnd is not None:
                p.SetNet(gnd)
        else:
            p.SetAttribute(pcbnew.PAD_ATTRIB_NPTH)
            p.SetLayerSet(pcbnew.PAD.UnplatedHoleMask())
            p.SetSize(pcbnew.VECTOR2I_MM(d, d))
        p.SetDrillSize(pcbnew.VECTOR2I_MM(d, d))
        fp.Add(p)
        cy = pcbnew.PCB_SHAPE(fp)  # courtyard: keeps parts and tracks away from the screw head
        cy.SetShape(pcbnew.SHAPE_T_CIRCLE)
        cy.SetLayer(pcbnew.F_CrtYd)
        cy.SetCenter(pcbnew.VECTOR2I_MM(0, 0))
        cy.SetEnd(pcbnew.VECTOR2I_MM(max(d, float(pad or 0)) / 2 + 0.5, 0))
        cy.SetWidth(MM(0.05))
        fp.Add(cy)
        # fields first, all hidden on the fab layer: then they move with the footprint (a field added after
        # SetPosition stayed at the origin and blew up the bounding box) and never touch the silkscreen
        fp.SetField(HOLE_FIELD, "hole")
        fp.SetField("aipcb_d", f"{d}:{pad}:2")
        for f in fp.GetFields():
            f.SetVisible(False)
            f.SetLayer(pcbnew.F_Fab)
        board.Add(fp)
        fp.SetPosition(pcbnew.VECTOR2I_MM(x, y))
    return f"{len(want)} mounting hole(s) drawn" if want else "mounting holes removed"


def set_place_origin(board):
    """Drill/place origin at the outline's bottom-left: fab files then use positive coordinates from that corner."""
    ol = pcbnew.SHAPE_POLY_SET()
    if board.GetBoardPolygonOutlines(ol, False) and ol.OutlineCount():
        b = ol.BBox()
        board.GetDesignSettings().SetAuxOrigin(pcbnew.VECTOR2I(b.GetLeft(), b.GetBottom()))


# ---------------------------------------------------------------- copper pours
POUR_PREFIX = "aipcb:"
CONNECT = {"solid": pcbnew.ZONE_CONNECTION_FULL, "thermal": pcbnew.ZONE_CONNECTION_THERMAL,
           "tht_thermal": pcbnew.ZONE_CONNECTION_THT_THERMAL, "none": pcbnew.ZONE_CONNECTION_NONE}
POUR_LAYERS = {"top": pcbnew.F_Cu, "bottom": pcbnew.B_Cu, "f.cu": pcbnew.F_Cu, "b.cu": pcbnew.B_Cu}


def pour_layers(spec):
    names = spec.get("layers") or [spec.get("layer", "both")]
    if names == ["both"] or names == "both":
        names = ["top", "bottom"]
    return [str(n).lower() for n in names]


def make_zone(board, net, layer, pts_mm, spec, name):
    z = pcbnew.ZONE(board)
    z.SetLayer(layer)
    z.SetNet(net)
    z.SetZoneName(name)
    z.SetMinThickness(MM(float(spec.get("min_width", 0.2))))
    z.SetLocalClearance(MM(float(spec.get("clearance", 0.25))))
    z.SetThermalReliefGap(MM(0.3))
    z.SetThermalReliefSpokeWidth(MM(float(spec.get("spoke", 0.5))))
    # solid on SMD pads, thermal reliefs only on through-hole pads: avoids "starved thermal" DRC errors
    z.SetPadConnection(CONNECT.get(str(spec.get("connect", "tht_thermal")).lower(), pcbnew.ZONE_CONNECTION_THT_THERMAL))
    z.SetAssignedPriority(int(spec.get("priority", 0)))
    z.SetIslandRemovalMode(pcbnew.ISLAND_REMOVAL_MODE_ALWAYS)
    o = z.Outline()
    o.NewOutline()
    for x, y in pts_mm:
        o.Append(MM(x), MM(y))
    return z


def sync_pours(board, pours):
    """POURS: [{"net": "GND", "layers": ["top", "bottom"]}, {"net": "V+", "layer": "top", "area": [x1, y1, x2, y2],
    "connect": "solid", "priority": 1, "clearance": 0.3, "stitch": 4}]. The whole board when no area/points.
    Zones made by hand in KiCad (no "aipcb:" name) are left alone."""
    if pours is None:
        return ""
    ox, oy = board_origin(board)
    bb = board.GetBoardEdgesBoundingBox()
    whole = [(pcbnew.ToMM(bb.GetLeft()), pcbnew.ToMM(bb.GetTop())), (pcbnew.ToMM(bb.GetRight()), pcbnew.ToMM(bb.GetTop())),
             (pcbnew.ToMM(bb.GetRight()), pcbnew.ToMM(bb.GetBottom())), (pcbnew.ToMM(bb.GetLeft()), pcbnew.ToMM(bb.GetBottom()))]
    wanted = {}
    for spec in pours:
        for lname in pour_layers(spec):
            layer = POUR_LAYERS.get(lname)
            if layer is None:
                raise SystemExit(f"POURS: unknown layer {lname!r} (use top, bottom or both)")
            if spec.get("points"):
                pts = [(ox + float(x), oy + float(y)) for x, y in spec["points"]]
            elif spec.get("area"):
                x1, y1, x2, y2 = map(float, spec["area"])
                pts = [(ox + x1, oy + y1), (ox + x2, oy + y1), (ox + x2, oy + y2), (ox + x1, oy + y2)]
            else:
                pts = whole
            name = f"{POUR_PREFIX}{spec['net']}:{lname}:{spec_hash({**spec, 'pts': pts})}"
            wanted[name] = (spec, layer, pts)
    current = {z.GetZoneName(): z for z in board.Zones() if z.GetZoneName().startswith(POUR_PREFIX)}
    removed = [n for n in current if n not in wanted]
    for n in removed:
        board.Delete(current[n])
    added = 0
    for name, (spec, layer, pts) in wanted.items():
        if name in current:
            continue
        net = board.FindNet(str(spec["net"]))
        if net is None:
            raise SystemExit(f"POURS: no net named {spec['net']} in the circuit")
        board.Add(make_zone(board, net, layer, pts, spec, name))
        added += 1
    if not added and not removed:
        return ""
    return f"pours: {added} added, {len(removed)} removed"


SIDE_LAYERS = {"top": "F.SilkS", "bottom": "B.SilkS", "front": "F.SilkS", "back": "B.SilkS"}
LAYER_ALIASES = {
    "f.silks": pcbnew.F_SilkS, "f.silkscreen": pcbnew.F_SilkS, "b.silks": pcbnew.B_SilkS, "b.silkscreen": pcbnew.B_SilkS,
    "f.cu": pcbnew.F_Cu, "b.cu": pcbnew.B_Cu, "f.mask": pcbnew.F_Mask, "b.mask": pcbnew.B_Mask,
    "f.fab": pcbnew.F_Fab, "b.fab": pcbnew.B_Fab,
}


def layer_id(board, name):
    lid = LAYER_ALIASES.get(str(name).lower())
    if lid is None:
        lid = board.GetLayerID(str(name))
    if lid is None or lid < 0:
        raise SystemExit(f"SILKSCREEN: unknown layer {name} (use F.SilkS, B.SilkS, F.Cu, B.Cu, F.Mask, B.Mask, F.Fab, B.Fab)")
    return lid


def silk_items(board, specs, ox, oy):
    """SILKSCREEN entries -> board items. Coordinates are mm from the board's top-left corner.

    {"text": "v1.0", "at": [x, y], "size": 1.0, "thickness": 0.15, "rot": 0, "side": "top", "bold": False,
     "justify": "center"}                       # text; "layer": "F.Cu" for copper text
    {"line": [[x, y], [x, y], ...], "width": 0.15}       # polyline
    {"rect": [x0, y0, x1, y1], "width": 0.15, "fill": False, "radius": 0}
    {"circle": [cx, cy, r], "width": 0.15, "fill": False}
    {"poly": [[x, y], ...], "fill": True}                # logos and shapes
    """
    out = []
    for sp in specs:
        side = str(sp.get("side", "top")).lower()
        lname = sp.get("layer") or SIDE_LAYERS.get(side, "F.SilkS")
        layer = layer_id(board, lname)
        back = pcbnew.IsBackLayer(layer)
        w = float(sp.get("width", 0.15))
        fill = bool(sp.get("fill", False))
        P = lambda p: (ox + float(p[0]), oy + float(p[1]))  # noqa: E731
        if "text" in sp:
            t = pcbnew.PCB_TEXT(board)
            t.SetText(str(sp["text"]))
            t.SetLayer(layer)
            size = float(sp.get("size", 1.0))
            t.SetTextSize(pcbnew.VECTOR2I(MM(size), MM(size)))
            t.SetTextThickness(MM(float(sp.get("thickness", max(0.1, size * 0.15)))))
            t.SetBold(bool(sp.get("bold", False)))
            t.SetTextAngle(pcbnew.EDA_ANGLE(float(sp.get("rot", 0)), pcbnew.DEGREES_T))
            just = str(sp.get("justify", "center")).lower()
            t.SetHorizJustify({"left": pcbnew.GR_TEXT_H_ALIGN_LEFT, "right": pcbnew.GR_TEXT_H_ALIGN_RIGHT}.get(
                just, pcbnew.GR_TEXT_H_ALIGN_CENTER))
            t.SetMirrored(back)
            t.SetPosition(pcbnew.VECTOR2I_MM(*P(sp["at"])))
            out.append(t)
        elif "line" in sp:
            pts = [P(p) for p in sp["line"]]
            out += [segment(board, layer, pts[i], pts[i + 1], w) for i in range(len(pts) - 1)]
        elif "rect" in sp:
            x0, y0 = P(sp["rect"][:2])
            x1, y1 = P(sp["rect"][2:4])
            if fill:
                out.append(polygon(board, layer, [(x0, y0), (x1, y0), (x1, y1), (x0, y1)], w, True))
            else:
                out += rounded_rect(board, layer, x0, y0, x1, y1, float(sp.get("radius", 0)), w)
        elif "circle" in sp:
            cx, cy, r = sp["circle"]
            out.append(circle(board, layer, P((cx, cy)), float(r), w, fill))
        elif "poly" in sp:
            out.append(polygon(board, layer, [P(p) for p in sp["poly"]], w, sp.get("fill", True)))
        else:
            raise SystemExit(f"SILKSCREEN: don't know how to draw {sp}")
    return out


def sync_silkscreen(board, specs):
    g = find_group(board, SILK_GROUP)
    specs = specs or []
    name = f"{SILK_GROUP}:{spec_hash(specs)}"
    if g is not None and g.GetName() == name:
        return ""
    if g is not None:
        clear_group(board, g)
    if not specs:
        return "silkscreen cleared" if g is not None else ""
    ox, oy = board_origin(board)
    items = silk_items(board, specs, ox, oy)
    for it in items:
        board.Add(it)
    new_group(board, name, items)
    return f"silkscreen {len(specs)} items"


def apply_labels(board, labels):
    """LABELS = {"size": 0.8, "thickness": 0.12, "hide": ["C*", "R*"] or True, "values": False}"""
    if not labels:
        return
    hide = labels.get("hide", False)
    for fp in board.GetFootprints():
        ref = fp.Reference()
        if labels.get("size"):
            sz = float(labels["size"])
            ref.SetTextSize(pcbnew.VECTOR2I(MM(sz), MM(sz)))
            ref.SetTextThickness(MM(float(labels.get("thickness", max(0.08, sz * 0.15)))))
        if isinstance(hide, bool):
            hidden = hide
        else:
            hidden = any(fnmatch.fnmatch(fp.GetReference(), pat) for pat in hide)
        ref.SetVisible(not hidden)


def get_net(board, name, cache):
    if name not in cache:
        net = board.FindNet(name)
        if net is None:
            net = pcbnew.NETINFO_ITEM(board, name)
            board.Add(net)
        cache[name] = net
    return cache[name]


def set_field(fp, key, value):
    if not value:
        return
    new = not fp.HasField(key)
    fp.SetField(key, value)
    if new:
        f = fp.GetField(key)
        f.SetVisible(False)
        f.SetLayer(pcbnew.F_Fab)


class Parker:
    """Places new footprints in rows below the board so they never land on top of placed parts."""

    def __init__(self, board, height):
        bbox = board.GetBoardEdgesBoundingBox()
        if bbox.GetWidth() > 0:
            self.x0 = pcbnew.ToMM(bbox.GetLeft())
            self.y = pcbnew.ToMM(bbox.GetBottom()) + 8
        else:
            self.x0, self.y = ORIGIN[0], ORIGIN[1] + (height or 0) + 8
        self.x, self.row_h, self.max_w = self.x0, 0.0, 120.0

    def place(self, fp):
        bb = fp.GetBoundingBox(False)
        w, h = pcbnew.ToMM(bb.GetWidth()) + 2, pcbnew.ToMM(bb.GetHeight()) + 2
        if self.x + w > self.x0 + self.max_w:
            self.x, self.y, self.row_h = self.x0, self.y + self.row_h, 0.0
        fp.SetPosition(pcbnew.VECTOR2I_MM(self.x + w / 2, self.y + h / 2))
        self.x += w
        self.row_h = max(self.row_h, h)


def ensure_global_lib_tables():
    """Install KiCad's default library tables if missing (what KiCad's first-run wizard does)."""
    import os

    cfg = Path(os.environ["APPDATA"]) / "kicad" / "10.0"
    cfg.mkdir(parents=True, exist_ok=True)
    for table in ("fp-lib-table", "sym-lib-table"):
        if not (cfg / table).exists():
            shutil.copy(KICAD_SHARE / "template" / table, cfg / table)
            print(f"Installed default KiCad {table} in {cfg}")


def write_project_fp_table(board_dir):
    """List project-local footprint libraries (libs/footprints/*.pretty) for this board's KiCad project."""
    libs = sorted(LOCAL_FOOTPRINTS.glob("*.pretty")) if LOCAL_FOOTPRINTS.is_dir() else []
    table = board_dir / "fp-lib-table"
    if not libs:
        return
    rows = "".join(
        f'  (lib (name "{p.stem}")(type "KiCad")(uri "${{KIPRJMOD}}/{Path(os.path.relpath(p, board_dir)).as_posix()}")'
        f'(options "")(descr "project library"))\n'
        for p in libs
    )
    table.write_text(f"(fp_lib_table\n  (version 7)\n{rows})\n", encoding="utf-8")


def main():
    ensure_global_lib_tables()
    name = sys.argv[1]
    paths = board_paths(name)
    data = json.loads(paths["netlist_json"].read_text(encoding="utf-8"))
    pcb_path = paths["pcb"]

    # the project file holds design rules and net classes; write it before KiCad loads the board with it
    paths["dir"].mkdir(parents=True, exist_ok=True)
    if not paths["pro"].exists():
        shutil.copy(KICAD_SHARE / "template" / "kicad.kicad_pro", paths["pro"])
    rule_note = sync_project_rules(paths["pro"], data.get("rules"), data.get("netclasses"))
    write_project_fp_table(paths["dir"])
    if pcb_path.exists():
        board = pcbnew.LoadBoard(str(pcb_path))
        created = False
    else:
        board = pcbnew.NewBoard(str(pcb_path))
        apply_rules(board)
        created = True

    cfg = data.get("board") or {}
    notes = [n for n in [rule_note, sync_outline(board, cfg)] if n]

    existing = {fp.GetReference(): fp for fp in board.GetFootprints()}
    wanted = {p["ref"]: p for p in data["parts"]}
    parker = Parker(board, cfg.get("height"))
    nets = {}
    added, swapped, removed = [], [], []

    for ref in sorted(set(existing) - set(wanted)):
        if is_managed_hole(existing[ref]):
            continue
        board.Remove(existing[ref])
        removed.append(ref)

    for ref, part in wanted.items():
        fp = existing.get(ref)
        if fp is not None and not same_fpid(fp, part["footprint"]):
            new = load_fp(part["footprint"])
            new.SetPosition(fp.GetPosition())
            if fp.IsFlipped():
                new.Flip(new.GetPosition(), pcbnew.FLIP_DIRECTION_TOP_BOTTOM)
            new.SetOrientation(fp.GetOrientation())
            board.Remove(fp)
            fp = new
            board.Add(fp)
            swapped.append(ref)
        elif fp is None:
            fp = load_fp(part["footprint"])
            fp.SetReference(ref)
            board.Add(fp)
            parker.place(fp)
            added.append(ref)

        fp.SetReference(ref)
        fp.SetValue(part["value"])
        set_field(fp, "LCSC", part.get("lcsc"))
        set_field(fp, "MPN", part.get("mpn"))
        fp.SetDNP(bool(part.get("dnp")))

        pad_nums = set()
        for pad in fp.Pads():
            num = pad.GetNumber()
            pad_nums.add(num)
            net_name = part["pins"].get(num)
            if net_name:
                pad.SetNet(get_net(board, net_name, nets))
            elif pad.GetAttribute() in (pcbnew.PAD_ATTRIB_PTH, pcbnew.PAD_ATTRIB_SMD) and num:
                pad.SetNetCode(0)
        missing = sorted(set(part["pins"]) - pad_nums)
        if missing:
            print(f"WARNING: {ref} ({part['footprint']}) has no pad(s) {missing} for connected pin(s)")

    placed = apply_placement(board, data.get("placement") or {}) if "--place" in sys.argv else []
    notes += [n for n in [sync_silkscreen(board, data.get("silkscreen"))] if n]
    board.BuildConnectivity()
    notes += [n for n in [sync_holes(board, cfg), sync_pours(board, data.get("pours"))] if n]
    set_place_origin(board)
    apply_labels(board, data.get("labels"))

    board.BuildConnectivity()
    pcbnew.SaveBoard(str(pcb_path), board)
    export_board(name, board)  # refresh build/<board>/view.json for the Studio app
    print(
        f"SYNC {pcb_path.name}: {'created' if created else 'updated'}; "
        f"added {added or '-'}, swapped {swapped or '-'}, removed {removed or '-'}"
        + (f"; placed {len(placed)} from PLACEMENT" if placed else "")
        + "".join(f"; {n}" for n in notes)
    )


def board_origin(board):
    """Top-left of the board outline shape itself (the edge-cuts bounding box adds half the line width)."""
    ol = pcbnew.SHAPE_POLY_SET()
    if board.GetBoardPolygonOutlines(ol, False) and ol.OutlineCount():
        b = ol.BBox()
        return pcbnew.ToMM(b.GetLeft()), pcbnew.ToMM(b.GetTop())
    return ORIGIN


def apply_placement(board, placement):
    """PLACEMENT entries: ref -> [x, y] or [x, y, rot] or [x, y, rot, "bottom"], mm from board top-left."""
    ox, oy = board_origin(board)
    done = []
    for ref, spec in placement.items():
        fp = board.FindFootprintByReference(ref)
        if fp is None:
            print(f"WARNING: PLACEMENT refers to unknown part {ref}")
            continue
        x, y = spec[0], spec[1]
        rot = spec[2] if len(spec) > 2 else 0
        bottom = len(spec) > 3 and str(spec[3]).lower().startswith("b")
        if fp.IsFlipped() != bottom:
            fp.Flip(fp.GetPosition(), pcbnew.FLIP_DIRECTION_TOP_BOTTOM)
        fp.SetPosition(pcbnew.VECTOR2I_MM(ox + x, oy + y))
        fp.SetOrientationDegrees(rot)
        done.append(ref)
    return done


if __name__ == "__main__":
    main()
