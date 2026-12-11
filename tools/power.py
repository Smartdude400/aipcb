"""Power integrity: how current flows through the copper of every supply rail.

    uv run tools/power.py <board> [--res 0.2] [--quiet]
    uv run tools/power.py --selftest     # compare the solver with closed-form resistances

Builds a resistor network from the real copper in build/<board>/view.json (tracks as exact resistors, pours as a
grid of copper cells, vias as barrels between the layers, pads as nodes) and solves it for each rail: the source is
held at 0 V, every load draws its current. Ground is solved the same way with the return currents.

Results, in build/<board>/power.json (KiCad coordinates) and printed in mm from the board's top-left corner:
  - voltage drop at every load (IR drop), worst per rail, copper loss
  - current, current density and temperature rise (IPC-2221) of every track segment and via
  - linear regulator dissipation and junction temperature
  - a current-density map of the pours (power_F.png / power_B.png) and flow vectors for the live view
Findings are errors or warnings, like check.py. Exit code 1 when there is an error. check.py runs this after DRC
(--quiet; power findings never fail check.py or fab.py, because the currents are often estimates).

Currents come from CURRENTS in the circuit file; without it they are estimated (and marked "assumed"):
    CURRENTS = {
        "+3V3": {"source": "U3", "loads": {"U1": 0.05, "U2": 0.015}},   # amps drawn from the rail
        "V+":   {"source": "J2", "loads": {"J1?": 1.0}},                  # globs allowed
        "copper": 35,                                                    # outer copper in um (1 oz)
    }
"""

import fnmatch
import json
import math
import os
import re
import struct
import sys
import zlib
from collections import defaultdict
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import board_paths  # noqa: E402

RHO = 1.72e-8          # copper resistivity, ohm m
T_PLATE = 25e-6        # via barrel plating, m
GROUND = re.compile(r"^(A|D|P)?GND|^VSS|^0V$", re.I)
RAIL = re.compile(r"^[+-]|^\d+V\d*$|^V(CC|DD|BUS|SYS|IN|BAT|SERVO|MOT|\+|_)|^VCC|^VDD|^PWR|^VIN|^VBAT|^VREG", re.I)


# ------------------------------------------------------------------ helpers

def volts(name):
    """'+3V3' -> 3.3, '+5V' -> 5, 'VBUS' -> 5, '12V' -> 12, else None."""
    n = name.upper().lstrip("+")
    m = re.match(r"^(\d+)V(\d*)", n)
    if m:
        return float(f"{m.group(1)}.{m.group(2) or 0}")
    m = re.search(r"(\d+)V(\d+)$", n) or re.search(r"_(\d+)V$", n)
    if m:
        return float(f"{m.group(1)}.{m.group(2)}") if len(m.groups()) > 1 else float(m.group(1))
    if n in ("VBUS", "USB_VBUS"):
        return 5.0
    return None


def ipc_dt(amps, area_mil2, k=0.048):
    """Temperature rise (K) of a conductor from IPC-2221: I = k * dT^0.44 * A^0.725 (external k = 0.048)."""
    if amps <= 0 or area_mil2 <= 0:
        return 0.0
    return (amps / (k * area_mil2 ** 0.725)) ** (1 / 0.44)


def ipc_width(amps, t_mm, dt=10.0, k=0.048):
    """Track width (mm) that carries `amps` with a `dt` rise."""
    area = (amps / (k * dt ** 0.44)) ** (1 / 0.725)  # mil^2
    return area / (t_mm / 0.0254) * 0.0254


def point_in_poly(x, y, poly):
    inside = False
    n = len(poly)
    j = n - 1
    for i in range(n):
        xi, yi = poly[i]
        xj, yj = poly[j]
        if (yi > y) != (yj > y) and x < (xj - xi) * (y - yi) / (yj - yi + 1e-12) + xi:
            inside = not inside
        j = i
    return inside


def raster(rings, x0, y0, h, W, H):
    """Even-odd fill of polygon rings on a W x H grid of cells (centres at x0 + (c + .5) h)."""
    xa, ya, xb, yb = [], [], [], []
    for ring in rings:
        if len(ring) < 3:
            continue
        p = np.asarray(ring, float)
        q = np.roll(p, -1, axis=0)
        xa.append(p[:, 0]); ya.append(p[:, 1]); xb.append(q[:, 0]); yb.append(q[:, 1])
    if not xa:
        return np.zeros((H, W), bool)
    xa, ya, xb, yb = map(np.concatenate, (xa, ya, xb, yb))
    keep = ya != yb
    xa, ya, xb, yb = xa[keep], ya[keep], xb[keep], yb[keep]
    ymin, ymax = np.minimum(ya, yb), np.maximum(ya, yb)
    r0 = np.clip(np.ceil((ymin - y0) / h - 0.5), 0, H).astype(int)
    r1 = np.clip(np.ceil((ymax - y0) / h - 0.5), 0, H).astype(int)
    n = np.maximum(r1 - r0, 0)
    if n.sum() == 0:
        return np.zeros((H, W), bool)
    e = np.repeat(np.arange(len(n)), n)
    rows = np.repeat(r0, n) + (np.arange(n.sum()) - np.repeat(np.cumsum(n) - n, n))
    yc = y0 + (rows + 0.5) * h
    t = (yc - ya[e]) / (yb[e] - ya[e])
    xc = xa[e] + t * (xb[e] - xa[e])
    cols = np.clip(np.ceil((xc - x0) / h - 0.5), 0, W).astype(int)
    cnt = np.zeros((H, W + 1), np.int32)
    np.add.at(cnt, (rows, cols), 1)
    return (np.cumsum(cnt, axis=1)[:, :W] % 2) == 1


def write_png(path, rgba):
    h, w, _ = rgba.shape
    raw = b"".join(b"\x00" + rgba[r].tobytes() for r in range(h))

    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b"")
    Path(path).write_bytes(png)


