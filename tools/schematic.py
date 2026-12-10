"""Grouped schematic: one block per function, laid out on one overview page.

build.py calls draw(circuit, name, out_dir, spec) with the circuit's optional SCHEMATIC dict:

    SCHEMATIC = {
        "groups": {                      # title -> refs (space-separated string or list; globs like "R2?" work)
            "USB-C": "J1 R1 R2",
            "MCU": "U1 C1 C2 Y1",
            "Servo outputs": "J1? R2?",
        },
        "columns": [["USB-C"], ["MCU"], ["Servo outputs"]],   # optional: left-to-right signal flow
        "seed": 1,                                            # optional: layout seed (fixed, so rebuilds look the same)
    }

Parts in no group are grouped automatically: each IC or connector with the parts on its signal nets. Without
SCHEMATIC everything is grouped automatically. Nets that cross blocks are drawn as net labels; power and ground as
power symbols.

Writes into out_dir: <name>.svg (the overview), groups/<name>_<group>.svg (one page per block) and index.json
({"groups": [{"title", "refs", "rect"}], "parts": {ref: [x, y, w, h]}, "size": [w, h]}, mm in the overview).
"""

import fnmatch
import json
import math
import re
import shutil
from pathlib import Path

POWER_NET = re.compile(r"^(GND|AGND|DGND|PGND|VSS|VCC|VDD|VBUS|VIN|VBAT|V\+|[+-]?\d+V\d*|\+.*|.*_?3V3|.*_?5V|.*_?1V8|.*_?1V1)$", re.I)
TITLE_H, PAD = 7.0, 6.0


def slug(s):
    return re.sub(r"[^A-Za-z0-9]+", "_", s).strip("_").lower() or "group"


def power_nets(doc, circuit):
    out = {n.name for n in circuit.nets if POWER_NET.match(n.name)}
    # very widely connected nets behave like power rails for grouping
    count = {}
    for c in doc["components"]:
        for p in c["pins"]:
            if p.get("net"):
                count[p["net"]] = count.get(p["net"], 0) + 1
    out |= {n for n, k in count.items() if k > 10}
    return out


ANCHOR = re.compile(r"(U|IC|J|P|CN|USB|SW|Y|X|Q|K)\d")


def auto_groups(comps, power, taken, placement=None):
    """Each IC, connector, switch, crystal, transistor or relay anchors a group. A passive joins the anchor it shares
    signal nets with, preferring the smaller, more specific anchor (a series resistor between the MCU and a connector
    belongs to the connector). Parts on power rails only (decoupling) join the nearest anchor on the board, else the
    largest IC on that rail. Groups that repeat (eight servo channels) are merged into one; lone switches and headers
    join the block they connect to."""
    pins = {c["ref"]: len(c["pins"]) for c in comps}
    val = {c["ref"]: c.get("value", "") for c in comps}
    sig = {c["ref"]: {p["net"] for p in c["pins"] if p.get("net") and p["net"] not in power} for c in comps}
    rails = {c["ref"]: {p["net"] for p in c["pins"] if p.get("net") in power} for c in comps}
    free = [c["ref"] for c in comps if c["ref"] not in taken]
    anchors = [r for r in free if ANCHOR.match(r)]
    owner = {r: r for r in anchors}
    pos = {r: v[:2] for r, v in (placement or {}).items() if isinstance(v, (list, tuple)) and len(v) >= 2}

    def specificity(a):
        return 1.0 / math.log(pins.get(a, 2) + 1.5)

    for _ in range(4):  # passives reach their anchor through other passives
        for r in free:
            if r in owner:
                continue
            score = {}
            for o, a in list(owner.items()):
                shared = len(sig[r] & sig[o])
                if shared:
                    score[a] = score.get(a, 0) + shared * (2 if o == a else 1) * specificity(a)
            if score:
                owner[r] = max(score, key=lambda a: score[a])
    rail_only = [r for r in free if r not in owner]
    ics = [a for a in anchors if re.match(r"(U|IC)\d", a)]
    late = {}
    for r in rail_only:
        if not anchors:
            continue
        cands = [a for a in anchors if rails[r] & rails[a]] or ics or anchors
        if r in pos and any(a in pos for a in cands):
            near = min((a for a in cands if a in pos), key=lambda a: (pos[a][0] - pos[r][0]) ** 2 + (pos[a][1] - pos[r][1]) ** 2)
            late[r] = near
        else:
            late[r] = max(cands, key=lambda a: pins.get(a, 0))
    groups = {}
    for r in free:
        if r in owner:
            groups.setdefault(owner[r], []).append(r)
        elif r not in late:
            groups.setdefault("", []).append(r)

    def signature(a):
        return tuple(sorted((re.sub(r"\d+", "", r), val.get(r, "") if r != a else "") for r in groups[a]))

    def fp(a):
        return next((c.get("footprint", "") for c in comps if c["ref"] == a), "")

    # repeated blocks: same kind of anchor with the same footprint and the same helpers
    merged, seen = {}, set()
    for a in groups:
        if a in seen or not a:
            continue
        twins = [b for b in groups if b and b not in seen and fp(b) == fp(a) and signature(b) == signature(a)
                 and re.sub(r"\d+", "", b) == re.sub(r"\d+", "", a)]
        seen |= set(twins)
        merged[a] = sorted((r for t in twins for r in groups[t]), key=natural)
        if len(twins) > 1:
            twins.sort(key=natural)
            vals = [val.get(t, "") for t in twins]
            merged[a] = (f"{twins[0]}-{twins[-1]} {vals[0]}-{vals[-1]}" if len(set(vals)) > 1 else f"{twins[0]}-{twins[-1]} {vals[0]}",
                         merged[a])
    # decoupling and bulk capacitors join the block that holds their anchor
    for r, a in late.items():
        for k, v in merged.items():
            refs = v[1] if isinstance(v, tuple) else v
            if a in refs:
                refs.append(r)
                break
    # lone switches / headers join the block they share the most signal nets with
    final = {}
    for a, v in merged.items():
        title, refs = v if isinstance(v, tuple) else (f"{a} {val.get(a, '')}".strip(), v)
        final[a] = [title, refs]
    for a in list(final):
        title, refs = final[a]
        if len(refs) != 1 or re.match(r"(U|IC)\d", a):
            continue
        best, bs = None, 0
        for b, (_, rb) in final.items():
            if b == a or len(rb) == 1 and not re.match(r"(U|IC)\d", b):
                continue
            shared = sum(len(sig[a] & sig[r]) for r in rb)
            if shared > bs:
                best, bs = b, shared
        if best:
            final[best][1] += refs
            del final[a]
    if "" in groups:
        final[""] = ["Other parts", groups[""]]
    return {t: sorted(r, key=natural) for t, r in final.values()}


