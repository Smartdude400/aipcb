"""Simulate a whole board as a circuit with ngspice: what happens when you plug it in.

    uv run tools/circuitsim.py <board> [--seconds 4] [--set +V=9] [--press SW1]

Every part with a model becomes SPICE: resistors, capacitors, inductors, LEDs (by colour), diodes, NPN/PNP
transistors, MOSFETs, 555 timers, linear regulators, push buttons (open unless --press). Supplies come from the
power connectors (the rail voltage from the net name, else --set NET=V, else 5 V). Logic chips without a SPICE
model (CD4017 counter, 4069/74HC04 inverters) are run in Python between passes: pass 1 finds their inputs, their
outputs then drive pass 2. Parts without a model are left out and listed.
Writes build/<board>/sim.json: time, each LED's current, every net's voltage, notes, the SPICE deck.
"""

import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import BUILD, board_paths  # noqa: E402

LED_VF = {"RED": 2.0, "ORANGE": 2.0, "AMBER": 2.0, "YELLOW": 2.1, "GREEN": 2.9, "BLUE": 3.0, "WHITE": 3.0, "PINK": 3.0}


def num(v):
    m = re.match(r"^\s*([\d.]+)\s*(meg|[pnuµmkKMRG]?)(\d*)", str(v).replace(",", "."))
    if not m:
        return None
    x = float(m.group(1) + ("." + m.group(3) if m.group(3) else ""))
    return x * {"p": 1e-12, "n": 1e-9, "u": 1e-6, "µ": 1e-6, "m": 1e-3, "": 1, "R": 1, "k": 1e3, "K": 1e3, "M": 1e6,
                "meg": 1e6, "G": 1e9}[m.group(2)]