def heat_colors(j, jlo=0.3, jhi=40.0):
    """Current density (A/mm^2) -> RGBA: clear, blue, cyan, green, yellow, red on a log scale."""
    stops = np.array([[30, 64, 175, 0], [37, 99, 235, 70], [34, 211, 238, 130], [52, 226, 150, 170],
                      [251, 189, 72, 205], [248, 96, 112, 230], [255, 255, 255, 245]], float)
    t = np.clip((np.log(np.maximum(j, 1e-9)) - math.log(jlo)) / (math.log(jhi) - math.log(jlo)), 0, 1)
    t = np.where(j > 0, t, -1)
    k = np.clip(t, 0, 1) * (len(stops) - 1)
    i0 = np.clip(np.floor(k).astype(int), 0, len(stops) - 2)
    f = (k - i0)[..., None]
    rgba = stops[i0] * (1 - f) + stops[i0 + 1] * f
    rgba[t < 0] = 0
    return rgba.astype(np.uint8)


# ------------------------------------------------------------------ what draws current from where

def classify(netlist):
    parts = {p["ref"]: p for p in netlist["parts"]}
    nets = {n for p in netlist["parts"] for n in p["pins"].values() if n}
    grounds = {n for n in nets if GROUND.match(n)}
    rails = {n for n in nets if n not in grounds and RAIL.match(n)}
    # nets on the power pins of regulators are rails too
    for p in parts.values():
        if p["symbol"].split(":")[0].startswith("Regulator"):
            rails |= {n for n in p["pins"].values() if n and n not in grounds}
    return parts, rails, grounds


def part_rails(p, rails):
    return sorted({n for n in p["pins"].values() if n in rails})


def kind(p):
    ref = p["ref"]
    lib = p["symbol"].split(":")[0]
    pre = re.match(r"[A-Z]+", ref)
    pre = pre.group(0) if pre else ""
    if lib.startswith("Regulator"):
        return "regulator"
    if pre in ("C",):
        return "cap"
    if pre in ("J", "P", "CN", "USB", "BT", "TB"):
        return "connector"
    if pre in ("L", "FB", "F", "Q", "D") and lib not in ("LED",) and "LED" not in p["symbol"].upper():
        return "pass"
    if pre in ("D", "LED") and "LED" in p["symbol"].upper():
        return "led"
    if pre == "R":
        return "resistor"
    if pre in ("U", "IC"):
        return "ic"
    return "other"


def value_ohms(v):
    m = re.match(r"^\s*([\d.]+)\s*([kKmMR]?)(\d*)", str(v))
    if not m:
        return None
    num, mult, frac = m.groups()
    x = float(num + ("." + frac if frac else ""))
    return x * {"k": 1e3, "K": 1e3, "M": 1e6, "m": 1e-3, "R": 1, "": 1}[mult]


def plan(netlist, view):
    """Per rail: source parts and load currents (A). Returns rails dict, notes, bridges (rail -> upstream)."""
    parts, rails, grounds = classify(netlist)
    spec = netlist.get("currents")
    spec = spec if isinstance(spec, dict) else {}
    out = {r: {"sources": [], "loads": {}, "assumed": set(), "v": volts(r)} for r in rails}
    notes = []

    # 1) sources: connectors feed rails; regulators and pass parts link a rail to the one upstream of it
    links = []  # (part, upstream rail, downstream rail)
    for p in parts.values():
        k = kind(p)
        pr = part_rails(p, rails)
        if k == "regulator" and len(pr) >= 2:
            vs = [(volts(r) if volts(r) is not None else 1e9, r) for r in pr]
            vs.sort()
            links.append((p["ref"], vs[-1][1], vs[0][1]))
        elif k == "pass" and len(pr) == 2:
            pins = p["pins"]
            if p["symbol"].split(":")[0] == "Device" and p["symbol"].split(":")[1].startswith("D") \
                    and pins.get("1") in pr and pins.get("2") in pr:
                links.append((p["ref"], pins["2"], pins["1"]))     # diode: anode (2) feeds cathode (1)
            else:
                links.append((p["ref"], None, tuple(pr)))
    # connectors that feed a rail. A row of identical connectors on one rail (servo or LED headers) are outputs.
    feeders = defaultdict(list)
    for r in rails:
        conns = [p for p in parts.values() if kind(p) == "connector" and r in p["pins"].values()]
        by_fp = defaultdict(list)
        for p in conns:
            by_fp[p["footprint"]].append(p["ref"])
        ins = [p["ref"] for p in conns if len(by_fp[p["footprint"]]) == 1]
        if ins:
            feeders[r] = sorted(ins)
    reg_out = {d for (_, _, d) in links if isinstance(d, str)}
    pass_out = {d for (_, u, d) in links if u is not None and isinstance(d, str)}
    upstream = {}
    roots = [r for r in rails if r not in reg_out and r not in pass_out and feeders.get(r)]
    # input-like names first (VIN, RAW, BAT, VBUS): with a fuse or FET between two connector rails they are upstream
    roots.sort(key=lambda r: (0 if re.search(r"IN|RAW|BAT|BUS|EXT|DC", r, re.I) else 1, r))
    # pass parts (fuses, ferrites, P-FETs): the side reachable from a root is upstream
    order = []
    seen = set()
    for root in roots:
        if root in seen:
            continue
        order.append(root)
        seen.add(root)
        changed = True
        while changed:
            changed = False
            for ref, up, down in links:
                if up is None:
                    a, b = down
                    if a in seen and b not in seen:
                        upstream[b] = (ref, a); seen.add(b); order.append(b); changed = True
                    elif b in seen and a not in seen:
                        upstream[a] = (ref, b); seen.add(a); order.append(a); changed = True
                elif up in seen and down not in seen:
                    upstream[down] = (ref, up); seen.add(down); order.append(down); changed = True
    for ref, up, down in links:
        if up is not None and down not in upstream:
            upstream[down] = (ref, up)
    # a rail without a voltage in its name gets its feeder's (less a diode drop)
    for _ in range(4):
        for r, (ref, up) in upstream.items():
            if out[r]["v"] is None and up in out and out[up]["v"] is not None and kind(parts[ref]) == "pass":
                drop = 0.35 if parts[ref]["ref"].startswith("D") else 0.0
                out[r]["v"] = round(out[up]["v"] - drop, 3)
    for r in rails:
        if r in upstream:
            out[r]["sources"] = [upstream[r][0]]
        elif feeders.get(r):
            out[r]["sources"] = feeders[r][:1]

    # 2) loads from CURRENTS, else estimates
    for r in rails:
        s = spec.get(r)
        if isinstance(s, dict):
            if s.get("source"):
                out[r]["sources"] = [s["source"]] if isinstance(s["source"], str) else list(s["source"])
            for pat, amps in (s.get("loads") or {}).items():
                for ref in parts:
                    if fnmatch.fnmatchcase(ref, pat) and r in parts[ref]["pins"].values():
                        out[r]["loads"][ref] = float(amps)
            continue
        src = set(out[r]["sources"])
        v = out[r]["v"]
        for p in parts.values():
            if p["ref"] in src or r not in p["pins"].values():
                continue
            k = kind(p)
            if k == "ic":
                out[r]["loads"][p["ref"]] = 0.02
            elif k == "connector":
                out[r]["loads"][p["ref"]] = 0.1
            elif k == "resistor" and v:
                other = [n for n in p["pins"].values() if n != r]
                ohm = value_ohms(p["value"])
                if ohm and other:
                    o = other[0]
                    led = any(kind(q) == "led" and o in q["pins"].values() for q in parts.values())
                    if o in grounds:
                        out[r]["loads"][p["ref"]] = v / ohm
                    elif led:
                        out[r]["loads"][p["ref"]] = max(v - 2.0, 0) / ohm
            else:
                continue
            out[r]["assumed"].add(p["ref"])

    # 3) a rail's source draws its whole load from the rail upstream (regulators, fuses, ferrites, FETs)
    for r in reversed(order + [x for x in rails if x not in order]):
        if r in upstream:
            ref, up = upstream[r]
            total = sum(out[r]["loads"].values())
            if total > 0 and up in out and not isinstance(spec.get(up), dict):
                out[up]["loads"][ref] = out[up]["loads"].get(ref, 0.0) + total
                out[up]["assumed"] |= out[r]["assumed"] and {ref}

    for r, d in out.items():
        if not d["sources"]:
            ics = [p["ref"] for p in parts.values() if kind(p) == "ic" and r in p["pins"].values()]
            if len(ics) == 1:
                notes.append(f"{r}: made inside {ics[0]} (its own regulator); not solved")
            else:
                notes.append(f"{r}: no source found (a connector, regulator or CURRENTS[{r!r}]['source'])")
    return parts, out, grounds, upstream, notes, spec