def natural(r):
    return [int(t) if t.isdigit() else t for t in re.split(r"(\d+)", r)]


def resolve(spec_groups, comps):
    refs = [c["ref"] for c in comps]
    taken, groups = set(), {}
    for title, pats in (spec_groups or {}).items():
        pats = pats.split() if isinstance(pats, str) else list(pats)
        got = []
        for p in pats:
            for r in refs:
                if r not in taken and fnmatch.fnmatchcase(r, p):
                    got.append(r)
                    taken.add(r)
        if got:
            groups[title] = got
    return groups, taken


def page(path):
    """An SVG page without its frame, title block and background: (body, viewBox x, y, w, h)."""
    s = path.read_text(encoding="utf-8")
    vb = [float(v) for v in re.search(r'viewBox="([^"]+)"', s).group(1).split()]
    body = s[s.index(">", s.index("<svg")) + 1: s.rindex("</svg>")]
    body = re.sub(r'<g class="(frame|nav)">.*?</g>', "", body, flags=re.S)
    body = re.sub(r'<rect width="[\d.]+" height="[\d.]+" style="fill:#FFFFFF" />', "", body)
    body = re.sub(r"<style>.*?</style>", "", body, flags=re.S)
    return body, 5.0, 5.0, max(vb[2] - 10, 20), max(vb[3] - 30, 15)


NUM = re.compile(r"-?\d+(?:\.\d+)?")


def part_boxes(body):
    """Bounding boxes of <g class="part" data-ref> groups, in the page's coordinates."""
    boxes = {}
    tx = ty = 0.0
    m = re.search(r'<g transform="translate\((-?[\d.]+) (-?[\d.]+)\)">', body)
    if m:
        tx, ty = float(m.group(1)), float(m.group(2))
    for g in re.finditer(r'<g class="part" data-ref="([^"]+)">(.*?)</g>', body, re.S):
        xs, ys = [], []
        for pts in re.findall(r'points="([^"]+)"', g.group(2)):
            v = [float(n) for n in NUM.findall(pts)]
            xs += v[0::2]
            ys += v[1::2]
        for x, y, w, h in re.findall(r'<rect x="(-?[\d.]+)" y="(-?[\d.]+)" width="([\d.]+)" height="([\d.]+)"', g.group(2)):
            xs += [float(x), float(x) + float(w)]
            ys += [float(y), float(y) + float(h)]
        for x, y in re.findall(r'<circle cx="(-?[\d.]+)" cy="(-?[\d.]+)"', g.group(2)):
            xs.append(float(x))
            ys.append(float(y))
        if xs:
            boxes[g.group(1)] = [min(xs) + tx, min(ys) + ty, max(xs) - min(xs), max(ys) - min(ys)]
    return boxes