class Deck:
    def __init__(self, board, sets, pressed):
        import partlab
        from power import volts
        self.b = board
        self.volts = volts
        self.sets = sets
        self.pressed = set(pressed)
        self.lines, self.notes, self.leds, self.skipped = [], [], {}, []
        self.digital = []  # (ref, kind)
        self.node = {}
        self.partlab = partlab

    def n(self, net):
        if not net or self.b.is_gnd(net):
            return "0" if net else f"nc{len(self.node)}"
        if net not in self.node:
            self.node[net] = f"n{len(self.node) + 1}"
        return self.node[net]

    def pin(self, ref, *names):
        for nm in names:
            for num_, pname in self.b.names[ref].items():
                if re.fullmatch(nm, pname, re.I):
                    return self.b.parts[ref]["pins"].get(num_)
        return None

    def build(self, digital_out=None):
        b = self.b
        self.lines, self.notes, self.leds, self.skipped, self.digital = [], [], {}, [], []
        self.models = set()
        supplies = {}
        L = self.lines
        for ref, p in sorted(b.parts.items()):
            sym = p["symbol"]
            lib, name = sym.split(":", 1)
            k = b.kind(ref)
            pins = p["pins"]
            val = p["value"]
            up = name.upper()
            if k == "R":
                r = num(val) or 1e3
                L.append(f"R{ref} {self.n(pins.get('1'))} {self.n(pins.get('2'))} {r:.6g}")
            elif k == "C":
                c = num(val) or 1e-7
                L.append(f"C{ref} {self.n(pins.get('1'))} {self.n(pins.get('2'))} {c:.6g}")
            elif lib == "Device" and re.match(r"^L(_|$)", up):
                L.append(f"L{ref} {self.n(pins.get('1'))} {self.n(pins.get('2'))} {num(val) or 1e-5:.6g}")
            elif lib == "Device" and up.startswith(("FERRITE", "FUSE", "POLYFUSE", "JUMPER", "NET")):
                L.append(f"R{ref} {self.n(pins.get('1'))} {self.n(pins.get('2'))} 0.05")
            elif k == "LED":
                col = re.search(r"red|orange|amber|yellow|green|blue|white|pink", val, re.I)
                col = col.group(0).upper() if col else "RED"
                vf = LED_VF[col]
                isat = 0.02 / (2.718281828 ** ((vf - 0.04) / (2 * 0.025865)) - 1)
                a, kk = self.pin(ref, "A"), self.pin(ref, "K")
                L.append(f"V{ref} {self.n(a)} {ref}_a 0")
                L.append(f"D{ref} {ref}_a {self.n(kk)} DLED_{col}")
                self.models.add(f".model DLED_{col} D(IS={isat:.4e} N=2 RS=2 CJO=15p)")
                self.leds[ref] = col
            elif lib.startswith("Diode") or (lib == "Device" and up.startswith("D")):
                a, kk = self.pin(ref, "A"), self.pin(ref, "K")
                model = "DSCH" if "SCHOTTKY" in up or re.match(r"SS\d|1N58|BAT", val, re.I) else "DZ" if "ZENER" in up else "DSI"
                L.append(f"D{ref} {self.n(a)} {self.n(kk)} {model}")
                bv = num(re.search(r"(\d+[.,]?\d*)V", val).group(1)) if model == "DZ" and re.search(r"(\d+[.,]?\d*)V", val) else 5.1
                self.models |= {".model DSI D(IS=2.5e-9 N=1.75 RS=0.6 CJO=4p)", ".model DSCH D(IS=1e-6 N=1.05 RS=0.05 CJO=50p)",
                                f".model DZ D(IS=1e-12 N=1.1 RS=1 BV={bv} IBV=5m)"}
            elif "NPN" in up or "PNP" in up:
                bb, c, e = self.pin(ref, "B"), self.pin(ref, "C"), self.pin(ref, "E")
                t = "QPNP" if "PNP" in up else "QNPN"
                L.append(f"Q{ref} {self.n(c)} {self.n(bb)} {self.n(e)} {t}")
                self.models |= {".model QNPN NPN(IS=1e-14 BF=200 VAF=100 CJE=10p CJC=5p TF=0.4n)",
                                ".model QPNP PNP(IS=1e-14 BF=150 VAF=80 CJE=10p CJC=6p TF=0.5n)"}
            elif lib.startswith("Transistor_FET") or "MOS" in up:
                d, g, s = self.pin(ref, "D"), self.pin(ref, "G"), self.pin(ref, "S")
                pch = "P-CH" in p.get("description", "").upper() or "PMOS" in up or name in ("FDS9435A", "AO3401A", "DMG2305UX", "Si2301CDS")
                L.append(f"M{ref} {self.n(d)} {self.n(g)} {self.n(s)} {self.n(s)} {'MPCH' if pch else 'MNCH'}")
                self.models |= {".model MNCH NMOS(LEVEL=1 VTO=1.2 KP=8 LAMBDA=0.01 CGSO=1n)",
                                ".model MPCH PMOS(LEVEL=1 VTO=-1.2 KP=6 LAMBDA=0.01 CGSO=1n)"}
            elif lib == "Timer" and re.search(r"555", up + val):
                self.add_555(ref)
            elif lib.startswith("Regulator_Linear"):
                vin, vout = self.pin(ref, "VI", "VIN", "IN", "V_IN"), self.pin(ref, "VO", "VOUT", "OUT", "V_OUT")
                m = re.search(r"(\d+)[.V](\d+)", name + " " + val)
                vo = float(f"{m.group(1)}.{m.group(2)}") if m else (self.volts(vout) or 3.3)
                L.append(f"B{ref} {ref}_o 0 V=min({vo}, max(0, V({self.n(vin)}) - 1.0))")
                L.append(f"R{ref} {ref}_o {self.n(vout)} 0.05")
                L.append(f"G{ref} {self.n(vin)} 0 {ref}_o {self.n(vout)} 20")  # input carries the output current
                supplies[vout] = ref
            elif lib.startswith("Switch"):
                a, c = pins.get("1"), pins.get("2")
                L.append(f"R{ref} {self.n(a)} {self.n(c)} {0.05 if ref in self.pressed else 1e9}")
            elif re.search(r"4017", name + val):
                self.digital.append((ref, "4017"))
            elif re.search(r"^(74\w*04|4069)", name) or re.search(r"4069|74HC04", val):
                self.digital.append((ref, "inv"))
            elif lib.startswith(("Connector", "Battery")) or name.startswith("Battery"):
                for pnum, net in pins.items():
                    if net and b.is_supply(net) and net not in supplies:
                        v = self.sets.get(net) or self.volts(net) or 5.0
                        supplies[net] = ref
                        L.append(f"VSUP_{ref}_{pnum} {ref}_{pnum}_s 0 PWL(0 0 1m {v})")
                        L.append(f"RSUP_{ref}_{pnum} {ref}_{pnum}_s {self.n(net)} 0.05")
                        self.notes.append(f"{ref} feeds {net} with {v:g} V")
            elif lib in ("power",):
                continue
            else:
                self.skipped.append(f"{ref} ({p['value']})")
        for ref, kind in self.digital:
            self.add_digital(ref, kind, (digital_out or {}).get(ref))
        L += sorted(self.models)
        return supplies

    def add_555(self, ref):
        L = self.lines
        g = lambda *nm: self.n(self.pin(ref, *nm))  # noqa: E731
        vcc, gnd, trig, out, rst, cv, thr, dis = (g("VCC|V\\+"), g("GND"), g("TR|TRIG"), g("Q|OUT"), g("R|RST|RESET"),
                                                    g("CV|CONT"), g("THR|THRES"), g("DIS|DISCH"))
        p = f"X{ref}_"
        L += [f"R{p}1 {vcc} {cv} 5k", f"R{p}2 {cv} {p}m 5k", f"R{p}3 {p}m {gnd} 5k",
              # SR latch: set when TRIG < CV/2, reset when THR > CV or RESET low; the RC keeps the state
              f"B{p}s {p}sn 0 V=(V({rst})-V({gnd}) < 0.7) ? 0 : ((V({trig}) < V({cv})/2) ? 1 : ((V({thr}) > V({cv})) ? 0 : (V({p}st) > 0.5 ? 1 : 0)))",
              f"R{p}s {p}sn {p}st 1k", f"C{p}s {p}st 0 2n",
              f"B{p}o {p}oi 0 V=V({p}st) > 0.5 ? max(V({vcc}) - 1.4, 0) : V({gnd}) + 0.05",
              f"R{p}o {p}oi {out} 15",
              f"B{p}c {p}ctl 0 V=1 - V({p}st)",
              f"S{p}d {dis} {gnd} {p}ctl 0 SW555",
              f"R{p}q {vcc} {gnd} 1.5k"]
        self.models.add(".model SW555 SW(VT=0.5 VH=0.1 RON=10 ROFF=1e9)")

    def add_digital(self, ref, kind, wave):
        """Outputs of logic chips as voltage sources from the previous pass (none on the first pass)."""
        outs = self.digital_outputs(ref, kind)
        vdd = self.pin(ref, "VDD|VCC")
        self.lines.append(f"R{ref}_q {self.n(vdd)} 0 20k")
        if not wave:
            return
        for name, net in outs:
            pts = wave.get(name)
            if not pts or not net:
                continue
            pwl = " ".join(f"{t:.6g} {v:.4g}" for t, v in pts)
            self.lines.append(f"V{ref}_{name} {ref}_{name}_d 0 PWL({pwl})")
            self.lines.append(f"R{ref}_{name} {ref}_{name}_d {self.n(net)} 200")

    def digital_outputs(self, ref, kind):
        out = []
        for num_, pname in self.b.names[ref].items():
            if (kind == "4017" and re.fullmatch(r"Q\d|COUT", pname, re.I)) or (kind == "inv" and re.match(r"^[YQ]|OUT", pname)):
                out.append((pname, self.b.parts[ref]["pins"].get(num_)))
        return out