# ------------------------------------------------------------------ the network for one net

class Net:
    def __init__(self, name):
        self.name = name
        self.nodes = 0
        self.ea, self.eb, self.eg, self.ekind, self.eref = [], [], [], [], []
        self.pos = []      # node position (KiCad mm) for reporting
        self.layer = []

    def node(self, pos, layer):
        self.pos.append(pos)
        self.layer.append(layer)
        self.nodes += 1
        return self.nodes - 1

    def edge(self, a, b, g, kind="", ref=None):
        if a == b or g <= 0:
            return
        self.ea.append(a); self.eb.append(b); self.eg.append(g); self.ekind.append(kind); self.eref.append(ref)


class Multigrid:
    """Aggregation multigrid for the conductance matrix (D - A): nodes are merged in growing squares (per layer),
    the coarse matrices are Galerkin products, the coarsest is solved directly. Used as the CG preconditioner, it
    needs tens of iterations where plain Jacobi needs thousands."""

    def __init__(self, diag, ea, eb, eg, xy, layer, h):
        self.levels = []
        while True:
            n = len(diag)
            lvl = {"diag": diag, "ea": ea, "eb": eb, "eg": eg, "n": n}
            self.levels.append(lvl)
            if n <= 900 or len(self.levels) > 12:
                A = np.diag(diag.astype(float))
                np.subtract.at(A, (ea, eb), eg)
                np.subtract.at(A, (eb, ea), eg)
                lvl["inv"] = np.linalg.inv(A)
                break
            h *= 2
            key = np.stack([layer, np.floor(xy[:, 0] / h), np.floor(xy[:, 1] / h)], axis=1)
            uniq, agg = np.unique(key, axis=0, return_inverse=True)
            agg = agg.ravel()
            nc = len(uniq)
            if nc > 0.85 * n:          # tracks spread too thin to merge: double the square again
                xy = xy.copy()
                continue
            lvl["agg"] = agg
            A_, B_ = agg[ea], agg[eb]
            inner = A_ == B_
            cd = np.bincount(agg, weights=diag, minlength=nc) - 2 * np.bincount(A_[inner], weights=eg[inner], minlength=nc)
            lo, hi = np.minimum(A_[~inner], B_[~inner]), np.maximum(A_[~inner], B_[~inner])
            pair, inv = np.unique(lo * nc + hi, return_inverse=True)
            g = np.bincount(inv.ravel(), weights=eg[~inner])
            cxy = np.zeros((nc, 2))
            cnt = np.bincount(agg, minlength=nc)
            cxy[:, 0] = np.bincount(agg, weights=xy[:, 0], minlength=nc) / cnt
            cxy[:, 1] = np.bincount(agg, weights=xy[:, 1], minlength=nc) / cnt
            clayer = np.zeros(nc)
            clayer[agg] = layer
            diag, ea, eb, eg, xy, layer = cd, pair // nc, pair % nc, g, cxy, clayer

    @staticmethod
    def mul(l, x):
        y = l["diag"] * x
        y -= np.bincount(l["ea"], weights=l["eg"] * x[l["eb"]], minlength=l["n"])
        y -= np.bincount(l["eb"], weights=l["eg"] * x[l["ea"]], minlength=l["n"])
        return y

    def vcycle(self, k, r):
        l = self.levels[k]
        if "inv" in l:
            return l["inv"] @ r
        w = 0.6 / l["diag"]
        x = w * r
        x += w * (r - self.mul(l, x))
        res = r - self.mul(l, x)
        xc = self.vcycle(k + 1, np.bincount(l["agg"], weights=res, minlength=len(self.levels[k + 1]["diag"])))
        x += xc[l["agg"]]
        x += w * (r - self.mul(l, x))
        x += w * (r - self.mul(l, x))
        return x


