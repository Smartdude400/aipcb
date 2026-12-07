"""Create or update boards/<board>/<board>.kicad_pcb from build/<board>/netlist.json.

Runs inside KiCad's bundled Python (needs pcbnew). Called by tools/build.py.

Sync rules (keyed by reference designator):
  * new part            -> footprint added, parked in a grid below the board outline
  * footprint changed   -> footprint swapped, position/rotation/side kept
  * part removed        -> footprint deleted
  * every pad           -> net set from the netlist (pads with no connection get no net)
  * tracks, vias, zones, outline and existing positions are left alone
"""

import json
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


def has_outline(board):
    return any(d.GetLayer() == pcbnew.Edge_Cuts for d in board.GetDrawings())


def add_outline(board, w, h):
    s = pcbnew.PCB_SHAPE(board)
    s.SetShape(pcbnew.SHAPE_T_RECT)
    s.SetLayer(pcbnew.Edge_Cuts)
    s.SetStart(pcbnew.VECTOR2I_MM(*ORIGIN))
    s.SetEnd(pcbnew.VECTOR2I_MM(ORIGIN[0] + w, ORIGIN[1] + h))
    s.SetWidth(MM(0.1))
    board.Add(s)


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

    if pcb_path.exists():
        board = pcbnew.LoadBoard(str(pcb_path))
        created = False
    else:
        board = pcbnew.NewBoard(str(pcb_path))
        apply_rules(board)
        created = True
    if not paths["pro"].exists():
        shutil.copy(KICAD_SHARE / "template" / "kicad.kicad_pro", paths["pro"])
    write_project_fp_table(paths["dir"])

    cfg = data.get("board") or {}
    if not has_outline(board) and cfg.get("width") and cfg.get("height"):
        add_outline(board, cfg["width"], cfg["height"])

    existing = {fp.GetReference(): fp for fp in board.GetFootprints()}
    wanted = {p["ref"]: p for p in data["parts"]}
    parker = Parker(board, cfg.get("height"))
    nets = {}
    added, swapped, removed = [], [], []

    for ref in sorted(set(existing) - set(wanted)):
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

    board.BuildConnectivity()
    pcbnew.SaveBoard(str(pcb_path), board)
    export_board(name, board)  # refresh build/<board>/view.json for the Studio app
    print(
        f"SYNC {pcb_path.name}: {'created' if created else 'updated'}; "
        f"added {added or '-'}, swapped {swapped or '-'}, removed {removed or '-'}"
        + (f"; placed {len(placed)} from PLACEMENT" if placed else "")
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
