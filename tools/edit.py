"""Edit a board by reference designator: no pcbnew scripts needed. Coordinates are mm from the board's top-left
corner (the same as PLACEMENT); rotation in degrees, counter-clockwise.

    uv run tools/edit.py <board> info [REF ...]          parts: position, rotation, side, size, locked, pad nets
    uv run tools/edit.py <board> move REF X Y [ROT] [top|bottom]
    uv run tools/edit.py <board> nudge REF DX DY          move by
    uv run tools/edit.py <board> rotate REF DEG           rotate by (90, -90, 180 ...)
    uv run tools/edit.py <board> flip REF                 to the other side
    uv run tools/edit.py <board> lock|unlock REF
    uv run tools/edit.py <board> align x|y REF REF ...    line the parts up with the first one
    uv run tools/edit.py <board> distribute x|y REF REF REF ...   even spacing between the first and the last
    uv run tools/edit.py <board> unroute NET_or_REF ...   delete tracks and vias of nets (or of a part's nets)
    uv run tools/edit.py <board> --json '[{"op": "place", "ref": "C2", "by": [-2, 0]}, ...]'   several at once
                                                          (ops: info, place, flip, align, distribute, unroute; see kicad_edit.py)
Options: --keep-tracks  don't delete the moved parts' tracks (by default they are removed: autoroute afterwards).

Every move is saved to the board and written into PLACEMENT in circuits/<board>.py, so build.py --place keeps it.
Afterwards: uv run tools/autoroute.py <board> (routes what is missing), then check.py.
"""

import json
import re
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import CIRCUITS, KICAD_PY, ROOT, board_paths, run  # noqa: E402

OVERRIDE_MARK = "# --- positions set with tools/edit.py or in aipcb Studio (they override the entries above)"


def ops_from_cli(cmd, a, keep):
    num = float
    if cmd == "info":
        return [{"op": "info", "refs": a or None}]
    if cmd == "move":
        if len(a) < 3:
            raise SystemExit("usage: move REF X Y [ROT] [top|bottom]")
        o = {"op": "place", "ref": a[0], "at": [num(a[1]), num(a[2])]}
        for extra in a[3:]:
            if extra.lower() in ("top", "bottom"):
                o["side"] = extra.lower()
            else:
                o["rot"] = num(extra)
        return [o | keep]
    if cmd == "nudge":
        return [{"op": "place", "ref": a[0], "by": [num(a[1]), num(a[2])]} | keep]
    if cmd == "rotate":
        return [{"op": "place", "ref": a[0], "turn": num(a[1]) if len(a) > 1 else 90} | keep]
    if cmd == "flip":
        return [{"op": "flip", "ref": r} | keep for r in a]
    if cmd in ("lock", "unlock"):
        return [{"op": "place", "ref": r, "lock": cmd == "lock"} for r in a]
    if cmd in ("align", "distribute"):
        if not a or a[0] not in ("x", "y"):
            raise SystemExit(f"usage: {cmd} x|y REF REF ...")
        return [{"op": cmd, "axis": a[0], "refs": a[1:]} | keep]
    if cmd == "unroute":
        refs = [t for t in a if re.fullmatch(r"[A-Z]+\d+", t)]
        nets = [t for t in a if t not in refs]
        return [{"op": "unroute", "refs": refs, "nets": nets}]
    raise SystemExit(__doc__)


def call(board, ops):
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False, encoding="utf-8") as f:
        json.dump(ops, f)
    try:
        res = run([KICAD_PY, ROOT / "tools" / "kicad_edit.py", board, f.name], check=False)
    finally:
        Path(f.name).unlink(missing_ok=True)
    if res.returncode != 0:
        msg = (res.stderr.strip().splitlines() or ["kicad_edit failed"])[-1]
        raise SystemExit(msg)
    return json.loads(res.stdout.strip().splitlines()[-1])


def fmt(v):
    return f"{v:g}" if isinstance(v, float) else json.dumps(v)