def pcg(diag, ea, eb, eg, rhs, xy, layer, h, tol=1e-9, maxit=3000):
    """Solve (D - A) x = rhs with multigrid-preconditioned conjugate gradients; A from the edge list."""
    x = np.zeros(len(rhs))
    if not np.any(rhs):
        return x, 0
    mg = Multigrid(diag, ea, eb, eg, xy, layer, h)
    top = mg.levels[0]
    r = rhs.copy()
    z = mg.vcycle(0, r)
    p = z.copy()
    rz = r @ z
    norm = math.sqrt(rhs @ rhs)
    for it in range(maxit):
        q = mg.mul(top, p)
        a = rz / (p @ q)
        x += a * p
        r -= a * q
        if math.sqrt(r @ r) <= tol * norm:
            return x, it + 1
        z = mg.vcycle(0, r)
        rz2 = r @ z
        p = z + (rz2 / rz) * p
        rz = rz2
    return x, maxit


def solve(view, net, sources, draws, grid, t_m, board_t):
    """Voltage on every node of `net` with the source pads at 0 V; draws: {ref: amps}, + = current leaves the net."""
    x0, y0, h, W, H = grid
    rs = RHO / t_m                      # ohm per square
    g_sq = 1.0 / rs
    nt = Net(net)
    pads = []                            # (node, ref, layers, poly)
    for f in view["footprints"]:
        for p in f["pads"]:
            if p["net"] != net:
                continue
            ly = "FB" if p["layers"] == "FB" or p.get("drill", 0) > 0 else p["layers"]
            n = nt.node(p["pos"], ly)
            pads.append((n, f["ref"], ly, p["poly"], p["pos"]))
    # vias: a node per layer and the barrel between them
    vias = []
    for v in view["vias"]:
        if v.get("net") != net:
            continue
        a = nt.node(v["pos"], "F")
        b = nt.node(v["pos"], "B")
        circ = math.pi * (v["drill"] * 1e-3 + T_PLATE)
        g = (circ * T_PLATE) / (RHO * board_t * 1e-3)
        nt.edge(a, b, g, "via", len(vias))
        vias.append((a, b, v))

    def attach(pt, layer, r=0.0):
        """The node a copper end at pt on `layer` joins: a pad, a via or None."""
        for n, ref, ly, poly, pos in pads:
            if layer in ly and abs(pt[0] - pos[0]) < 6 and abs(pt[1] - pos[1]) < 6 and point_in_poly(pt[0], pt[1], poly):
                return n
        for a, b, v in vias:
            if math.hypot(pt[0] - v["pos"][0], pt[1] - v["pos"][1]) <= v["d"] / 2 + r + 1e-3:
                return a if layer == "F" else b
        return None

    keyed = {}
    seg_edges = []   # (track index, segment index, edge index)
    for ti, t in enumerate(view["tracks"]):
        if t["net"] != net:
            continue
        ids = []
        for pt in t["pts"]:
            n = attach(pt, t["layer"], t["w"] / 2)
            if n is None:
                key = (t["layer"], round(pt[0], 3), round(pt[1], 3))
                n = keyed.get(key)
                if n is None:
                    n = keyed[key] = nt.node(pt, t["layer"])
            ids.append(n)
        for si in range(len(t["pts"]) - 1):
            a, b = t["pts"][si], t["pts"][si + 1]
            L = math.hypot(b[0] - a[0], b[1] - a[1])
            g = t["w"] / (rs * max(L, 1e-4))
            n0 = len(nt.ea)
            nt.edge(ids[si], ids[si + 1], g, "track", (ti, si))
            if len(nt.ea) > n0:          # both ends inside one pad: no edge, nothing to report
                seg_edges.append((ti, si, n0))

    # pours: a node per copper cell, joined to its neighbours; pads, vias and track ends in a cell join it
    cells = {}
    for ly in ("F", "B"):
        rings = []
        for z in view["zones"]:
            if z["net"] == net and z["layer"] == ly:
                rings += z["polys"]
                for hs in z.get("holes") or []:
                    rings += hs
        if not rings:
            continue
        mask = raster(rings, x0, y0, h, W, H)
        if not mask.any():
            continue
        idx = -np.ones((H, W), np.int64)
        rr, cc = np.nonzero(mask)
        base = nt.nodes
        idx[rr, cc] = np.arange(base, base + len(rr))
        for r_, c_ in zip(rr.tolist(), cc.tolist()):
            nt.pos.append([x0 + (c_ + 0.5) * h, y0 + (r_ + 0.5) * h])
            nt.layer.append(ly)
        nt.nodes += len(rr)
        for (a, b) in ((idx[:, :-1], idx[:, 1:]), (idx[:-1, :], idx[1:, :])):
            m = (a >= 0) & (b >= 0)
            nt.ea += a[m].tolist(); nt.eb += b[m].tolist(); nt.eg += [g_sq] * int(m.sum())
            nt.ekind += ["zone"] * int(m.sum()); nt.eref += [None] * int(m.sum())
        cells[ly] = idx

        def cell_at(pt):
            c = int((pt[0] - x0) / h)
            r = int((pt[1] - y0) / h)
            if 0 <= r < H and 0 <= c < W and idx[r, c] >= 0:
                return int(idx[r, c])
            return None

        for n, ref, pl, poly, pos in pads:
            if ly not in pl:
                continue
            pm = raster([poly], x0, y0, h, W, H) & mask
            hit = idx[pm].tolist() or ([cell_at(pos)] if cell_at(pos) is not None else [])
            for c in hit:
                nt.edge(n, c, 10 * g_sq, "join")
        for a, b, v in vias:
            c = cell_at(v["pos"])
            if c is not None:
                nt.edge(a if ly == "F" else b, c, 10 * g_sq, "join")
        for key, n in keyed.items():
            if key[0] == ly:
                c = cell_at((key[1], key[2]))
                if c is not None:
                    nt.edge(n, c, 10 * g_sq, "join")

    if nt.nodes == 0:
        return None
    ea = np.array(nt.ea, np.int64)
    eb = np.array(nt.eb, np.int64)
    eg = np.array(nt.eg, float)

    fixed = np.zeros(nt.nodes, bool)
    for n, ref, *_ in pads:
        if ref in sources:
            fixed[n] = True
    inj = np.zeros(nt.nodes)
    load_nodes = defaultdict(list)
    for n, ref, *_ in pads:
        if ref in draws:
            load_nodes[ref].append(n)
    for ref, ns in load_nodes.items():
        for n in ns:
            inj[n] -= draws[ref] / len(ns)

    # what the sources reach
    adj = defaultdict(list)
    for a, b in zip(ea.tolist(), eb.tolist()):
        adj[a].append(b)
        adj[b].append(a)
    reach = np.zeros(nt.nodes, bool)
    stack = list(np.nonzero(fixed)[0])
    reach[stack] = True
    while stack:
        u = stack.pop()
        for w_ in adj[u]:
            if not reach[w_]:
                reach[w_] = True
                stack.append(w_)
    unreached = sorted(ref for ref, ns in load_nodes.items() if not any(reach[n] for n in ns))
    inj[~reach] = 0.0

    free = reach & ~fixed
    num = -np.ones(nt.nodes, np.int64)
    num[free] = np.arange(int(free.sum()))
    diag = np.zeros(int(free.sum()))
    for arr_a, arr_b in ((ea, eb), (eb, ea)):
        m = free[arr_a] & (reach[arr_b])
        np.add.at(diag, num[arr_a[m]], eg[m])
    inner = free[ea] & free[eb]
    volt = np.zeros(nt.nodes)
    if len(diag):
        xy = np.asarray(nt.pos, float)[free]
        lay = np.array([0.0 if ly == "F" else 1.0 if ly == "B" else 0.5 for ly in nt.layer])[free]
        x, its = pcg(diag, num[ea[inner]], num[eb[inner]], eg[inner], inj[free], xy, lay, h)
        if os.environ.get("AIPCB_POWER_DEBUG"):
            print(f"  [{net}] {int(free.sum())} nodes, {len(eg)} edges, {its} iterations")
        volt[free] = x
    cur = eg * (volt[ea] - volt[eb])   # current a -> b along each edge
    return {"net": nt, "volt": volt, "cur": cur, "ea": ea, "eb": eb, "pads": pads, "vias": vias, "cells": cells,
            "unreached": unreached, "load_nodes": load_nodes, "fixed": fixed, "reach": reach, "seg_edges": seg_edges}