def eval_digital(deck, ref, kind, t, nets_v, vdd_v):
    """Python model of a logic chip: output waveforms [(t, v)] per output pin from its input voltages."""
    import numpy as np
    pin_v = lambda *nm: nets_v.get(deck.pin(ref, *nm))  # noqa: E731
    hi = lambda v: (v is not None) and (np.asarray(v) > vdd_v / 2)  # noqa: E731
    waves = {}
    if kind == "4017":
        clk, rst, en = pin_v("CLK|CP0"), pin_v("RESET|MR|RST"), pin_v("CKEN|~?CP1|CE|EN|INH")
        if clk is None:
            return {}
        c = hi(clk)
        r = hi(rst) if rst is not None else np.zeros_like(c)
        e = hi(en) if en is not None else np.zeros_like(c)
        state = np.zeros(len(t), dtype=int)
        s = 0
        for i in range(1, len(t)):
            if r[i]:
                s = 0
            elif c[i] and not c[i - 1] and not e[i]:
                s = (s + 1) % 10
            state[i] = s
        for k in range(10):
            q = (state == k).astype(float) * vdd_v
            waves[f"Q{k}"] = edges_to_pwl(t, q)
        waves["Cout"] = edges_to_pwl(t, (state < 5).astype(float) * vdd_v)
    elif kind == "inv":
        for num_, pname in deck.b.names[ref].items():
            m = re.match(r"^[AI](\d*)$", pname)
            if m:
                v = nets_v.get(deck.b.parts[ref]["pins"].get(num_))
                if v is not None:
                    outname = next((n for n in deck.b.names[ref].values() if re.fullmatch(rf"[YQ]{m.group(1)}", n)), None)
                    if outname:
                        waves[outname] = edges_to_pwl(t, (~hi(v)).astype(float) * vdd_v)
    return waves


def edges_to_pwl(t, v, rise=2e-5):
    pts = [(0.0, float(v[0]))]
    for i in range(1, len(v)):
        if v[i] != v[i - 1]:
            pts.append((float(t[i]), float(v[i - 1])))
            pts.append((float(t[i]) + rise, float(v[i])))
    pts.append((float(t[-1]) + 1e-3, float(v[-1])))
    return pts


