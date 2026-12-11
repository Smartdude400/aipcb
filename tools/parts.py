"""Find parts: KiCad symbols and footprints (stock and project libraries), pin lists, and JLCPCB/LCSC stock.

    uv run tools/parts.py search <words...>      # symbols and footprints whose name/description match all words
    uv run tools/parts.py symbols <words...>     # symbols only
    uv run tools/parts.py footprints <words...>  # footprints only
    uv run tools/parts.py pins <Lib:Symbol>      # pin numbers, names and types (what SKiDL connects to)
    uv run tools/parts.py lcsc <words...>        # JLCPCB parts: LCSC number, package, stock, price, basic/extended
    uv run tools/parts.py import <C12345>        # LCSC part -> libs/ symbol, footprint and 3D model (easyeda2kicad)

The library index is cached in build/_index/ and rebuilt when a library changes. `lcsc` uses the public
jlcsearch API (jlcsearch.tscircuit.com); it misses some parts, so also try the web for "<part> LCSC".
"""

import json
import re
import shutil
import subprocess
import sys
import urllib.parse
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import BUILD, KICAD_SHARE, LOCAL_FOOTPRINTS, LOCAL_SYMBOLS  # noqa: E402

INDEX = BUILD / "_index"
TOP_SYMBOL = re.compile(r'^\t\(symbol "((?:[^"\\]|\\.)*)"', re.M)
PROP = re.compile(r'\(property "(Description|ki_keywords|Footprint|Datasheet)" "((?:[^"\\]|\\.)*)"')
EXTENDS = re.compile(r'\(extends "((?:[^"\\]|\\.)*)"\)')


def symbol_files():
    stock = sorted((KICAD_SHARE / "symbols").glob("*.kicad_sym"))
    local = sorted(LOCAL_SYMBOLS.glob("*.kicad_sym")) if LOCAL_SYMBOLS.is_dir() else []
    return local + stock


def footprint_libs():
    stock = sorted((KICAD_SHARE / "footprints").glob("*.pretty"))
    local = sorted(LOCAL_FOOTPRINTS.glob("*.pretty")) if LOCAL_FOOTPRINTS.is_dir() else []
    return local + stock


def blocks(text):
    """Yield (name, block text) for each top-level symbol in a .kicad_sym file."""
    starts = [(m.start(), m.group(1)) for m in TOP_SYMBOL.finditer(text)]
    for i, (pos, name) in enumerate(starts):
        end = starts[i + 1][0] if i + 1 < len(starts) else len(text)
        yield name, text[pos:end]


def stamp(paths):
    return sum(int(p.stat().st_mtime) for p in paths) + len(paths)


def load_index(kind):
    """kind = 'symbols' or 'footprints'. Returns a list of entries, building the cache when needed."""
    INDEX.mkdir(parents=True, exist_ok=True)
    srcs = symbol_files() if kind == "symbols" else footprint_libs()
    key = stamp(srcs)
    cache = INDEX / f"{kind}.json"
    if cache.exists():
        data = json.loads(cache.read_text(encoding="utf-8"))
        if data.get("key") == key:
            return data["items"]
    items = []
    if kind == "symbols":
        for f in srcs:
            lib = f.stem
            for name, blk in blocks(f.read_text(encoding="utf-8", errors="replace")):
                props = dict(PROP.findall(blk[:4000]))
                ext = EXTENDS.search(blk[:600])
                items.append({"id": f"{lib}:{name}", "desc": props.get("Description", ""),
                              "kw": props.get("ki_keywords", ""), "fp": props.get("Footprint", ""),
                              "local": f.parent == LOCAL_SYMBOLS, "extends": ext.group(1) if ext else ""})
    else:
        descr = re.compile(r'\(descr "((?:[^"\\]|\\.)*)"')
        tags = re.compile(r'\(tags "((?:[^"\\]|\\.)*)"')
        for d in srcs:
            for f in d.glob("*.kicad_mod"):
                head = f.read_text(encoding="utf-8", errors="replace")[:3000]
                m, t = descr.search(head), tags.search(head)
                items.append({"id": f"{d.stem}:{f.stem}", "desc": m.group(1) if m else "", "kw": t.group(1) if t else "",
                              "local": d.parent == LOCAL_FOOTPRINTS})
    cache.write_text(json.dumps({"key": key, "items": items}), encoding="utf-8")
    return items


def match(items, words, limit):
    words = [w.lower() for w in words]
    hits = []
    for it in items:
        name = it["id"].lower()
        hay = f"{name} {it['desc'].lower()} {it['kw'].lower()}"
        if all(w in hay for w in words):
            score = sum(3 for w in words if w in name) + (5 if it.get("local") else 0) - len(name) / 100
            hits.append((score, it))
    hits.sort(key=lambda h: -h[0])
    return [h[1] for h in hits[:limit]], len(hits)