# ------------------------------------------------------------------ self-test against hand calculations

def selftest():
    """Solve shapes whose resistance is known in closed form and compare."""
    def rect(x0, y0, x1, y1):
        return [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]

    def pad(ref, poly, layers="F", drill=0):
        xs = [p[0] for p in poly]
        ys = [p[1] for p in poly]
        return {"ref": ref, "pads": [{"num": "1", "net": "N", "layers": layers, "poly": poly, "drill": drill,
                                      "pos": [(min(xs) + max(xs)) / 2, (min(ys) + max(ys)) / 2]}]}

    t_m, board_t = 35e-6, 1.6
    rs = RHO / t_m
    ok = True

    def check(label, got, want, tol):
        nonlocal ok
        err = abs(got - want) / want
        ok &= err <= tol
        print(f"  {'ok  ' if err <= tol else 'FAIL'} {label}: {got * 1e3:.4f} mOhm, expected {want * 1e3:.4f} ({err * 100:.2f} %)")

    def grid_for(x0, y0, x1, y1, h):
        return (x0, y0, h, int(math.ceil((x1 - x0) / h)) + 1, int(math.ceil((y1 - y0) / h)) + 1)

    # 1) a 10 mm track, 0.25 mm wide: R = rho L / (w t)
    view = {"footprints": [pad("J1", rect(-0.5, -0.5, 0.5, 0.5)), pad("U1", rect(9.5, -0.5, 10.5, 0.5))],
            "vias": [], "zones": [], "tracks": [{"layer": "F", "net": "N", "w": 0.25, "pts": [[0, 0], [10, 0]]}]}
    sol = solve(view, "N", {"J1"}, {"U1": 1.0}, grid_for(-1, -1, 11, 1, 0.2), t_m, board_t)
    check("track 10 x 0.25 mm", -float(np.mean(sol["volt"][sol["load_nodes"]["U1"]])), rs * 10 / 0.25, 0.005)

    # 2) a 20 x 5 mm pour, fed across one short edge and loaded across the other: R = Rs L / W
    view = {"footprints": [pad("J1", rect(0, 0, 0.4, 5)), pad("U1", rect(19.6, 0, 20, 5))], "vias": [], "tracks": [],
            "zones": [{"layer": "F", "net": "N", "polys": [rect(0, 0, 20, 5)], "holes": []}]}
    sol = solve(view, "N", {"J1"}, {"U1": 1.0}, grid_for(0, 0, 20, 5, 0.1), t_m, board_t)
    check("pour 20 x 5 mm", -float(np.mean(sol["volt"][sol["load_nodes"]["U1"]])), rs * 19.6 / 5, 0.03)

    # 3) one via between a top and a bottom pad: R = rho h / (pi (d + t) t)
    view = {"footprints": [pad("J1", rect(-0.5, -0.5, 0.5, 0.5), "F"), pad("U1", rect(1.5, -0.5, 2.5, 0.5), "B")],
            "zones": [], "vias": [{"pos": [1, 0], "d": 0.6, "drill": 0.3, "net": "N"}],
            "tracks": [{"layer": "F", "net": "N", "w": 10, "pts": [[0, 0], [1, 0]]},
                       {"layer": "B", "net": "N", "w": 10, "pts": [[1, 0], [2, 0]]}]}
    sol = solve(view, "N", {"J1"}, {"U1": 1.0}, grid_for(-1, -1, 3, 1, 0.2), t_m, board_t)
    want = RHO * 1.6e-3 / (math.pi * (0.3e-3 + T_PLATE) * T_PLATE) + 2 * rs * 1.0 / 10   # + 1 mm of 10 mm track each side
    check("via 0.3 mm in 1.6 mm board", -float(np.mean(sol["volt"][sol["load_nodes"]["U1"]])), want, 0.01)

    # 4) a 2 x 2 mm square with a 1 mm hole: current must go round it, so more than the plain square
    view = {"footprints": [pad("J1", rect(0, 0, 0.2, 2)), pad("U1", rect(1.8, 0, 2, 2))], "vias": [], "tracks": [],
            "zones": [{"layer": "F", "net": "N", "polys": [rect(0, 0, 2, 2), rect(0.5, 0.5, 1.5, 1.5)]}]}
    sol = solve(view, "N", {"J1"}, {"U1": 1.0}, grid_for(0, 0, 2, 2, 0.05), t_m, board_t)
    got = -float(np.mean(sol["volt"][sol["load_nodes"]["U1"]]))
    hole_ok = rs * 1.6 / 2 * 1.3 < got < rs * 1.6 / 2 * 2.6
    ok &= hole_ok
    print(f"  {'ok  ' if hole_ok else 'FAIL'} square with a hole: {got * 1e3:.4f} mOhm, between "
          f"{rs * 1.6 / 2 * 1.3e3:.4f} and {rs * 1.6 / 2 * 2.6e3:.4f}")

    # 5) IPC-2221: 1 A in 0.25 mm of 1 oz outer copper rises about 13.5 C; 10 C needs about 0.30 mm (12 mil)
    dt = ipc_dt(1.0, (0.25 / 0.0254) * (0.035 / 0.0254))
    w = ipc_width(1.0, 0.035, 10)
    ipc = 12.5 < dt < 14.5 and 0.28 < w < 0.32
    ok &= ipc
    print(f"  {'ok  ' if ipc else 'FAIL'} IPC-2221: 1 A in 0.25 mm: +{dt:.1f} C; 10 C rise needs {w:.3f} mm")
    print("SELFTEST " + ("passed" if ok else "FAILED"))
    return 0 if ok else 1