def run(name, seconds=4.0, sets=None, pressed=()):
    import numpy as np
    import partlab
    from spice import simulate
    paths = board_paths(name)
    netlist = json.loads(paths["netlist_json"].read_text(encoding="utf-8"))
    board = partlab.Board(netlist)
    deck = Deck(board, sets or {}, pressed)
    digital_out = {}
    step = min(seconds / 4000, 1e-3)
    vecs, passes = None, 0
    for passes in range(1, 4):
        supplies = deck.build(digital_out)
        if not supplies:
            return {"board": name, "ok": False, "error": "no supply: nothing feeds the board (a power connector, battery or USB socket)",
                    "skipped": deck.skipped}
        lines = deck.lines + [f".tran {step:.4g} {seconds:.4g} 0 {step:.4g}", ".options method=gear reltol=1e-3 rshunt=1e9"]
        vecs = simulate(lines)
        if not deck.digital:
            break
        t = vecs["time"]
        nets_v = {net: vecs.get(f"v({node})") for net, node in deck.node.items()}
        new = {}
        for ref, kind in deck.digital:
            vdd = nets_v.get(deck.pin(ref, "VDD|VCC"))
            vdd_v = float(np.max(vdd)) if vdd is not None else 5.0
            new[ref] = eval_digital(deck, ref, kind, t, nets_v, vdd_v)
        same = all(json.dumps(new[r]) == json.dumps(digital_out.get(r)) for r in new)
        digital_out = new
        if same:
            break
    t = vecs["time"]
    grid = np.linspace(0, seconds, 2001)
    out_nets = {}
    for net, node in deck.node.items():
        v = vecs.get(f"v({node})")
        if v is not None:
            out_nets[net] = [round(float(x), 4) for x in np.interp(grid, t, v)]
    leds = {}
    notes = list(deck.notes)
    late = []
    for ref, col in sorted(deck.leds.items(), key=lambda kv: (re.sub(r"\d+", "", kv[0]), int(re.sub(r"\D", "", kv[0]) or 0))):
        i = vecs.get(f"i(v{ref.lower()})")
        if i is None:
            continue
        ig = np.interp(grid, t, i)
        leds[ref] = {"color": col, "i": [round(float(x) * 1e3, 3) for x in ig]}
        on = ig > max(1e-4, 0.5 * float(ig.max()))
        rises = np.flatnonzero(on[1:] & ~on[:-1])
        if len(rises) >= 2:
            per = float(np.mean(np.diff(grid[rises])))
            notes.append(f"{ref} blinks at {1 / per:.2g} Hz (on {np.mean(on[rises[0]:]) * 100:.0f} % of the time, {ig.max() * 1e3:.1f} mA)")
        elif on.mean() > 0.95:
            notes.append(f"{ref} is on ({ig[-1] * 1e3:.1f} mA)")
        elif not on.any() or ig.max() < 1e-4:
            if deck.digital and any(r != ref for r in deck.leds):
                late.append(ref)
            else:
                notes.append(f"{ref} stays dark ({ig.max() * 1e3:.2f} mA at most)")
        else:
            notes.append(f"{ref} lights {on.mean() * 100:.0f} % of the time ({ig.max() * 1e3:.1f} mA)")
    if late:
        notes.append(f"{', '.join(late)} didn't light in the {seconds:g} s simulated: simulate longer to see them")
    if deck.skipped:
        notes.append("Not simulated (no model): " + ", ".join(deck.skipped[:12]))
    if deck.digital:
        notes.append(f"Logic chips run in Python ({', '.join(r for r, _ in deck.digital)}), {passes} passes")
    res = {"board": name, "ok": True, "mode": "circuit", "seconds": seconds, "t": [round(float(x), 5) for x in grid],
           "leds": leds, "nets": out_nets, "notes": notes, "deck": deck.lines, "skipped": deck.skipped,
           "sources": deck.notes}
    (paths["build"] / "sim.json").write_text(json.dumps(res), encoding="utf-8")
    return res


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    if not argv or argv[0] in ("-h", "--help"):
        print(__doc__)
        return 0
    name, rest = argv[0], argv[1:]
    seconds, sets, pressed = 4.0, {}, []
    while rest:
        a = rest.pop(0)
        if a == "--seconds":
            seconds = float(rest.pop(0))
        elif a == "--set":
            k, _, v = rest.pop(0).partition("=")
            sets[k] = float(v)
        elif a == "--press":
            pressed.append(rest.pop(0))
    res = run(name, seconds, sets, pressed)
    if not res["ok"]:
        print(f"CIRCUIT {name}: {res['error']}")
        return 1
    print(f"CIRCUIT {name}: {seconds:g} s simulated, {len(res['leds'])} LEDs, {len(res['nets'])} nets -> {BUILD / name / 'sim.json'}")
    for n in res["notes"]:
        print("  " + n)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
