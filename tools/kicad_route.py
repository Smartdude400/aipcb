"""Autoroute a board with Freerouting. Runs inside KiCad's bundled Python (needs pcbnew).

Called by tools/autoroute.py:  <kicad python> kicad_route.py <board> [--clean] [--pour NET[,NET]] [--passes N]

Steps: optional rip-up -> optional copper pours -> export Specctra .dsn -> freerouting-cli -> import .ses
-> fill zones -> stitching vias for POURS with "stitch" -> fill -> save. A copy of the board before routing is kept
as build/<board>/pre_route.kicad_pcb.
"""

import argparse
import json
import shutil
import subprocess
import sys
import time
from pathlib import Path

import math

import pcbnew

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import FREEROUTING_CLI as FREEROUTING  # noqa: E402
from common import board_paths  # noqa: E402
from kicad_view import export_board  # noqa: E402

MM = pcbnew.FromMM


def rip_up(board):
    n = 0
    for t in list(board.GetTracks()):  # tracks, arcs and vias
        board.Delete(t)  # Remove() leaves the board inconsistent; Zones() then segfaults
        n += 1
    return n


def add_pour(board, net_name, layers=(pcbnew.F_Cu, pcbnew.B_Cu)):
    net = board.FindNet(net_name)
    if net is None:
        raise SystemExit(f"--pour: no net named {net_name}")
    existing = {(z.GetNetname(), z.GetLayer()) for z in board.Zones()}
    bbox = board.GetBoardEdgesBoundingBox()
    if bbox.GetWidth() <= 0:
        raise SystemExit("--pour needs a board outline")
    added = []
    for layer in layers:
        if (net_name, layer) in existing:
            continue
        z = pcbnew.ZONE(board)
        z.SetLayer(layer)
        z.SetNet(net)
        z.SetZoneName(f"{net_name}_{board.GetLayerName(layer)}")
        z.SetMinThickness(MM(0.2))
        z.SetLocalClearance(MM(0.25))
        z.SetThermalReliefGap(MM(0.3))
        z.SetThermalReliefSpokeWidth(MM(0.4))
        z.SetPadConnection(pcbnew.ZONE_CONNECTION_THT_THERMAL)  # solid on SMD pads: no starved thermals
        z.SetIslandRemovalMode(pcbnew.ISLAND_REMOVAL_MODE_ALWAYS)
        z.SetAssignedPriority(0)
        o = z.Outline()
        o.NewOutline()
        for x, y in ((bbox.GetLeft(), bbox.GetTop()), (bbox.GetRight(), bbox.GetTop()),
                     (bbox.GetRight(), bbox.GetBottom()), (bbox.GetLeft(), bbox.GetBottom())):
            o.Append(x, y)
        board.Add(z)
        added.append(board.GetLayerName(layer))
    return added


def stitch(board, net_name, pitch, via=0.6, drill=0.3):
    """Vias on a grid wherever the net's filled pour covers the spot on both copper layers with room to spare.
    Joins top and bottom pours and removes islands. Skips spots near existing vias of any net and spots on
    silkscreen (text and lines on either side: the fab clips silkscreen over via holes)."""
    zones = [z for z in board.Zones() if z.GetNetname() == net_name and z.IsFilled()]
    top = [z.GetFilledPolysList(pcbnew.F_Cu) for z in zones if z.GetLayer() == pcbnew.F_Cu]
    bot = [z.GetFilledPolysList(pcbnew.B_Cu) for z in zones if z.GetLayer() == pcbnew.B_Cu]
    if not top or not bot:
        return 0
    net = board.FindNet(net_name)
    r = MM(via / 2 + 0.15)  # the whole via plus a margin must sit in copper on both layers
    ring = [(int(r * math.cos(a * math.pi / 4)), int(r * math.sin(a * math.pi / 4))) for a in range(8)]

    def covered(polys, x, y):
        return any(all(ps.Contains(pcbnew.VECTOR2I(x + dx, y + dy)) for dx, dy in ring + [(0, 0)]) for ps in polys)

    existing = [v.GetPosition() for v in board.GetTracks() if v.GetClass() == "PCB_VIA"]
    silk_layers = (pcbnew.F_SilkS, pcbnew.B_SilkS)
    silk = [d for d in board.GetDrawings() if d.GetLayer() in silk_layers]
    for fp in board.GetFootprints():
        silk += [g for g in fp.GraphicalItems() if g.GetLayer() in silk_layers]
        silk += [t for t in (fp.Reference(), fp.Value()) if t.IsVisible() and t.GetLayer() in silk_layers]
    clear = MM(via / 2 + 0.1)

    def on_silk(x, y):
        p = pcbnew.VECTOR2I(x, y)
        return any(d.HitTest(p, clear) for d in silk)
    bb = board.GetBoardEdgesBoundingBox()
    step, near = MM(pitch), MM(max(pitch * 0.6, 1.5))
    added = 0
    y = bb.GetTop() + step // 2
    while y < bb.GetBottom():
        x = bb.GetLeft() + step // 2
        while x < bb.GetRight():
            if covered(top, x, y) and covered(bot, x, y) and all(
                    abs(p.x - x) > near or abs(p.y - y) > near for p in existing) and not on_silk(x, y):
                v = pcbnew.PCB_VIA(board)
                v.SetPosition(pcbnew.VECTOR2I(x, y))
                v.SetWidth(MM(via))
                v.SetDrill(MM(drill))
                v.SetNet(net)
                board.Add(v)
                existing.append(v.GetPosition())
                added += 1
            x += step
        y += step

    # pieces of pour the grid missed (cut off by tracks): give each one a via on a finer grid, so it joins the
    # other layer instead of staying a separate island
    for polys in top + bot:
        for i in range(polys.OutlineCount()):
            piece = pcbnew.SHAPE_POLY_SET()
            piece.AddOutline(polys.Outline(i))
            if any(piece.Contains(v) for v in existing):
                continue
            pb = piece.BBox()
            fine = MM(0.5)
            done = False
            y = pb.GetTop() + fine
            while y < pb.GetBottom() and not done:
                x = pb.GetLeft() + fine
                while x < pb.GetRight():
                    if piece.Contains(pcbnew.VECTOR2I(x, y)) and covered(top, x, y) and covered(bot, x, y) and                             not on_silk(x, y):
                        v = pcbnew.PCB_VIA(board)
                        v.SetPosition(pcbnew.VECTOR2I(x, y))
                        v.SetWidth(MM(via))
                        v.SetDrill(MM(drill))
                        v.SetNet(net)
                        board.Add(v)
                        existing.append(v.GetPosition())
                        added += 1
                        done = True
                        break
                    x += fine
                y += fine
    return added