def show(kind, words, limit=25):
    found, total = match(load_index(kind), words, limit)
    print(f"{kind.upper()} matching {' '.join(words)!r}: {total}" + (f" (showing {limit})" if total > limit else ""))
    for it in found:
        extra = f"  [footprint {it['fp']}]" if it.get("fp") else ""
        tag = " (project)" if it.get("local") else ""
        print(f"  {it['id']}{tag}  {it['desc'][:110]}{extra}")


def pin_rows(sym_id):
    """(rows, props, sym_id) for a symbol: rows are (number, name, electrical type, unit, hidden)."""
    if ":" not in sym_id:  # bare name: find the library
        exact = [it["id"] for it in load_index("symbols") if it["id"].split(":", 1)[1].lower() == sym_id.lower()]
        if len(exact) != 1:
            raise SystemExit("Give the symbol as Lib:Name. " + (f"Candidates: {', '.join(exact[:10])}" if exact else
                             f"Search with: uv run tools/parts.py symbols {sym_id}"))
        sym_id = exact[0]
    lib, _, name = sym_id.partition(":")
    files = [f for f in symbol_files() if f.stem == lib]
    if not files:
        raise SystemExit(f"No symbol library {lib}")
    text = files[0].read_text(encoding="utf-8", errors="replace")
    found = dict(blocks(text))
    if name not in found:
        close = [n for n in found if name.lower() in n.lower()][:10]
        raise SystemExit(f"No symbol {name} in {lib}." + (f" Similar: {', '.join(close)}" if close else ""))
    blk, seen = found[name], {name}
    props = dict(PROP.findall(blk[:4000]))  # the symbol's own description and footprint, not its parent's
    ext = EXTENDS.search(blk[:600])
    while ext and ext.group(1) in found and ext.group(1) not in seen:  # derived symbols take the parent's pins
        seen.add(ext.group(1))
        blk = found[ext.group(1)]
        ext = EXTENDS.search(blk[:600])
    rows = []
    unit = re.compile(r'\(symbol "(?:[^"\\]|\\.)*_(\d+)_(\d+)"')
    cur_unit = "0"
    for piece in re.split(r"(?=\(symbol \"|\(pin )", blk):
        u = unit.match(piece)
        if u:
            cur_unit = u.group(1)
            continue
        m = re.match(r'\(pin (\w+) (\w+)', piece)
        if not m:
            continue
        nm = re.search(r'\(name "((?:[^"\\]|\\.)*)"', piece)
        num = re.search(r'\(number "((?:[^"\\]|\\.)*)"', piece)
        hidden = "(hide yes)" in piece.split("(name")[0]
        rows.append((num.group(1) if num else "?", nm.group(1) if nm else "?", m.group(1), cur_unit, hidden))

    return rows, props, sym_id


def pins(sym_id):
    rows, props, sym_id = pin_rows(sym_id)

    def key(r):
        return (int(r[0]) if r[0].isdigit() else 10**6, r[0])

    print(f"PINS {sym_id}: {len(rows)}  {props.get('Description', '')[:100]}")
    if props.get("Footprint"):
        print(f"  default footprint: {props['Footprint']}")
    for num, nm, typ, u, hid in sorted(rows, key=key):
        print(f"  {num:>5}  {nm:<22} {typ:<14}" + (f" unit {u}" if u != "0" else "") + (" (hidden)" if hid else ""))
    names = [r[1] for r in rows if r[1] not in ("~", "", "?")]
    if len(names) != len(set(names)) or any(r[1] in ("~", "") for r in rows):
        print("NOTE: some pins are unnamed or share a name (e.g. one per unit): connect those by number, part[1].")
    print("Connect by number (part[1]) or by name (part['VCC']); numbers map to footprint pads.")


def _get(url, timeout=20, tries=3):
    """GET with retries: the free parts API often answers 500/503 for a moment."""
    import time
    import urllib.error

    req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) aipcb-parts/1.0"})
    for i in range(tries):
        try:
            with urllib.request.urlopen(req, timeout=timeout) as r:
                return r.read().decode("utf-8", errors="replace")
        except urllib.error.HTTPError as e:
            if e.code < 500 or i == tries - 1:
                raise
        except (urllib.error.URLError, TimeoutError):
            if i == tries - 1:
                raise
        time.sleep(1.5 * (i + 1))


def jlc_search(q, limit=25):
    url = "https://jlcsearch.tscircuit.com/api/search?" + urllib.parse.urlencode({"q": q, "limit": limit})
    try:
        return json.loads(_get(url)).get("components", []) or []
    except (OSError, ValueError) as e:
        print(f"  (jlcsearch failed for {q!r}: {e})")
        return []


