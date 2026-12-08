"""Check and preview footprints, including custom ones in libs/footprints/<Lib>.pretty.

    uv run tools/footprint.py check <Lib:Name>   # parse it, list pads, warn about problems, render a preview
    uv run tools/footprint.py list [Lib]         # project footprint libraries, or the footprints in one

`check` writes build/_footprints/<Name>.svg (2D, all layers) and <Name>.png (3D top view). A footprint KiCad
can't parse fails here with KiCad's error, before it breaks a board build.

Writing a custom footprint: create libs/footprints/<Lib>.pretty/<Name>.kicad_mod (KiCad s-expression; copy a
similar stock footprint from the KiCad footprints folder as a start), use it as footprint="<Lib>:<Name>" in the
circuit, run `check`, then build. Pad numbers must match the symbol's pin numbers.
"""

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import BUILD, KICAD_CLI, KICAD_PY, KICAD_SHARE, LOCAL_FOOTPRINTS, ROOT, footprint_dir, run  # noqa: E402

OUT = BUILD / "_footprints"


def syntax_problem(path):
    """Unbalanced parentheses or an unterminated string in an s-expression file, with the line; None if fine."""
    text = path.read_text(encoding="utf-8", errors="replace")
    line, in_str, esc, opened, str_line = 1, False, False, [], 0
    for ch in text:
        if ch == "\n":
            line += 1
        if in_str:
            if esc:
                esc = False
            elif ch == "\\":
                esc = True
            elif ch == '"':
                in_str = False
            continue
        if ch == '"':
            in_str, str_line = True, line
        elif ch == "(":
            opened.append(line)
        elif ch == ")":
            if not opened:
                return f"line {line}: ')' without a matching '('"
            opened.pop()
    if in_str:
        return f"line {str_line}: a string is never closed (missing \")"
    if opened:
        return f"line {opened[-1]}: '(' is never closed ({len(opened)} missing ')')"
    if not text.lstrip().startswith("(footprint"):
        return "the file must start with (footprint \"Name\" ...)"
    return None


def check(fpid):
    if ":" not in fpid:
        raise SystemExit("Give the footprint as Lib:Name, e.g. MyParts:SOT-23-6_Custom")
    lib, _, name = fpid.partition(":")
    try:
        libdir = footprint_dir(lib)
    except FileNotFoundError:
        raise SystemExit(f"No footprint library {lib}: create libs/footprints/{lib}.pretty/ and put {name}.kicad_mod in it")
    if not (libdir / f"{name}.kicad_mod").exists():
        have = sorted(f.stem for f in libdir.glob("*.kicad_mod"))
        raise SystemExit(f"No {name}.kicad_mod in {libdir}" + (f". It has: {', '.join(have[:15])}" if have else ""))
    bad = syntax_problem(libdir / f"{name}.kicad_mod")
    if bad:
        raise SystemExit(f"{fpid} has a syntax error, {bad}. KiCad can't load it.")
    # one broken file makes KiCad reject the whole library, for every board that uses it
    broken = [f"{f.name} ({p})" for f in sorted(libdir.glob("*.kicad_mod")) if (p := syntax_problem(f))]
    if broken:
        print(f"WARNING: other footprints in {lib} are broken, so KiCad will refuse the whole library: " + "; ".join(broken))
    OUT.mkdir(parents=True, exist_ok=True)
    res = run([KICAD_PY, ROOT / "tools" / "kicad_fp.py", fpid, OUT], check=False)
    if res.returncode != 0:
        sys.stderr.write((res.stdout + res.stderr)[-1500:])
        raise SystemExit(f"KiCad could not load {fpid}: the file parses but KiCad rejected it (check the keywords "
                         "against a stock footprint)")
    report = json.loads(res.stdout.strip().splitlines()[-1])
    svg = run([KICAD_CLI, "fp", "export", "svg", "--fp", name, "-o", OUT, libdir], check=False)
    png = OUT / f"{name}.png"
    rnd = run([KICAD_CLI, "pcb", "render", "--side", "top", "--quality", "basic", "--background", "opaque",
               "-w", "800", "-h", "600", "-o", png, OUT / f"{name}.kicad_pcb"], check=False)

    print(f"FOOTPRINT {fpid}: {report['pad_count']} pads, {report['size_mm'][0]} x {report['size_mm'][1]} mm")
    for p in report["pads"]:
        drill = f", drill {p['drill']}" if p["drill"] else ""
        print(f"  pad {p['num'] or '-':>4} {p['type']:<12} at ({p['pos'][0]}, {p['pos'][1]}) size {p['size'][0]} x {p['size'][1]}{drill}")
    print("  layers:", ", ".join(report["layers"]) or "-")
    for w in report["warnings"]:
        print("WARNING:", w)
    if report["duplicate_pad_numbers"]:
        print("NOTE: pads sharing a number (fine for thermal/shield pads):", ", ".join(report["duplicate_pad_numbers"]))
    print(f"preview: {OUT / (name + '.svg')}" if svg.returncode == 0 else "WARNING: SVG export failed")
    print(f"render:  {png}" if rnd.returncode == 0 and png.exists() else "WARNING: 3D render failed")


def list_libs(lib=None):
    if lib:
        d = footprint_dir(lib)
        for f in sorted(d.glob("*.kicad_mod")):
            print(f"{lib}:{f.stem}")
        return
    libs = sorted(LOCAL_FOOTPRINTS.glob("*.pretty")) if LOCAL_FOOTPRINTS.is_dir() else []
    print("Project footprint libraries (libs/footprints):", ", ".join(p.stem for p in libs) or "none yet")
    print(f"Stock KiCad libraries: {len(list((KICAD_SHARE / 'footprints').glob('*.pretty')))} in {KICAD_SHARE / 'footprints'}")


def main():
    if len(sys.argv) < 2 or sys.argv[1] not in ("check", "list"):
        raise SystemExit(__doc__)
    if sys.argv[1] == "check":
        if len(sys.argv) < 3:
            raise SystemExit("usage: uv run tools/footprint.py check <Lib:Name>")
        check(sys.argv[2])
    else:
        list_libs(sys.argv[2] if len(sys.argv) > 2 else None)


if __name__ == "__main__":
    main()