def fill_zones(board):
    if len(board.Zones()):
        pcbnew.ZONE_FILLER(board).Fill(board.Zones())


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("board")
    ap.add_argument("--clean", action="store_true", help="delete existing tracks and vias first")
    ap.add_argument("--pour", default="", help="comma-separated nets to pour on both copper layers, e.g. GND")
    ap.add_argument("--passes", type=int, default=100)
    a = ap.parse_args()

    if not FREEROUTING.exists():
        raise SystemExit(f"freerouting-cli not found at {FREEROUTING} (set FREEROUTING_CLI)")
    p = board_paths(a.board)
    p["build"].mkdir(parents=True, exist_ok=True)
    shutil.copy(p["pcb"], p["build"] / "pre_route.kicad_pcb")
    board = pcbnew.LoadBoard(str(p["pcb"]))

    if a.clean:
        print(f"ripped up {rip_up(board)} track/via items")
    for net in filter(None, (n.strip() for n in a.pour.split(","))):
        added = add_pour(board, net)
        print(f"pour {net}: {'added on ' + ', '.join(added) if added else 'already present'}")
    fill_zones(board)  # pours must be filled so the DSN carries their copper

    dsn, ses = p["build"] / f"{a.board}.dsn", p["build"] / f"{a.board}.ses"
    ses.unlink(missing_ok=True)
    if not pcbnew.ExportSpecctraDSN(board, str(dsn)):
        raise SystemExit("DSN export failed")

    t0 = time.time()
    log = p["build"] / "freerouting.log"
    res = subprocess.run(
        [str(FREEROUTING), "-de", str(dsn), "-do", str(ses), "-mp", str(a.passes)],
        capture_output=True, text=True, encoding="utf-8", errors="replace",
    )
    log.write_text(res.stdout + res.stderr, encoding="utf-8")
    if res.returncode != 0 or not ses.exists():
        tail = "\n".join((res.stdout + res.stderr).strip().splitlines()[-15:])
        raise SystemExit(f"freerouting failed (exit {res.returncode}); log: {log}\n{tail}")

    if not pcbnew.ImportSpecctraSES(board, str(ses)):
        raise SystemExit("SES import failed")
    fill_zones(board)
    pours = []
    if p["netlist_json"].exists():
        pours = json.loads(p["netlist_json"].read_text(encoding="utf-8")).get("pours") or []
    for spec in pours:
        if spec.get("stitch"):
            n = stitch(board, str(spec["net"]), float(spec["stitch"]))
            print(f"stitch {spec['net']}: {n} vias every {spec['stitch']} mm")
            if n:
                fill_zones(board)
    board.BuildConnectivity()
    pcbnew.SaveBoard(str(p["pcb"]), board)
    export_board(a.board, board)  # refresh build/<board>/view.json for the Studio app

    tracks = [t for t in board.GetTracks() if t.GetClass() != "PCB_VIA"]
    vias = [t for t in board.GetTracks() if t.GetClass() == "PCB_VIA"]
    length = sum(pcbnew.ToMM(t.GetLength()) for t in tracks)
    print(f"ROUTE {a.board}: {len(tracks)} segments ({length:.1f} mm), {len(vias)} vias in {time.time() - t0:.1f}s; "
          f"log {log.name}, backup pre_route.kicad_pcb")


if __name__ == "__main__":
    main()