def web_lcsc_numbers(q, limit=8):
    """LCSC part numbers from a web search for '<q> LCSC' (product pages are lcsc.com/product-detail/...C123.html)."""
    try:
        page = _get("https://html.duckduckgo.com/html/?" + urllib.parse.urlencode({"q": f"{q} LCSC"}))
    except OSError as e:
        print(f"  (web search failed: {e})")
        return []
    if "anomaly" in page and "result__a" not in page:
        print("  (the web search asked for a human check, so it is unavailable for a while; try again later)")
        return []
    found = []
    for m in re.finditer(r"lcsc\.com(?:%2F|/)product(?:-|%2D)detail(?:%2F|/)[^\"&]*?(C\d{3,})\.html", page):
        if m.group(1) not in found:
            found.append(m.group(1))
    return found[:limit]


PACKAGES = ("01005", "0201", "0402", "0603", "0805", "1206", "1210", "2010", "2512")
MULT = {"p": 1e-12, "n": 1e-9, "u": 1e-6, "µ": 1e-6, "m": 1e-3, "": 1.0, "r": 1.0, "k": 1e3, "meg": 1e6}


def passive(words):
    """('capacitors'|'resistors', filters) for queries like '100nF 0402' or '5.1k 0603', else None."""
    text = " ".join(words).lower().replace(",", ".")
    pkg = next((w for w in PACKAGES if re.search(rf"\b{w}\b", text)), None)
    if not pkg:
        return None
    m = re.search(r"\b(\d+(?:\.\d+)?)\s*([pnuµ])f?\b", text)
    if m:  # 100nF, 4.7uF, 22pF
        return "capacitors", {"package": pkg, "capacitance": f"{float(m.group(1)) * MULT[m.group(2)]:.3e}"}
    m = re.search(r"\b(\d+(?:\.\d+)?)\s*(k|meg|m|r)?(\d*)\s*(?:ohm|Ω|r)?\b", text.replace(pkg, " "))
    if m and ("ohm" in text or "Ω" in text or "res" in text or m.group(2) or m.group(3)):
        val = float(m.group(1) + ("." + m.group(3) if m.group(3) else "")) * MULT[(m.group(2) or "").replace("m", "meg") if m.group(2) == "m" else (m.group(2) or "")]
        return "resistors", {"package": pkg, "resistance": f"{val:g}"}
    return None


def passive_search(kind, filters, limit=12):
    url = f"https://jlcsearch.tscircuit.com/{kind}/list.json?" + urllib.parse.urlencode(filters)
    try:
        rows = json.loads(_get(url)).get(kind, [])
    except Exception as e:  # noqa: BLE001
        print(f"  (jlcsearch {kind} lookup failed: {e})")
        return []
    for r in rows:
        r.setdefault("price", r.get("price1"))
    rows.sort(key=lambda c: (not c.get("is_basic"), not c.get("is_preferred"), -(c.get("stock") or 0)))
    return rows[:limit]


def _norm(t):
    return re.sub(r"[^a-z0-9]", "", str(t).lower())


def relevance(c, q, words):
    """Exact part number first, then the share of query words found in the part's number, package and text."""
    mfr = _norm(c.get("mfr"))
    if _norm(q) and _norm(q) == mfr:
        return 100.0
    hay = " ".join(str(c.get(k) or "") for k in ("mfr", "package", "description")).lower()
    toks = [w.lower() for w in words if w.strip()]
    hits = sum(1 for w in toks if w in hay or (_norm(w) and _norm(w) in _norm(hay)))
    score = 10.0 * hits / max(len(toks), 1)
    if _norm(q) and _norm(q) in mfr:
        score += 20
    return score


