"""Edit a board by reference: query parts, move/rotate/flip/align them, remove tracks. Runs in KiCad's Python.

Called by tools/edit.py:  <kicad python> kicad_edit.py <board> <ops.json>
ops.json is a list of operations (coordinates in mm from the board outline's top-left corner, like PLACEMENT):
  {"op": "info", "refs": ["U1", "C2"]}                        parts with position, size, side, pads and nets
  {"op": "place", "ref": "C2", "at": [12, 8]}                 absolute position
  {"op": "place", "ref": "C2", "by": [-2, 0]}                 relative move
  {"op": "place", "ref": "C2", "rot": 90}                     absolute rotation (degrees, counter-clockwise)
  {"op": "place", "ref": "C2", "turn": 90}                    rotate by
  {"op": "place", "ref": "J2", "side": "bottom"}              flip to a side
  {"op": "flip", "ref": "J2"}                                 to the other side
  {"op": "place", "ref": "U1", "lock": true}                  lock or unlock (locked parts can't be moved)
  {"op": "align", "refs": ["R1", "R2", "R3"], "axis": "y"}     same y (or x) as the first ref
  {"op": "distribute", "refs": ["R1", "R2", "R3"], "axis": "x"} even spacing between the first and the last
  {"op": "unroute", "nets": ["VBUS"], "refs": ["C2"]}          delete tracks and vias of these nets / touching these parts
A "place" also deletes the tracks of the moved part's nets (they would be left dangling), unless "keep_tracks": true;
run the autoroute afterwards. Prints one JSON object: {"changes": [...], "placement": {ref: [x, y, rot, side]},
"warnings": [...], "info": [...]}.
"""

import json
import sys
from pathlib import Path

import pcbnew

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import board_paths  # noqa: E402
from kicad_sync import board_origin  # noqa: E402
from kicad_view import export_board  # noqa: E402

TO = pcbnew.ToMM


def r2(v):
    return round(float(v), 3)