def write_placement(board, placed):
    """Keep circuits/<board>.py's PLACEMENT in step with the board: edit literal entries in place, otherwise
    (computed entries, loops) keep one override block at the end of the file."""
    path = CIRCUITS / f"{board}.py"
    if not placed or not path.exists():
        return []
    text = path.read_text(encoding="utf-8")
    done, rest = [], {}
    m = re.search(r"^PLACEMENT\s*=\s*\{", text, re.M)
    if m:
        depth, i = 0, m.end() - 1
        while i < len(text):
            depth += {"{": 1, "}": -1}.get(text[i], 0)
            if depth == 0:
                break
            i += 1
        body = text[m.end():i]
        for ref, spec in placed.items():
            lit = re.compile(r'(["\'])' + re.escape(ref) + r'\1\s*:\s*\[[-\d.,\s"\'a-z]*\]')
            if len(lit.findall(body)) == 1 and not re.search(r"PLACEMENT\[[^\]]*" + re.escape(ref), text):
                body = lit.sub(f'"{ref}": [{", ".join(fmt(v) for v in spec)}]', body, count=1)
                done.append(ref)
            else:
                rest[ref] = spec
        text = text[:m.end()] + body + text[i:]
    else:
        rest = dict(placed)
    if rest:
        if OVERRIDE_MARK not in text:
            text = text.rstrip("\n") + "\n\n" + OVERRIDE_MARK + "\n" + ("" if m else "PLACEMENT = {}\n")
        for ref, spec in rest.items():
            line = f'PLACEMENT["{ref}"] = [{", ".join(fmt(v) for v in spec)}]'
            pat = re.compile(r'^PLACEMENT\["' + re.escape(ref) + r'"\] = \[.*\]$', re.M)
            tail_at = text.index(OVERRIDE_MARK)
            head, tail = text[:tail_at], text[tail_at:]
            tail = pat.sub(line, tail) if pat.search(tail) else tail.rstrip("\n") + "\n" + line + "\n"
            text = head + tail
            done.append(ref)
    path.write_text(text if text.endswith("\n") else text + "\n", encoding="utf-8", newline="")
    return done


def main():
    args = [a for a in sys.argv[1:] if a != "--keep-tracks"]
    keep = {"keep_tracks": True} if "--keep-tracks" in sys.argv else {}
    if len(args) < 2 or args[0] in ("-h", "--help"):
        raise SystemExit(__doc__)
    board, cmd, rest = args[0], args[1], args[2:]
    if not board_paths(board)["pcb"].exists():
        raise SystemExit(f"No board {board}: run uv run tools/build.py {board} first")
    if cmd == "--json":
        raw = rest[0] if rest else ""
        ops = json.loads(Path(raw).read_text(encoding="utf-8") if raw and Path(raw).is_file() else raw)
        ops = ops if isinstance(ops, list) else [ops]
        if keep:
            ops = [o | keep for o in ops]
    else:
        ops = ops_from_cli(cmd, rest, keep)
    res = call(board, ops)

    for i in res["info"]:
        nets = " ".join(f"{k}:{v or '-'}" for k, v in i["pads"].items())
        print(f"{i['ref']:<6} {i['value'][:16]:<16} at ({i['at'][0]}, {i['at'][1]}) rot {i['rot']:g} {i['side']:<6} "
              f"size {i['size'][0]}x{i['size'][1]}{' LOCKED' if i['locked'] else ''}  {i['footprint']}  pads {nets}")
    if res["info"]:
        print(f"board {res['board_size'][0]} x {res['board_size'][1]} mm; coordinates in mm from its top-left corner")
    for c in res["changes"]:
        print("EDIT", c)
    written = write_placement(board, res["placement"])
    if written:
        print(f"PLACEMENT updated in circuits/{board}.py for {', '.join(written)}")
    for w in res["warnings"]:
        print("WARNING:", w)
    if any("removed" in c for c in res["changes"]):
        print(f"Next: uv run tools/autoroute.py {board}   (routes the removed connections, keeps the rest)")


if __name__ == "__main__":
    main()