# ------------------------------------------------------------------ main

def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    if "--selftest" in argv:
        return selftest()
    args = [a for i, a in enumerate(argv) if not a.startswith("--") and (i == 0 or argv[i - 1] != "--res")]
    if not args or "-h" in argv or "--help" in argv:
        print(__doc__)
        return 0
    name = args[0]
    res = 0.2
    if "--res" in argv:
        res = float(argv[argv.index("--res") + 1])
    quiet = "--quiet" in argv
    paths = board_paths(name)
    build = paths["build"]
    try:
        view = json.loads((build / "view.json").read_text(encoding="utf-8"))
        netlist = json.loads(paths["netlist_json"].read_text(encoding="utf-8"))
    except OSError:
        print(f"POWER {name}: build the board first (uv run tools/build.py {name})")
        return 1
    parts, rails, grounds, upstream, notes, spec = plan(netlist, view)
    t_um = float(spec.get("copper", 35)) if isinstance(spec, dict) else 35.0
    t_m = t_um * 1e-6
    t_mm = t_um * 1e-3
    board_t = float((netlist.get("board") or {}).get("thickness", 1.6) or 1.6)

    bx0, by0, bx1, by1 = view["bbox"]
    h = max(res, math.sqrt((bx1 - bx0) * (by1 - by0) / 250000.0))
    W, H = int(math.ceil((bx1 - bx0) / h)) + 1, int(math.ceil((by1 - by0) / h)) + 1
    grid = (bx0, by0, h, W, H)
    ox, oy = bx0, by0
    rel = lambda p: f"@({p[0] - ox:.2f},{p[1] - oy:.2f})"  # noqa: E731

    jmap = {"F": np.zeros((H, W)), "B": np.zeros((H, W))}
    vecs = {"F": [], "B": []}
    tracks_out, vias_out, rails_out, findings = [], [], [], []
    ground_draw = defaultdict(float)   # return current per part
    hot_pour = []
    roots_gnd = set()

    def record(net, sol, kind_):
        """Tracks, vias and pour densities of one solved net into the outputs."""
        nt, cur = sol["net"], sol["cur"]
        ekind = nt.ekind
        for ti, si, e in sol["seg_edges"]:
            i = float(cur[e])
            if abs(i) < 1e-5:
                continue
            t = view["tracks"][ti]
            a, b = t["pts"][si], t["pts"][si + 1]
            if i < 0:
                a, b = b, a
            amps = abs(i)
            j = amps / (t["w"] * t_mm)
            dt = ipc_dt(amps, (t["w"] / 0.0254) * (t_mm / 0.0254))
            tracks_out.append({"net": net, "layer": t["layer"], "w": t["w"], "a": a, "b": b, "i": round(amps, 5),
                               "j": round(j, 3), "dt": round(dt, 2)})
        for e, k in enumerate(ekind):
            if k != "via":
                continue
            vi = nt.eref[e]
            v = sol["vias"][vi][2]
            amps = abs(float(cur[e]))
            if amps < 1e-5:
                continue
            area = math.pi * (v["drill"] + T_PLATE * 1e3) * (T_PLATE * 1e3) / 0.0254 ** 2
            vias_out.append({"net": net, "pos": v["pos"], "i": round(amps, 5), "dt": round(ipc_dt(amps, area, 0.024), 2)})
        # pour cells: current density from the faces around each cell
        for ly, idx in sol["cells"].items():
            V = np.where(idx >= 0, sol["volt"][np.maximum(idx, 0)], np.nan)
            jx = np.zeros_like(V)
            jy = np.zeros_like(V)
            dx = (V[:, :-1] - V[:, 1:])
            dx = np.where(np.isnan(dx), 0, dx) / (RHO / t_m)  # amps across each vertical face
            dy = (V[:-1, :] - V[1:, :])
            dy = np.where(np.isnan(dy), 0, dy) / (RHO / t_m)
            jx[:, :-1] += dx / 2; jx[:, 1:] += dx / 2
            jy[:-1, :] += dy / 2; jy[1:, :] += dy / 2
            jx /= (h * t_mm); jy /= (h * t_mm)
            mag = np.hypot(jx, jy)
            mag = np.where(idx >= 0, mag, 0)
            jmap[ly] = np.maximum(jmap[ly], mag)
            # the densest spot of this pour: a neck. Judged like a 2 mm wide track at that density (IPC-2221).
            if mag.max() > 0:
                # mean density over a 2 mm square (empty space counts as zero) = the current crossing 2 mm of width,
                # so a single cell at a pad corner (where the density spikes with finer grids) does not count alone
                k = max(1, int(round(2.0 / h)))
                ii = np.pad(np.cumsum(np.cumsum(mag, 0), 1), ((1, 0), (1, 0)))
                box = (ii[k:, k:] - ii[:-k, k:] - ii[k:, :-k] + ii[:-k, :-k]) / (k * k)
                r_, c_ = np.unravel_index(int(np.argmax(box)), box.shape)
                jpk = float(box[r_, c_])
                r_, c_ = r_ + k // 2, c_ + k // 2
                hot_pour.append({"net": net, "layer": ly, "j": jpk, "pos": [x0_ + (c_ + 0.5) * h, y0_ + (r_ + 0.5) * h],
                                 "dt": ipc_dt(jpk * 2.0 * t_mm, (2.0 / 0.0254) * (t_mm / 0.0254))})
            step = max(1, int(round(1.2 / h)))
            for r in range(step // 2, H, step):
                for c in range(step // 2, W, step):
                    if idx[r, c] >= 0 and mag[r, c] > 0.05:
                        vecs[ly].append([round(x0_ + (c + 0.5) * h, 3), round(y0_ + (r + 0.5) * h, 3),
                                         round(float(jx[r, c] / mag[r, c]), 3), round(float(jy[r, c] / mag[r, c]), 3),
                                         round(float(mag[r, c]), 3), net])

    x0_, y0_ = bx0, by0
    for r in sorted(rails, key=lambda n: (-(rails[n]["v"] or 0), n)):
        d = rails[r]
        draws = dict(d["loads"])
        if not d["sources"]:
            continue
        total = sum(draws.values())
        info = {"net": r, "v": d["v"], "sources": d["sources"], "current": round(total, 4), "loads": [],
                "assumed": sorted(d["assumed"]), "unreached": []}
        for ref in draws:
            ground_draw[ref] += draws[ref]
        for s in d["sources"]:
            if s in parts and kind(parts[s]) == "connector":
                roots_gnd.add(s)
        if total <= 0:
            info["note"] = "no load current"
            rails_out.append(info)
            continue
        sol = solve(view, r, set(d["sources"]), draws, grid, t_m, board_t)
        if sol is None:
            info["note"] = "no copper"
            rails_out.append(info)
            continue
        record(r, sol, "rail")
        info["unreached"] = sol["unreached"]
        worst = (0.0, None)
        for ref, ns in sol["load_nodes"].items():
            if ref in sol["unreached"]:
                continue
            drop = -float(np.mean(sol["volt"][ns])) * 1000
            pos = next((p[4] for p in sol["pads"] if p[1] == ref), None)
            pct = drop / (d["v"] * 1000) * 100 if d["v"] else None
            info["loads"].append({"ref": ref, "a": round(draws[ref], 5), "assumed": ref in d["assumed"],
                                  "drop_mv": round(drop, 3), "pct": None if pct is None else round(pct, 3), "at": pos})
            if drop > worst[0]:
                worst = (drop, ref)
        loss = float(np.sum(sol["cur"] ** 2 / np.array(sol["net"].eg)))
        info["max_drop_mv"] = round(worst[0], 3)
        info["worst_load"] = worst[1]
        info["loss_w"] = round(loss, 5)
        rails_out.append(info)
        lim = (d["v"] * 1000 * 0.025, d["v"] * 1000 * 0.05) if d["v"] else (75.0, 150.0)
        for ld in info["loads"]:
            if ld["drop_mv"] > lim[1] or ld["drop_mv"] > lim[0]:
                sev = "error" if ld["drop_mv"] > lim[1] else "warning"
                pct = f" ({ld['pct']:.1f} % of {d['v']:g} V)" if ld["pct"] is not None else ""
                findings.append({"severity": sev, "net": r, "refs": [ld["ref"]], "pos": ld["at"],
                                 "what": f"{ld['ref']} sees {ld['drop_mv']:.0f} mV less on {r}{pct}: widen the {r} copper or pour it"})
        for ref in sol["unreached"]:
            findings.append({"severity": "warning", "net": r, "refs": [ref], "pos": next((p[4] for p in sol["pads"] if p[1] == ref), None),
                             "what": f"{ref} is not connected to the {r} source by copper yet (route the board)"})

    # ground: every load returns its current to the connectors that feed the board
    for gnet in sorted(grounds):
        gnd_refs = {p["ref"] for p in parts.values() if gnet in p["pins"].values()}
        sources = (roots_gnd & gnd_refs) or {r for r in gnd_refs if kind(parts[r]) == "connector"}
        draws = {ref: -a for ref, a in ground_draw.items() if ref in gnd_refs and ref not in sources and a > 0}
        # a load without a ground pin returns through the part it drives (resistor -> LED)
        for ref, a in ground_draw.items():
            if ref in gnd_refs or a <= 0 or ref not in parts:
                continue
            for q in parts.values():
                if q["ref"] in gnd_refs and kind(q) == "led" and set(q["pins"].values()) & set(parts[ref]["pins"].values()):
                    draws[q["ref"]] = draws.get(q["ref"], 0.0) - a
        if not sources or not draws:
            continue
        sol = solve(view, gnet, sources, draws, grid, t_m, board_t)
        if sol is None:
            continue
        record(gnet, sol, "ground")
        total = -sum(draws.values())
        worst = (0.0, None)
        loads = []
        for ref, ns in sol["load_nodes"].items():
            if ref in sol["unreached"]:
                continue
            rise = float(np.mean(sol["volt"][ns])) * 1000
            pos = next((p[4] for p in sol["pads"] if p[1] == ref), None)
            loads.append({"ref": ref, "a": round(-draws[ref], 5), "drop_mv": round(rise, 3), "pct": None, "at": pos, "assumed": False})
            if rise > worst[0]:
                worst = (rise, ref)
        loss = float(np.sum(sol["cur"] ** 2 / np.array(sol["net"].eg)))
        rails_out.append({"net": gnet, "v": 0.0, "sources": sorted(sources), "current": round(total, 4), "loads": loads,
                          "max_drop_mv": round(worst[0], 3), "worst_load": worst[1], "loss_w": round(loss, 5),
                          "ground": True, "assumed": [], "unreached": sol["unreached"]})
        if worst[0] > 75:
            findings.append({"severity": "error" if worst[0] > 150 else "warning", "net": gnet, "refs": [worst[1]],
                             "pos": next((ld["at"] for ld in loads if ld["ref"] == worst[1]), None),
                             "what": f"{gnet} under {worst[1]} rises {worst[0]:.0f} mV: give the return current a wider path"})

    # tracks and vias that run hot
    hot = {}
    for t in tracks_out:
        if t["dt"] > 10:
            key = (t["net"], t["w"])
            if key not in hot or t["dt"] > hot[key]["dt"]:
                hot[key] = t
    for (net, w), t in hot.items():
        want = ipc_width(t["i"], t_mm, 10)
        mid = [(t["a"][0] + t["b"][0]) / 2, (t["a"][1] + t["b"][1]) / 2]
        findings.append({"severity": "error" if t["dt"] > 20 else "warning", "net": net, "refs": [], "pos": mid,
                         "what": f"{net} track {w:g} mm carries {t['i']:.2f} A ({t['j']:.0f} A/mm2): +{t['dt']:.0f} C. "
                                 f"Make it {math.ceil(want * 20) / 20:g} mm or wider (NETCLASSES) or pour it"})
    for hp in hot_pour:
        if hp["dt"] > 10:
            findings.append({"severity": "error" if hp["dt"] > 25 else "warning", "net": hp["net"], "refs": [],
                             "pos": hp["pos"], "what": f"{hp['net']} pour ({hp['layer']}.Cu) narrows here: {hp['j']:.0f} A/mm2, "
                                                       f"about +{hp['dt']:.0f} C. Widen the neck or add a parallel path"})
    for v in vias_out:
        if v["dt"] > 10:
            findings.append({"severity": "error" if v["dt"] > 20 else "warning", "net": v["net"], "refs": [], "pos": v["pos"],
                             "what": f"{v['net']} via carries {v['i']:.2f} A: +{v['dt']:.0f} C. Add vias next to it"})

    # linear regulators: what they burn
    parts_out = []
    theta = [("SOT-223", 90), ("SOT-23", 220), ("SOT-89", 110), ("TO-252", 50), ("DPAK", 50), ("TO-263", 40),
             ("SOIC", 120), ("DFN", 60), ("QFN", 45), ("TO-220", 50)]
    for down, (ref, up) in upstream.items():
        p = parts.get(ref)
        if not p or kind(p) != "regulator":
            continue
        vin, vout = rails.get(up, {}).get("v"), rails.get(down, {}).get("v")
        iout = sum(rails[down]["loads"].values())
        if vin is None or vout is None or iout <= 0:
            continue
        linear = "Linear" in p["symbol"].split(":")[0]
        pw = (vin - vout) * iout if linear else vout * iout * (1 / 0.88 - 1)
        th = next((t for k, t in theta if k in p["footprint"]), 100)
        tj = 25 + pw * th
        parts_out.append({"ref": ref, "p_w": round(pw, 4), "theta": th, "tj": round(tj, 1), "linear": linear})
        if tj > 100:
            pos = next((f["pos"] for f in view["footprints"] if f["ref"] == ref), None)
            findings.append({"severity": "error" if tj > 125 else "warning", "net": down, "refs": [ref], "pos": pos,
                             "what": f"{ref} burns {pw:.2f} W ({vin:g} V to {vout:g} V at {iout:.2f} A): about {tj:.0f} C "
                                     f"in its package. Lower the input voltage, add copper, or use a buck converter"})

    # heat maps of the pours
    heat = {}
    for ly in ("F", "B"):
        if jmap[ly].max() > 0:
            png = build / f"power_{ly}.png"
            write_png(png, heat_colors(jmap[ly]))
            heat[ly] = {"png": png.name, "origin": [bx0, by0], "h": h, "w": W, "hgt": H}

    sev_order = {"error": 0, "warning": 1}
    findings.sort(key=lambda f: sev_order.get(f["severity"], 2))
    jmax = max([t["j"] for t in tracks_out] + [float(jmap["F"].max()), float(jmap["B"].max()), 0.0])
    assumed = sorted({a for r in rails_out for a in r.get("assumed", [])})
    out = {"board": name, "copper_um": t_um, "res": h, "rails": rails_out, "tracks": tracks_out, "vias": vias_out,
           "parts": parts_out, "heat": heat, "flow": vecs, "findings": findings, "jmax": round(jmax, 3),
           "assumed": assumed, "notes": notes, "board_origin": [bx0, by0]}
    (build / "power.json").write_text(json.dumps(out), encoding="utf-8")

    errs = sum(f["severity"] == "error" for f in findings)
    warns = sum(f["severity"] == "warning" for f in findings)
    n_rails = sum(1 for r in rails_out if not r.get("ground"))
    head = f"POWER {name}: {n_rails} rails, {errs} errors, {warns} warnings"
    if assumed:
        head += f" (estimated currents for {len(assumed)} parts: set CURRENTS in circuits/{name}.py)"
    print(head)
    if not quiet:
        for r in rails_out:
            if r.get("note"):
                print(f"  {r['net']:<10} {r['note']}")
                continue
            src = ",".join(r["sources"])
            worst = f"worst {'rise' if r.get('ground') else 'drop'} {r['max_drop_mv']:.1f} mV"
            if r.get("worst_load"):
                worst += f" at {r['worst_load']}"
            pct = next((ld["pct"] for ld in r["loads"] if ld["ref"] == r.get("worst_load") and ld["pct"] is not None), None)
            if pct is not None:
                worst += f" ({pct:.2f} %)"
            print(f"  {r['net']:<10} {r['current']:.3f} A from {src:<8} {worst}, copper loss {r['loss_w'] * 1000:.1f} mW")
        for p in parts_out:
            print(f"  {p['ref']:<10} {'linear' if p['linear'] else 'switching'} regulator: {p['p_w']:.3f} W, about {p['tj']:.0f} C")
        for hp in sorted(hot_pour, key=lambda x: -x["j"])[:3]:
            if hp["j"] > 1:
                print(f"  densest pour: {hp['net']} {hp['layer']}.Cu {hp['j']:.1f} A/mm2 {rel(hp['pos'])}")
        hottest = sorted(tracks_out, key=lambda t: -t["dt"])[:3]
        for t in hottest:
            if t["i"] > 0.01:
                print(f"  hottest: {t['net']} {t['w']:g} mm {t['i']:.3f} A {t['j']:.1f} A/mm2 +{t['dt']:.1f} C "
                      f"{rel([(t['a'][0] + t['b'][0]) / 2, (t['a'][1] + t['b'][1]) / 2])}")
        for n in notes:
            print(f"  note: {n}")
    for f in findings:
        where = f" {rel(f['pos'])}" if f.get("pos") else ""
        print(f"[{f['severity'].upper()}] {f['what']}{where}")
    return 1 if errs else 0


if __name__ == "__main__":
    sys.exit(main())