class Board:
    def __init__(self, name):
        self.name = name
        self.path = board_paths(name)["pcb"]
        self.b = pcbnew.LoadBoard(str(self.path))
        self.ox, self.oy = board_origin(self.b)
        bb = self.b.GetBoardEdgesBoundingBox()
        self.size = (r2(TO(bb.GetWidth())), r2(TO(bb.GetHeight())))
        self.changes, self.warnings, self.placed, self.info = [], [], {}, []
        self.overlaps_before = {}  # ref -> refs it already overlapped before this edit

    def fp(self, ref):
        f = self.b.FindFootprintByReference(ref)
        if f is None:
            refs = sorted(x.GetReference() for x in self.b.GetFootprints())
            raise SystemExit(f"No part {ref} on the board. Parts: {', '.join(refs)}")
        return f

    def pos(self, f):
        p = f.GetPosition()
        return r2(TO(p.x) - self.ox), r2(TO(p.y) - self.oy)

    def courtyard(self, f):
        side = pcbnew.B_CrtYd if f.IsFlipped() else pcbnew.F_CrtYd
        bb = f.GetCourtyard(side).BBox() if f.GetCourtyard(side).OutlineCount() else f.GetBoundingBox(False)
        return bb

    def describe(self, f):
        x, y = self.pos(f)
        bb = self.courtyard(f)
        pads = {}
        for p in f.Pads():
            if p.GetNumber():
                pads[p.GetNumber()] = p.GetNetname() or None
        return {"ref": f.GetReference(), "value": f.GetValue(), "footprint": str(f.GetFPID().GetUniStringLibId()),
                "at": [x, y], "rot": r2(f.GetOrientationDegrees() % 360) + 0.0, "side": "bottom" if f.IsFlipped() else "top",
                "size": [r2(TO(bb.GetWidth())), r2(TO(bb.GetHeight()))], "locked": f.IsLocked(), "pads": pads}

    # ------------------------------------------------------------------ operations
    def op_info(self, o):
        refs = o.get("refs") or [f.GetReference() for f in self.b.GetFootprints()]
        self.info = [self.describe(self.fp(r)) for r in refs]

    def op_place(self, o):
        f = self.fp(o["ref"])
        if "lock" in o:
            f.SetLocked(bool(o["lock"]))
            self.changes.append(f"{o['ref']} {'locked' if o['lock'] else 'unlocked'}")
        moving = any(k in o for k in ("at", "by", "rot", "turn", "side"))
        if not moving:
            return
        if f.IsLocked():
            raise SystemExit(f"{o['ref']} is locked. Unlock it first with \"lock\": false.")
        before = self.describe(f)
        self.overlaps_before.setdefault(o["ref"], self.overlapping(f))
        # what moving breaks: the copper from its pads to the next pad, via or branch (found before it moves)
        attached = [] if o.get("keep_tracks") else self.pad_tracks(f)
        if "side" in o:
            bottom = str(o["side"]).lower().startswith("b")
            if f.IsFlipped() != bottom:
                f.Flip(f.GetPosition(), pcbnew.FLIP_DIRECTION_TOP_BOTTOM)
        x, y = self.pos(f)
        if "at" in o:
            x, y = float(o["at"][0]), float(o["at"][1])
        if "by" in o:
            x, y = x + float(o["by"][0]), y + float(o["by"][1])
        f.SetPosition(pcbnew.VECTOR2I_MM(self.ox + x, self.oy + y))
        if "rot" in o:
            f.SetOrientationDegrees(float(o["rot"]) % 360)
        if "turn" in o:
            f.SetOrientationDegrees((f.GetOrientationDegrees() + float(o["turn"])) % 360)
        after = self.describe(f)
        self.changes.append(f"{o['ref']}: ({before['at'][0]}, {before['at'][1]}) rot {before['rot']} {before['side']}"
                            f" -> ({after['at'][0]}, {after['at'][1]}) rot {after['rot']} {after['side']}")
        self.placed[o["ref"]] = [after["at"][0], after["at"][1], after["rot"], after["side"]]
        if attached:
            self.delete_tracks(attached, f"moved {o['ref']}")

    def op_flip(self, o):
        """To the other side."""
        f = self.fp(o["ref"])
        self.op_place({**o, "op": "place", "side": "top" if f.IsFlipped() else "bottom"})

    def op_align(self, o):
        refs = o["refs"]
        axis = o.get("axis", "y")
        first = self.pos(self.fp(refs[0]))
        for r in refs[1:]:
            x, y = self.pos(self.fp(r))
            at = [x, first[1]] if axis == "y" else [first[0], y]
            self.op_place({"ref": r, "at": at, "keep_tracks": o.get("keep_tracks", False)})

    def op_distribute(self, o):
        refs = o["refs"]
        if len(refs) < 3:
            raise SystemExit("distribute needs at least 3 parts")
        axis = o.get("axis", "x")
        i = 0 if axis == "x" else 1
        ps = [self.pos(self.fp(r)) for r in refs]
        a, b = ps[0][i], ps[-1][i]
        for k, r in enumerate(refs[1:-1], 1):
            at = list(ps[k])
            at[i] = r2(a + (b - a) * k / (len(refs) - 1))
            self.op_place({"ref": r, "at": at, "keep_tracks": o.get("keep_tracks", False)})

    def unroute(self, nets, why=""):
        nets = {n for n in nets if n}
        dead = [t for t in self.b.GetTracks() if t.GetNetname() in nets]
        for t in dead:
            self.b.Delete(t)  # Remove() leaves the board inconsistent
        if not dead and not why:
            self.changes.append(f"no tracks to remove on {', '.join(sorted(nets)) or '-'}")
        if dead:
            self.changes.append(f"removed {len(dead)} track/via items on {', '.join(sorted(nets))}" + (f" ({why})" if why else ""))

    def op_unroute(self, o):
        """Whole nets for "nets"; for "refs" only the tracks that run to the parts' pads."""
        nets = set(o.get("nets") or [])
        if nets:
            self.unroute(nets)
        for r in o.get("refs") or []:
            dead = self.pad_tracks(self.fp(r))
            if dead:
                self.delete_tracks(dead, f"connected to {r}")
            else:
                self.changes.append(f"no tracks run to {r}")

    def pad_tracks(self, f):
        """Track segments that run from the part's pads up to the next pad, via or branch: the copper that moving
        the part breaks. Pours and the rest of a net (GND, power) stay, so autoroute only redoes this part."""
        segs = [t for t in self.b.GetTracks() if t.GetClass() != "PCB_VIA"]
        vias = [t for t in self.b.GetTracks() if t.GetClass() == "PCB_VIA"]
        pads = [p for fp in self.b.GetFootprints() if fp.GetReference() != f.GetReference() for p in fp.Pads()]
        near = pcbnew.FromMM(0.001)

        def ends(t):
            return (t.GetStart(), t.GetEnd())

        def same(a, b):
            return abs(a.x - b.x) <= near and abs(a.y - b.y) <= near

        dead = set()
        for pad in f.Pads():
            code = pad.GetNetCode()
            if code <= 0:
                continue
            net = [i for i, t in enumerate(segs) if t.GetNetCode() == code]
            todo = [i for i in net if any(pad.HitTest(e) for e in ends(segs[i]))]
            while todo:
                i = todo.pop()
                if i in dead:
                    continue
                dead.add(i)
                for e in ends(segs[i]):
                    if pad.HitTest(e):
                        continue
                    if any(q.GetNetCode() == code and q.HitTest(e) for q in pads):
                        continue  # reached another part: stop
                    if any(v.GetNetCode() == code and v.HitTest(e) for v in vias):
                        continue  # a via: the rest of the net goes on from there
                    nxt = [j for j in net if j != i and j not in dead and any(same(e, x) for x in ends(segs[j]))]
                    if len(nxt) == 1:
                        todo.append(nxt[0])  # follow a single path; a branch point belongs to others too
        return [segs[i] for i in sorted(dead)]

    def delete_tracks(self, tracks, why):
        nets = sorted({t.GetNetname() for t in tracks})
        for t in tracks:
            self.b.Delete(t)  # Remove() leaves the board inconsistent
        self.changes.append(f"removed {len(tracks)} track segments on {', '.join(nets)} ({why})")

    # ------------------------------------------------------------------ checks after editing
    def overlapping(self, f):
        c = self.courtyard(f)
        return {g.GetReference() for g in self.b.GetFootprints()
                if g.GetReference() != f.GetReference() and f.IsFlipped() == g.IsFlipped() and c.Intersects(self.courtyard(g))}

    def check(self):
        bb = self.b.GetBoardEdgesBoundingBox()
        moved = [self.fp(r) for r in self.placed]
        for f in moved:
            c = self.courtyard(f)
            if not bb.Contains(c.GetOrigin()) or not bb.Contains(c.GetEnd()):
                self.warnings.append(f"{f.GetReference()} sticks out of the board outline")
            for g in sorted(self.overlapping(f) - self.overlaps_before.get(f.GetReference(), set())):
                self.warnings.append(f"{f.GetReference()} now overlaps {g} (courtyards)")
            # tracks of other nets closer to the moved part's pads than the clearance: DRC errors, so name them
            hit = set()
            for pad in f.Pads():
                pb = pad.GetBoundingBox()
                for t in self.b.GetTracks():
                    if t.GetNetname() == pad.GetNetname() or not pad.IsOnLayer(t.GetLayer()):
                        continue
                    if not pb.Intersects(t.GetBoundingBox()):
                        continue
                    layer = t.GetLayer()
                    gap = max(pad.GetOwnClearance(layer), t.GetOwnClearance(layer))  # the net class clearance
                    if pad.GetEffectiveShape(layer).Collide(t.GetEffectiveShape(layer), gap - 1):
                        hit.add(t.GetNetname() or "unconnected")
            if hit:
                nets = " ".join(sorted(hit))
                self.warnings.append(f"{f.GetReference()}'s pads are now too close to tracks of {', '.join(sorted(hit))}: remove them with "
                                     f"unroute {nets} (then autoroute), or move {f.GetReference()} elsewhere")

    def save(self):
        if self.changes:
            self.b.BuildConnectivity()
            pcbnew.SaveBoard(str(self.path), self.b)
            export_board(self.name, self.b)


def main():
    name, ops_file = sys.argv[1], sys.argv[2]
    ops = json.loads(Path(ops_file).read_text(encoding="utf-8"))
    if isinstance(ops, dict):
        ops = [ops]
    bd = Board(name)
    for o in ops:
        fn = getattr(bd, f"op_{o.get('op', '')}", None)
        if fn is None:
            raise SystemExit(f"Unknown op {o.get('op')!r}: use info, place, flip, align, distribute or unroute")
        fn(o)
    bd.check()
    bd.save()
    print(json.dumps({"changes": bd.changes, "placement": bd.placed, "warnings": sorted(set(bd.warnings)),
                      "info": bd.info, "board_size": bd.size}))


if __name__ == "__main__":
    main()