def lcsc(words):
    q = " ".join(words)
    comps = jlc_search(q, 40)
    source = "jlcsearch"
    pas = passive(words)
    if pas:
        found = passive_search(*pas)
        if found:
            seen = {str(c.get("lcsc")) for c in found}
            comps = found + [c for c in comps if str(c.get("lcsc")) not in seen]
            source = f"jlcsearch {pas[0]} ({', '.join(f'{k} {v}' for k, v in pas[1].items())}) + text search"
            for c in found:
                c["_exact"] = True
    if not any(c.get("is_basic") for c in comps) and not re.fullmatch(r"C\d+", q, re.I):
        # jlcsearch misses many common parts; LCSC's own product pages found by a web search are better
        seen = {str(c.get("lcsc")) for c in comps}
        extra = []
        for code in web_lcsc_numbers(q):
            if code[1:] in seen:
                continue
            hit = [c for c in jlc_search(code, 3) if str(c.get("lcsc")) == code[1:]]
            extra += hit or [{"lcsc": code[1:], "mfr": "?", "package": "?", "stock": None, "price": None,
                              "description": "found on lcsc.com (stock unknown: open the product page)"}]
        if extra:
            comps = extra + comps
            source = "web search of lcsc.com + jlcsearch"
    for c in comps:
        c["_score"] = 50.0 if c.get("_exact") else relevance(c, q, words)
    if any(c["_score"] > 0 for c in comps):
        comps = [c for c in comps if c["_score"] > 0]  # drop results that match none of the words
    comps.sort(key=lambda c: (-c["_score"], not c.get("is_basic"), -(c.get("stock") or 0)))
    comps = comps[:25]
    print(f"LCSC matching {q!r}: {len(comps)} via {source} (best match first, then basic parts, then by stock)")
    for c in comps:
        kind = "basic" if c.get("is_basic") else ("preferred" if c.get("is_preferred") else "extended")
        stock = c.get("stock")
        stock = "?" if stock is None else stock
        print(f"  C{c.get('lcsc', '?')!s:<9} {str(c.get('mfr') or '')[:28]:<28} {str(c.get('package') or '')[:16]:<16} "
              f"stock {stock!s:>9}  ${c.get('price')}  {kind}  {(c.get('description') or '')[:70]}")
    if not comps:
        print("  nothing found: try fewer words, the bare part number, or search the web for '<part> LCSC'")
    elif not any(c.get("is_basic") for c in comps):
        print("NOTE: no JLCPCB basic part in these results. Extended parts cost a setup fee per part type. For common "
              "passives, search the web for 'JLCPCB basic <value> <package>' (e.g. C1525 is a basic 100nF 0402).")
    print("Check the package and pinout against the datasheet before using a number.")


def import_part(code):
    code = code.upper()
    if not re.fullmatch(r"C\d+", code):
        raise SystemExit("Give an LCSC number like C6186")
    exe = shutil.which("easyeda2kicad")
    if not exe:
        raise SystemExit(
            "Importing LCSC parts needs easyeda2kicad, which is not installed. Add it to the project with\n"
            "    uv add easyeda2kicad\n"
            "then run this again. Until then, use a stock KiCad symbol and footprint and set lcsc=\"" + code + "\".")
    LOCAL_SYMBOLS.mkdir(parents=True, exist_ok=True)
    LOCAL_FOOTPRINTS.mkdir(parents=True, exist_ok=True)
    base = LOCAL_SYMBOLS / "LCSC"
    res = subprocess.run([exe, "--full", f"--lcsc_id={code}", f"--output={base}", "--overwrite"],
                         capture_output=True, text=True, encoding="utf-8", errors="replace")
    sys.stdout.write(res.stdout[-2000:])
    if res.returncode != 0:
        sys.stderr.write(res.stderr[-2000:])
        raise SystemExit(f"easyeda2kicad failed for {code}")
    # easyeda2kicad writes LCSC.kicad_sym, LCSC.pretty and LCSC.3dshapes next to each other; footprints belong in
    # libs/footprints so the board sync finds them.
    src = LOCAL_SYMBOLS / "LCSC.pretty"
    dst = LOCAL_FOOTPRINTS / "LCSC.pretty"
    if src.is_dir():
        dst.mkdir(parents=True, exist_ok=True)
        for f in src.glob("*.kicad_mod"):
            shutil.move(str(f), dst / f.name)
        shutil.rmtree(src, ignore_errors=True)
    names = re.findall(r'^\t\(symbol "([^"]+)"', (LOCAL_SYMBOLS / "LCSC.kicad_sym").read_text(encoding="utf-8"), re.M)
    print(f"IMPORTED {code}: symbols in libs/symbols/LCSC.kicad_sym ({len(names)} total), footprints in "
          f"libs/footprints/LCSC.pretty. Use Part(\"LCSC\", \"<symbol>\", footprint=\"LCSC:<footprint>\", lcsc=\"{code}\")"
          " and check the pins with: uv run tools/parts.py pins LCSC:<symbol>")


def main():
    if len(sys.argv) < 3 or sys.argv[1] not in ("search", "symbols", "footprints", "pins", "lcsc", "import"):
        raise SystemExit(__doc__)
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "search":
        show("symbols", args, 20)
        show("footprints", args, 20)
    elif cmd in ("symbols", "footprints"):
        show(cmd, args, 40)
    elif cmd == "pins":
        pins(args[0])
    elif cmd == "lcsc":
        lcsc(args)
    else:
        import_part(args[0])


if __name__ == "__main__":
    main()