def columns(groups, sizes, spec_cols):
    """Groups in columns: the user's order, else balanced by height (connectors left, ICs middle, rest right)."""
    titles = list(groups)
    cols = []
    if spec_cols:
        seen = set()
        for col in spec_cols:
            c = [t for t in col if t in groups and t not in seen]
            seen |= set(c)
            if c:
                cols.append(c)
        rest = [t for t in titles if t not in seen]
        if rest:
            cols.append(rest)
        return cols
    n = max(1, round(math.sqrt(len(titles) * 0.8)))
    total = sum(sizes[t][1] for t in titles)
    target = total / n
    order = sorted(titles, key=lambda t: (0 if re.match(r"(J|P|CN|USB)\d", t) else 1 if re.match(r"(U|IC)\d", t) else 2))
    cur, h = [], 0.0
    for t in order:
        if cur and h + sizes[t][1] > target * 1.15 and len(cols) < n - 1:
            cols.append(cur)
            cur, h = [], 0.0
        cur.append(t)
        h += sizes[t][1] + TITLE_H + PAD
    if cur:
        cols.append(cur)
    return cols


def draw(circuit, name, out_dir, spec=None, placement=None):
    from schematizer import render
    from skidl.schematic_netlist import build_generic_netlist

    spec = spec or {}
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    for p in circuit.parts:
        if not getattr(p, "tag", None):
            p.tag = p.ref
    doc = build_generic_netlist(circuit, top_name=name)
    comps = doc["components"]
    groups, taken = resolve(spec.get("groups"), comps)
    power = power_nets(doc, circuit)
    for title, refs in auto_groups(comps, power, taken, placement).items():
        t = title
        while t in groups:
            t += " "
        groups[t] = refs
    slugs, used = {}, set()
    for t in groups:
        s = slug(t)
        while s in used:
            s += "_"
        used.add(s)
        slugs[t] = s
    g_of = {r: slugs[t] for t, refs in groups.items() for r in refs}
    top = comps[0]["hiertuple"][:1] if comps and comps[0]["hiertuple"] else [""]
    for c in comps:
        c["hiertuple"] = top + [g_of[c["ref"]]]
    doc["sheets"] = [top] + [top + [s] for s in slugs.values()]

    work = out_dir / "groups"
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    render(doc, tool="kicad10", format="svg", filepath=str(work), top_name=name, flatness=0.0,
           seed=int(spec.get("seed", 1)), tries=int(spec.get("tries", 3)), auto_stub=True, label_local_nets=True)

    pages = {}
    for t, s in slugs.items():
        f = work / f"{name}_{s}.svg"
        if f.exists():
            pages[t] = page(f)
    sizes = {t: (p[3], p[4]) for t, p in pages.items()}
    cols = columns(pages, sizes, spec.get("columns"))

    parts_svg, index_groups, index_parts = [], [], {}
    x, max_h = PAD, 0.0
    for col in cols:
        y = PAD
        colw = max(sizes[t][0] for t in col)
        for t in col:
            body, ox, oy, w, h = pages[t]
            title = t.strip()
            parts_svg.append(
                f'<g class="block" data-group="{slugs[t]}">'
                f'<rect x="{x - 2:.2f}" y="{y:.2f}" width="{colw + 4:.2f}" height="{h + TITLE_H + 2:.2f}" rx="2" '
                f'style="fill:#F7F5EE;stroke:#3A6EA5;stroke-width:0.35"/>'
                f'<rect x="{x - 2:.2f}" y="{y:.2f}" width="{colw + 4:.2f}" height="{TITLE_H - 1:.2f}" rx="2" style="fill:#3A6EA5"/>'
                f'<text x="{x:.2f}" y="{y + 4.4:.2f}" style="font-size:3.6px;font-weight:bold;fill:#FFFFFF">{escape(title)}</text>'
                f'<svg x="{x:.2f}" y="{y + TITLE_H:.2f}" width="{w:.2f}" height="{h:.2f}" viewBox="{ox} {oy} {w:.2f} {h:.2f}" '
                f'overflow="visible">{body}</svg></g>')
            index_groups.append({"title": title, "slug": slugs[t], "refs": groups[t],
                                 "rect": [round(x - 2, 2), round(y, 2), round(colw + 4, 2), round(h + TITLE_H + 2, 2)]})
            for ref, (bx, by, bw, bh) in part_boxes(body).items():
                index_parts[ref] = [round(x + bx - ox, 2), round(y + TITLE_H + by - oy, 2), round(bw, 2), round(bh, 2)]
            y += h + TITLE_H + PAD
        max_h = max(max_h, y)
        x += colw + PAD + 4
    W, H = x, max_h
    svg = (f'<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{W:.1f}mm" '
           f'height="{H:.1f}mm" viewBox="0 0 {W:.2f} {H:.2f}">'
           f'<style>text {{ font-family: "DejaVu Sans", Verdana, Arial, sans-serif; }}</style>'
           f'<rect width="{W:.2f}" height="{H:.2f}" style="fill:#FFFFFF"/>' + "".join(parts_svg) + "</svg>")
    (out_dir / f"{name}.svg").write_text(svg, encoding="utf-8")
    (out_dir / "index.json").write_text(json.dumps({"size": [round(W, 2), round(H, 2)], "groups": index_groups,
                                                    "parts": index_parts}, indent=1), encoding="utf-8")
    return [g["title"] for g in index_groups]


def escape(s):
    return s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
