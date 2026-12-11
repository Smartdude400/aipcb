"""Parts Lab: test popular parts in software, alone on a bench or as they are used on your board.

    uv run tools/partlab.py list                         # the catalog (tools/partlab_catalog.py)
    uv run tools/partlab.py run <part> [--set k=v ...] [--bench <type>] [--offline]
                                                         # library tests + simulated benches for one part
    uv run tools/partlab.py test [<part> ...] [--offline] # the whole suite: every part, every test
    uv run tools/partlab.py bench <type> [--set k=v ...] # one bench without a catalog part (led, i2c, ldo, ...)
    uv run tools/partlab.py board <board> [--quiet]      # check the parts on a board (datasheet rules + benches)
    uv run tools/partlab.py catalog                      # write build/_partlab/catalog.json (for Studio)
    uv run tools/partlab.py selftest                     # a made-up board with one mistake per board rule
    uv run tools/partlab.py <board> [command ...]        # = board <board>, or a command after the board name

Library tests: the KiCad symbol and footprint load, every symbol pin has a pad, the key pins match the datasheet,
and the LCSC number is the right part and in stock (online; cached a day; --offline skips it).
Benches are small experiments with datasheet values, most simulated with ngspice (tools/spice.py):
  led       LED + series resistor: current, resistor power, I-V curve
  ws2812    addressable LED data line: logic level against VIH = 0.7 VDD, edge, strip current
  ldo       linear regulator: output against input (dropout), dissipation, junction temperature
  i2c       open-drain bus: rise time against the I2C spec, pull-up sink current
  onewire   1-Wire line: rise time after release against the 15 us sample point
  spi       fast clock line: edge at the receiver against the half period
  pdn       decoupling: supply impedance from 1 kHz to 1 GHz against the target impedance
  crystal   crystal + load capacitors: load capacitance and frequency error in ppm
  usbc      USB-C CC pins: what a charger sees with your Rd resistors (and with an e-marked cable)
  mosfet    N-MOSFET switch: on-resistance at your gate voltage, gate edge, losses, temperature
  diode     Schottky diode: forward drop, loss, temperature
  charger   TP4056 Li-ion charger: PROG current, dissipation, thermal limit
  timer     555 astable: frequency and duty from a simulated oscillation
  motor     H-bridge + DC motor: PWM current ripple, driver loss
Results: build/_partlab/parts/<part>.json, build/_partlab/results.json (suite), build/<board>/partlab.json.
"""

import json
import math
import re
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import BUILD, footprint_dir  # noqa: E402
from partlab_catalog import BY_ID, CATEGORIES, PARTS  # noqa: E402

OUT = BUILD / "_partlab"
RANK = {"pass": 0, "info": 0, "skip": 0, "warn": 1, "fail": 2}


def worst(statuses, default="pass"):
    statuses = list(statuses)
    return max(statuses, key=lambda s: RANK.get(s, 0)) if statuses else default


def e24(x):
    """Nearest E24 value."""
    if x <= 0:
        return x
    base = [1.0, 1.1, 1.2, 1.3, 1.5, 1.6, 1.8, 2.0, 2.2, 2.4, 2.7, 3.0, 3.3, 3.6, 3.9, 4.3, 4.7, 5.1, 5.6, 6.2, 6.8,
            7.5, 8.2, 9.1, 10.0]
    d = 10 ** math.floor(math.log10(x))
    return min((b * d for b in base), key=lambda v: abs(math.log(v / x)))


def eng(x, unit=""):
    if x is None:
        return "-"
    a = abs(x)
    for f, p in ((1e9, "G"), (1e6, "M"), (1e3, "k"), (1, ""), (1e-3, "m"), (1e-6, "u"), (1e-9, "n"), (1e-12, "p")):
        if a >= f * 0.9995 or f == 1e-12:
            return f"{x / f:.3g} {p}{unit}".strip()
    return f"{x:g} {unit}"


def pts(xs, ys, n=360):
    xs, ys = list(xs), list(ys)
    step = max(1, len(xs) // n)
    out = [[float(f"{x:.6g}"), float(f"{y:.6g}")] for x, y in zip(xs[::step], ys[::step])]
    if xs and (len(xs) - 1) % step:
        out.append([float(f"{xs[-1]:.6g}"), float(f"{ys[-1]:.6g}")])
    return out


def metric(name, value, unit, status="pass", limit=""):
    return {"name": name, "value": None if value is None else float(f"{value:.5g}"), "unit": unit,
            "status": status, "limit": limit}


# ---------------------------------------------------------------------------------------------- benches
P = lambda key, label, unit, default, lo, hi, step=0.0, log=False, choices=None: dict(  # noqa: E731
    key=key, label=label, unit=unit, value=default, min=lo, max=hi, step=step, log=log, choices=choices)

BENCHES = {
    "led": ("LED + series resistor", [P("vs", "Supply", "V", 3.3, 1.5, 24, 0.1), P("r", "Series resistor", "ohm", 330, 1, 100000, log=True),
                                      P("vf", "Forward voltage", "V", 2.0, 1.5, 4.0, 0.05), P("if_test", "Rated current", "mA", 20, 1, 100, 1),
                                      P("if_max", "Max current", "mA", 25, 1, 150, 1), P("io_ma", "GPIO limit (0: none)", "mA", 0, 0, 50, 1)]),
    "ws2812": ("Addressable LED data line", [P("vdd", "LED supply", "V", 5.0, 3.3, 5.5, 0.1), P("vlogic", "MCU logic high", "V", 3.3, 1.8, 5.0, 0.1),
                                             P("r_series", "Series resistor", "ohm", 330, 0, 2000, 10), P("c_pf", "Line capacitance", "pF", 30, 5, 500, 5),
                                             P("count", "LEDs", "", 8, 1, 1000, 1), P("ma_led", "Current per LED, full white", "mA", 50, 5, 80, 1)]),
    "ldo": ("Linear regulator", [P("vin", "Input", "V", 5.0, 0, 20, 0.1), P("vout", "Output", "V", 3.3, 0.8, 12, 0.1),
                                 P("load", "Load", "A", 0.3, 0.001, 3, 0.01), P("vdo", "Dropout at max current", "V", 1.1, 0.05, 2.5, 0.01),
                                 P("vdo0", "Dropout at no load", "V", 0.0, 0, 1.5, 0.01), P("i_max", "Max current", "A", 1.0, 0.05, 5, 0.05),
                                 P("iq", "Quiescent current", "mA", 5, 0, 20, 0.001), P("theta", "Thermal resistance", "K/W", 90, 10, 600, 5)]),
    "i2c": ("I2C bus", [P("vbus", "Bus voltage", "V", 3.3, 1.8, 5.5, 0.1), P("pullup", "Pull-up", "ohm", 4700, 300, 100000, log=True),
                        P("c_pf", "Bus capacitance", "pF", 60, 5, 600, 5), P("f_khz", "Clock", "kHz", 400, 10, 1000, choices=[100, 400, 1000])]),
    "onewire": ("1-Wire line", [P("vbus", "Bus voltage", "V", 3.3, 2.8, 5.5, 0.1), P("pullup", "Pull-up", "ohm", 4700, 500, 47000, log=True),
                                P("cable_m", "Cable length", "m", 1.0, 0, 100, 0.5), P("devices", "Sensors", "", 1, 1, 50, 1)]),
    "spi": ("Fast clock line (SPI)", [P("vio", "Logic voltage", "V", 3.3, 1.8, 5.0, 0.1), P("f_mhz", "Clock", "MHz", 40, 0.1, 200, 1),
                                      P("r_series", "Series resistor", "ohm", 33, 0, 1000, 1), P("c_pf", "Line + input capacitance", "pF", 15, 2, 200, 1),
                                      P("r_drive", "Driver output resistance", "ohm", 30, 5, 200, 1)]),
    "pdn": ("Supply decoupling (PDN)", [P("vdd", "Supply", "V", 3.3, 1.0, 12, 0.1), P("i_step", "Current step", "A", 0.05, 0.001, 3, 0.01),
                                        P("n_small", "100 nF capacitors", "", 4, 0, 20, 1), P("bulk_uf", "Bulk capacitor", "uF", 10, 0, 470, 1),
                                        P("l_reg_nh", "Regulator + trace inductance", "nH", 100, 5, 2000, 5)]),
    "crystal": ("Crystal load capacitors", [P("f_mhz", "Frequency", "MHz", 12, 0.032768, 50, 0.001), P("cl_pf", "Crystal load (datasheet CL)", "pF", 10, 4, 32, 0.5),
                                            P("c1_pf", "C1", "pF", 15, 0, 68, 1), P("c2_pf", "C2", "pF", 15, 0, 68, 1),
                                            P("stray_pf", "Stray (pins + traces)", "pF", 3, 0, 10, 0.5)]),
    "usbc": ("USB-C CC pins", [P("rd", "Rd on CC", "ohm", 5100, 500, 50000, log=True),
                               P("source", "Charger advertises", "", 0, 0, 2, 1, choices=["Default USB", "1.5 A", "3 A"]),
                               P("shared", "One resistor for CC1 and CC2", "", 0, 0, 1, 1, choices=["No", "Yes"]),
                               P("emarked", "E-marked cable", "", 0, 0, 1, 1, choices=["No", "Yes"])]),
    "mosfet": ("MOSFET switch", [P("vgs", "Gate drive", "V", 3.3, 1.0, 12, 0.1), P("i", "Load current", "A", 2.0, 0.01, 10, 0.1),
                                 P("rg", "Gate resistor", "ohm", 100, 0, 10000, log=True), P("f_khz", "PWM frequency", "kHz", 20, 0, 500, 1),
                                 P("vds", "Switched voltage", "V", 12, 1, 30, 0.5), P("ciss_pf", "Input capacitance", "pF", 630, 50, 5000, 10),
                                 P("theta", "Thermal resistance", "K/W", 125, 20, 400, 5)]),
    "diode": ("Diode", [P("i", "Current", "A", 1.0, 0.01, 10, 0.05), P("vf", "Forward drop at rated current", "V", 0.5, 0.2, 1.2, 0.01),
                        P("if_ref", "Rated current", "A", 3.0, 0.1, 20, 0.1), P("rs", "Series resistance", "ohm", 0.05, 0, 1, 0.005),
                        P("theta", "Thermal resistance", "K/W", 75, 10, 400, 5), P("i_max", "Max current", "A", 3.0, 0.1, 20, 0.1)]),
    "charger": ("Li-ion charger", [P("vin", "Input", "V", 5.0, 4.0, 8.0, 0.1), P("rprog", "PROG resistor", "ohm", 1200, 1000, 20000, log=True),
                                   P("vbat", "Battery voltage", "V", 3.7, 2.9, 4.2, 0.05), P("theta", "Thermal resistance", "K/W", 60, 20, 200, 5),
                                   P("mah", "Battery capacity", "mAh", 1000, 50, 10000, 50)]),
    "timer": ("555 astable", [P("vcc", "Supply", "V", 5.0, 4.5, 16, 0.5), P("r1", "R1", "ohm", 1000, 100, 1e6, log=True),
                              P("r2", "R2", "ohm", 10000, 100, 1e6, log=True), P("c_nf", "C", "nF", 100, 0.1, 100000, log=True)]),
    "motor": ("H-bridge + DC motor", [P("vm", "Motor supply", "V", 6.0, 2.7, 12, 0.1), P("r_motor", "Motor resistance", "ohm", 4.0, 0.5, 100, 0.1),
                                      P("l_uh", "Motor inductance", "uH", 500, 10, 10000, log=True), P("duty", "PWM duty", "%", 60, 0, 100, 1),
                                      P("f_khz", "PWM frequency", "kHz", 20, 1, 100, 1), P("rds", "Bridge on-resistance (high + low)", "ohm", 0.36, 0.01, 5, 0.01),
                                      P("theta", "Thermal resistance", "K/W", 40, 10, 200, 5)]),
}


def params_for(btype, overrides):
    title, spec = BENCHES[btype]
    out = []
    for p in spec:
        q = dict(p)
        if p["key"] in overrides:
            q["value"] = float(overrides[p["key"]])
        out.append(q)
    return title, out


def sim(deck):
    from spice import simulate
    return simulate(deck)


def bench_led(v):
    import numpy as np
    vs, r, vf, it, imax = v["vs"], max(v["r"], 0.01), v["vf"], v["if_test"] / 1e3, v["if_max"] / 1e3
    n, rs, vt = 2.0, 2.0, 0.025865
    isat = it / (math.exp((vf - it * rs) / (n * vt)) - 1)
    top = max(vs * 1.4, vf + 1.5)
    deck = ["V1 s 0 DC 0", f"R1 s a {r}", "D1 a 0 DLED", f".model DLED D(IS={isat:.4e} N={n} RS={rs})",
            f".dc V1 0 {top:.4g} {top / 400:.4g}"]
    d = sim(deck)
    sv, i = d["v(s)"], -d["i(v1)"]
    k = int(np.argmin(abs(sv - vs)))
    cur = float(np.interp(vs, sv, i))
    vled = float(np.interp(vs, sv, d["v(a)"]))
    pr = cur * cur * r
    st_i = "fail" if cur > imax else "warn" if cur > 0.85 * imax else "warn" if cur < 0.5e-3 else "pass"
    lim = v.get("io_ma", 0) / 1e3
    ms = [metric("LED current", cur * 1e3, "mA", st_i, f"max {imax * 1e3:g} mA"),
          metric("Brightness (of rated)", cur / it * 100, "%", "pass"),
          metric("LED voltage", vled, "V"),
          metric("Resistor power", pr * 1e3, "mW", "warn" if pr > 0.05 else "pass", "0603: 100 mW")]
    if lim:
        ms.append(metric("Pin current", cur * 1e3, "mA", "fail" if cur > lim else "pass", f"GPIO max {lim * 1e3:g} mA"))
    best = e24((vs - vf) / it) if vs > vf else None
    notes = [f"For {it * 1e3:g} mA at {vs:g} V use about {eng(best, 'ohm')}." if best else
             f"The supply ({vs:g} V) is below the LED's forward voltage ({vf:g} V): it stays dark."]
    if cur < 0.5e-3:
        notes.append("Under 0.5 mA most LEDs look off.")
    plot = {"title": "LED current against supply", "x": {"label": "Supply", "unit": "V"}, "y": {"label": "Current", "unit": "mA"},
            "series": [{"name": "LED current", "pts": pts(sv, i * 1e3)}],
            "hlines": [{"y": imax * 1e3, "label": f"max {imax * 1e3:g} mA", "status": "fail"}],
            "vlines": [{"x": vs, "label": f"{vs:g} V"}], "dot": [vs, cur * 1e3]}
    del k
    return ms, notes, plot, deck


def bench_ws2812(v):
    vdd, vl, r, c = v["vdd"], v["vlogic"], v["r_series"], v["c_pf"] * 1e-12
    vih = 0.7 * vdd
    deck = [f"V1 m 0 PULSE(0 {vl} 50n 3n 3n 400n 1250n)", f"R1 m d {30 + r}", f"C1 d 0 {c}", ".tran 0.5n 2600n"]
    d = sim(deck)
    t, y = d["time"], d["v(d)"]
    from spice import crossing
    t_up = crossing(t, y, vih, True, 0) if vl > vih else None
    edge = (t_up - 50e-9) if t_up else None
    amps = v["count"] * v["ma_led"] / 1e3
    st_lvl = "pass" if vl >= vih + 0.1 else "warn" if vl >= vih else "fail"
    ms = [metric("Logic high vs VIH (0.7 x VDD)", vl - vih, "V", st_lvl, f"VIH {vih:.2f} V"),
          metric("Edge to VIH", None if edge is None else edge * 1e9, "ns",
                 "fail" if edge is None else "warn" if edge > 150e-9 else "pass", "T0H 400 ns +/-150"),
          metric("Strip current, full white", amps, "A", "warn" if amps > 2 else "pass"),
          metric("Strip power", amps * vdd, "W", "pass")]
    notes = []
    if st_lvl == "fail":
        notes.append(f"{vl:g} V logic is below VIH ({vih:.2f} V at {vdd:g} V). It often works on the bench and then fails "
                     "warm or with another batch: add a 74AHCT1G125 level shifter, or run the LEDs at 4.5 V or less.")
    notes.append(f"Plan the supply for {amps:.2f} A; the real draw depends on colours and brightness.")
    plot = {"title": "Data line at the first LED (one 0 bit)", "x": {"label": "Time", "unit": "ns"}, "y": {"label": "Voltage", "unit": "V"},
            "series": [{"name": "DIN", "pts": pts(t * 1e9, y)}],
            "hlines": [{"y": vih, "label": f"VIH {vih:.2f} V", "status": "fail" if st_lvl == "fail" else "warn"}]}
    return ms, notes, plot, deck


def bench_ldo(v):
    import numpy as np
    vin, vout, load = v["vin"], v["vout"], max(v["load"], 1e-4)
    vdo, vdo0, imax, iq, th = v["vdo"], min(v.get("vdo0", 0), v["vdo"]), v["i_max"], v["iq"] / 1e3, v["theta"]
    rdo = (vdo - vdo0) / imax
    rl = vout / load
    top = max(vin * 1.3, vout + vdo + 1.5)
    deck = ["V1 in 0 DC 0", f"B1 reg 0 V=min({vout}, max(0, V(in) - {vdo0} - {rdo:.5g}*I(Vs)))", "Vs reg out 0",
            f"Rl out 0 {rl:.6g}", f"Bq in 0 I={iq:.4g} + I(Vs)", f".dc V1 0 {top:.4g} {top / 400:.4g}"]
    d = sim(deck)
    sv, so = d["v(in)"], d["v(out)"]
    vo = float(np.interp(vin, sv, so))
    i = vo / rl
    vmin = vout + vdo0 + rdo * load
    p = max(vin - vo, 0) * i + vin * iq
    tj = 25 + p * th
    ms = [metric("Output", vo, "V", "pass" if vo >= vout * 0.98 else "fail", f"{vout:g} V"),
          metric("Headroom above dropout", vin - vmin, "V", "fail" if vin < vmin else "warn" if vin - vmin < 0.2 else "pass",
                 f"needs {vmin:.2f} V in"),
          metric("Load", load, "A", "fail" if load > imax else "warn" if load > 0.8 * imax else "pass", f"max {imax:g} A"),
          metric("Dissipation", p, "W", "pass"),
          metric("Junction temperature", tj, "C", "fail" if tj > 125 else "warn" if tj > 100 else "pass", "125 C max")]
    notes = [f"It burns {(vin - vout) * load:.2f} W turning {vin:g} V into {vout:g} V at {load * 1e3:.0f} mA."]
    if tj > 100:
        notes.append(f"Too hot: give it more copper, drop the input voltage or use a buck converter "
                     f"(at 90 % efficiency it would lose {(vout * load / 0.9 - vout * load):.2f} W).")
    plot = {"title": "Output against input", "x": {"label": "Input", "unit": "V"}, "y": {"label": "Output", "unit": "V"},
            "series": [{"name": f"Vout at {load * 1e3:.0f} mA", "pts": pts(sv, so)}],
            "hlines": [{"y": vout * 0.98, "label": "-2 %", "status": "warn"}],
            "vlines": [{"x": vin, "label": f"{vin:g} V"}, {"x": vmin, "label": "dropout"}], "dot": [vin, vo]}
    return ms, notes, plot, deck


def _open_drain(vbus, rp, c, period, low, tstop, ron=40):
    deck = [f"V1 vb 0 {vbus}", f"R1 vb l {rp}", f"C1 l 0 {c}", f"V2 g 0 PULSE(0 1 {period * 0.1:.4g} 1n 1n {low:.4g} {period:.4g})",
            "S1 l 0 g 0 SWOD", f".model SWOD SW(RON={ron} ROFF=1e9 VT=0.5 VH=0.1)", f".tran {tstop / 2000:.4g} {tstop:.4g}"]
    d = sim(deck)
    return deck, d["time"], d["v(l)"]


def bench_i2c(v):
    from spice import crossing
    vb, rp, c, f = v["vbus"], v["pullup"], v["c_pf"] * 1e-12, v["f_khz"] * 1e3
    per = 1 / f
    deck, t, y = _open_drain(vb, rp, c, per, per / 2, per * 2.2)
    t30 = crossing(t, y, 0.3 * vb, True, per * 0.5)
    t70 = crossing(t, y, 0.7 * vb, True, per * 0.5)
    tr = (t70 - t30) if t30 and t70 else None
    spec = 1000e-9 if f <= 100e3 else 300e-9 if f <= 400e3 else 120e-9
    sink = vb / rp
    smax = 20e-3 if f > 400e3 else 3e-3
    ms = [metric("Rise time (30-70 %)", None if tr is None else tr * 1e9, "ns",
                 "fail" if tr is None or tr > spec else "warn" if tr > 0.8 * spec else "pass", f"max {spec * 1e9:.0f} ns"),
          metric("Sink current when low", sink * 1e3, "mA", "fail" if sink > smax else "pass", f"max {smax * 1e3:g} mA"),
          metric("Low level", vb * 40 / (40 + rp), "V", "pass", "max 0.4 V")]
    rmax = spec / (0.8473 * c)
    rmin = (vb - 0.4) / smax
    notes = [f"Pull-ups between {eng(e24(rmin), 'ohm')} and {eng(e24(rmax), 'ohm')} meet the spec at {v['f_khz']:g} kHz "
             f"with {v['c_pf']:g} pF (count about 10 pF per device plus the traces)."]
    plot = {"title": f"SCL at {v['f_khz']:g} kHz", "x": {"label": "Time", "unit": "us"}, "y": {"label": "Voltage", "unit": "V"},
            "series": [{"name": "SCL", "pts": pts(t * 1e6, y)}],
            "hlines": [{"y": 0.7 * vb, "label": "70 %", "status": "pass"}, {"y": 0.3 * vb, "label": "30 %", "status": "pass"}]}
    return ms, notes, plot, deck


def bench_onewire(v):
    from spice import crossing
    vb, rp = v["vbus"], v["pullup"]
    c = (50 * v["cable_m"] + 30 * v["devices"] + 20) * 1e-12
    deck, t, y = _open_drain(vb, rp, c, 70e-6, 6e-6, 70e-6)
    rel = 7e-6 + 6e-6
    t_ih = crossing(t, y, 2.2, True, rel - 1e-6)
    rise = (t_ih - rel) if t_ih else None
    ms = [metric("Release to VIH (2.2 V)", None if rise is None else rise * 1e6, "us",
                 "fail" if rise is None or rise > 9e-6 else "warn" if rise > 4e-6 else "pass", "sample at 15 us"),
          metric("Line capacitance", c * 1e12, "pF")]
    notes = ["The master samples 15 us after it pulls the line low; the line must be back above VIH by then.",
             "Long cables: drop the pull-up toward 1-2 k, or use a 1-Wire driver (DS2482)."]
    plot = {"title": "Read slot", "x": {"label": "Time", "unit": "us"}, "y": {"label": "Voltage", "unit": "V"},
            "series": [{"name": "DQ", "pts": pts(t * 1e6, y)}],
            "hlines": [{"y": 2.2, "label": "VIH 2.2 V", "status": "pass"}], "vlines": [{"x": 7 + 15, "label": "sample"}]}
    return ms, notes, plot, deck


def bench_spi(v):
    from spice import crossing
    vio, f = v["vio"], v["f_mhz"] * 1e6
    per = 1 / f
    c = v["c_pf"] * 1e-12
    deck = [f"V1 m 0 PULSE(0 {vio} {per / 4:.4g} 0.5n 0.5n {per / 2 - 0.5e-9:.4g} {per:.4g})", f"R1 m d {v['r_drive'] + v['r_series']}",
            f"C1 d 0 {c}", f".tran {per / 400:.4g} {per * 3.25:.4g}"]
    d = sim(deck)
    t, y = d["time"], d["v(d)"]
    start = per / 4 + per
    t10, t90 = crossing(t, y, 0.1 * vio, True, start - per / 8), crossing(t, y, 0.9 * vio, True, start - per / 8)
    tr = (t90 - t10) if t10 and t90 else None
    t70 = crossing(t, y, 0.7 * vio, True, start - per / 8)
    ok = t70 is not None and t70 - start < per / 2
    ms = [metric("Rise time (10-90 %)", None if tr is None else tr * 1e9, "ns",
                 "fail" if not ok else "warn" if tr is None or tr > per / 6 else "pass", f"half period {per / 2 * 1e9:.1f} ns"),
          metric("Level reached in half a period", float(max(y[(t > start) & (t < start + per / 2)], default=0)) / vio * 100, "%",
                 "pass" if ok else "fail")]
    notes = ["The series resistor damps ringing on longer traces; keep it next to the driver.",
             f"Fastest clean clock here: about {1 / (6 * (tr or per)) / 1e6:.0f} MHz (rise time a sixth of the period)."]
    plot = {"title": f"Clock at the receiver, {v['f_mhz']:g} MHz", "x": {"label": "Time", "unit": "ns"}, "y": {"label": "Voltage", "unit": "V"},
            "series": [{"name": "SCK", "pts": pts(t * 1e9, y)}], "hlines": [{"y": 0.7 * vio, "label": "VIH", "status": "pass"}]}
    return ms, notes, plot, deck


def bench_pdn(v):
    import numpy as np
    vdd, istep, n, bulk, lreg = v["vdd"], max(v["i_step"], 1e-4), int(v["n_small"]), v["bulk_uf"] * 1e-6, v["l_reg_nh"] * 1e-9
    target = 0.05 * vdd / istep
    deck = ["I1 0 die AC 1", "Rr die r1 0.1", f"Lr r1 0 {lreg:.4g}", "Cdie die 0 1n"]
    for k in range(n):
        deck += [f"Cs{k} die s{k}a 100n", f"Rs{k} s{k}a s{k}b 0.02", f"Ls{k} s{k}b 0 1n"]
    if bulk > 0:
        deck += [f"Cb die b1 {bulk:.4g}", "Rb b1 b2 0.008", "Lb b2 0 1.5n"]
    deck += [".ac dec 60 1k 300meg"]
    d = sim(deck)
    f, z = d["frequency"].real, np.abs(d["v(die)"])
    band = (f >= 1e4) & (f <= 1e8)
    k = int(np.argmax(np.where(band, z, 0)))
    zmax = float(z[k])
    ms = [metric("Worst impedance 10 kHz-100 MHz", zmax, "ohm", "fail" if zmax > 2 * target else "warn" if zmax > target else "pass",
                 f"target {target:.3g} ohm"),
          metric("at", float(f[k]) / 1e6, "MHz"),
          metric("Ripple for the current step", zmax * istep * 1e3, "mV", "pass", f"5 % = {vdd * 50:.0f} mV")]
    notes = [f"Target impedance = 5 % of {vdd:g} V / {istep:g} A step = {target:.3g} ohm.",
             "Model: regulator 0.1 ohm + the inductance above, 100 nF 0402 with 1 nH and 20 mohm each, bulk with 1.5 nH.",
             "A peak means two capacitances resonate with the inductance between them: add a bulk capacitor with some ESR, "
             "or mix values."]
    plot = {"title": "Supply impedance seen by the chip", "x": {"label": "Frequency", "unit": "Hz", "log": True},
            "y": {"label": "|Z|", "unit": "ohm", "log": True}, "series": [{"name": "|Z|", "pts": pts(f, z)}],
            "hlines": [{"y": target, "label": "target", "status": "warn"}], "dot": [float(f[k]), zmax]}
    return ms, notes, plot, deck


def bench_crystal(v):
    import numpy as np
    f0 = v["f_mhz"] * 1e6
    cm, c0, rm = 4e-15 * (f0 / 12e6) ** 0.5, 1.5e-12, 40.0
    cl_spec = v["cl_pf"] * 1e-12
    c1, c2 = v["c1_pf"] * 1e-12, v["c2_pf"] * 1e-12
    cl = (c1 * c2 / (c1 + c2) if c1 + c2 > 0 else 0) + v["stray_pf"] * 1e-12
    fs = f0 / (1 + cm / (2 * (c0 + cl_spec)))
    lm = 1 / ((2 * math.pi * fs) ** 2 * cm)
    ppm_calc = (fs * (1 + cm / (2 * (c0 + cl))) - f0) / f0 * 1e6
    span = max(300, abs(ppm_calc) * 2.5)
    deck = ["V1 a 0 AC 1", f"Rm a m1 {rm}", f"Lm m1 m2 {lm:.12g}", f"Cm m2 b {cm:.12g}", f"C0 a b {c0:.12g}",
            f"CL b 0 {max(cl, 1e-15):.12g}", f".ac lin 6001 {f0 * (1 - span * 1e-6):.9g} {f0 * (1 + span * 1e-6):.9g}"]
    d = sim(deck)
    f, i = d["frequency"].real, np.abs(d["i(v1)"])
    fpk = float(f[int(np.argmax(i))])
    ppm = (fpk - f0) / f0 * 1e6
    st = "fail" if abs(ppm) > 100 else "warn" if abs(ppm) > 20 else "pass"
    ideal = max(0, 2 * (cl_spec - v["stray_pf"] * 1e-12))
    ms = [metric("Load capacitance", cl * 1e12, "pF", "pass" if abs(cl - cl_spec) < 1.5e-12 else "warn", f"crystal wants {cl_spec * 1e12:g} pF"),
          metric("Frequency error", ppm, "ppm", st, "+/-20 ppm"),
          metric("Pulling (closed form)", ppm_calc, "ppm")]
    notes = [f"CL = C1 x C2 / (C1 + C2) + stray. For {cl_spec * 1e12:g} pF use two {e24(ideal * 1e12) if ideal else 0:g} pF capacitors.",
             "Motional values are typical for a small SMD crystal (Cm 4 fF, C0 1.5 pF, 40 ohm); the error scales with Cm."]
    plot = {"title": "Crystal current near resonance", "x": {"label": "Offset", "unit": "ppm"}, "y": {"label": "Current", "unit": "mA", "log": True},
            "series": [{"name": "|I|", "pts": pts((f - f0) / f0 * 1e6, i * 1e3)}],
            "vlines": [{"x": 0, "label": "nominal"}, {"x": ppm, "label": f"{ppm:+.1f} ppm"}]}
    return ms, notes, plot, deck


USBC_RP = [56000, 22000, 10000]
USBC_SRC = [(0.2, 1.6), (0.4, 1.6), (0.8, 2.6)]


def bench_usbc(v):
    import numpy as np
    src = int(v["source"])
    rp, rd = USBC_RP[src], v["rd"]
    shared, emarked = int(v["shared"]), int(v["emarked"])
    deck = ["V1 vb 0 5", f"Rp vb cc1 {rp}", f"Rd1 cc1 0 {rd}"]
    deck += ["Rx cc1 cc2 0.001"] if shared else [f"Rd2 cc2 0 {rd}"]
    if emarked:
        deck += ["Ra cc2 0 1000"]
    deck += [f".dc Rd1 500 50000 250"]
    d = sim(deck[:-1] + [".op"])
    vcc = float(d["v(cc1)"][0])
    lo, hi = USBC_SRC[src]
    seen = vcc >= lo and vcc < hi
    sink = "nothing (looks like Ra)" if vcc < 0.2 else "Default USB" if vcc < 0.66 else "1.5 A" if vcc < 1.23 else "3 A"
    ms = [metric("CC voltage", vcc, "V", "pass" if seen else "fail", f"charger needs {lo}-{hi} V"),
          metric("Charger turns VBUS on", 1.0 if seen else 0.0, "", "pass" if seen else "fail")]
    notes = [f"Your board reads the charger's offer as: {sink}."]
    if shared:
        notes.append("One resistor for both CC pins: the e-marker in a C-to-C cable (Ra, 1 k) sits on the other CC pin and "
                     "pulls the line below 0.2 V, so the charger sees no device. Use two 5.1 k resistors.")
    d2 = sim(deck)
    plot = {"title": "CC voltage against Rd", "x": {"label": "Rd", "unit": "ohm", "log": True}, "y": {"label": "CC", "unit": "V"},
            "series": [{"name": "CC1", "pts": pts(np.linspace(500, 50000, len(d2["v(cc1)"])), d2["v(cc1)"])}],
            "hlines": [{"y": lo, "label": "min", "status": "fail"}, {"y": hi, "label": "max", "status": "fail"}],
            "vlines": [{"x": rd, "label": eng(rd, "ohm")}], "dot": [rd, vcc]}
    return ms, notes, plot, deck


AO3400A_RDS = [(2.5, 0.048), (4.5, 0.032), (10.0, 0.0265)]


def bench_mosfet(v):
    from spice import crossing
    vgs, i, rg, f, vds, ciss, th = v["vgs"], v["i"], v["rg"], v["f_khz"] * 1e3, v["vds"], v["ciss_pf"] * 1e-12, v["theta"]
    tab = AO3400A_RDS
    if vgs < tab[0][0]:
        rds = tab[0][1] * (tab[0][0] / max(vgs - 1.0, 0.05)) ** 1.5
    else:
        rds = next((a[1] + (b[1] - a[1]) * (vgs - a[0]) / (b[0] - a[0]) for a, b in zip(tab, tab[1:]) if a[0] <= vgs <= b[0]), tab[-1][1])
    tstop = max(20 * (rg + 25) * ciss, 50e-9)
    deck = [f"V1 m 0 PULSE(0 {vgs} 5n 1n 1n 1 2)", f"R1 m g {rg + 25}", f"C1 g 0 {ciss:.4g}", f".tran {tstop / 1000:.4g} {tstop:.4g}"]
    d = sim(deck)
    t, y = d["time"], d["v(g)"]
    ta, tb = crossing(t, y, 1.0, True), crossing(t, y, min(2.5, 0.9 * vgs), True)
    tsw = (tb - ta) if ta and tb else 0
    pc = i * i * rds
    psw = vds * i * tsw * f
    tj = 25 + (pc + psw) * th
    ms = [metric("On-resistance at gate drive", rds * 1e3, "mohm", "warn" if vgs < 2.5 else "pass", "specified from 2.5 V"),
          metric("Conduction loss", pc, "W"), metric("Switching loss", psw, "W"),
          metric("Junction temperature", tj, "C", "fail" if tj > 150 else "warn" if tj > 100 else "pass", "150 C max"),
          metric("Gate edge", tsw * 1e9, "ns")]
    notes = [f"Switching edge estimated from the gate charging through {rg:g} + 25 ohm into {ciss * 1e12:.0f} pF."]
    if vgs < 2.5:
        notes.append("Below 2.5 V the on-resistance is not specified: drive the gate harder or pick a lower-threshold part.")
    plot = {"title": "Gate voltage at turn-on", "x": {"label": "Time", "unit": "ns"}, "y": {"label": "Vgs", "unit": "V"},
            "series": [{"name": "Vgs", "pts": pts(t * 1e9, y)}], "hlines": [{"y": 1.0, "label": "threshold", "status": "warn"}]}
    return ms, notes, plot, deck


def bench_diode(v):
    import numpy as np
    i, vf, iref, rs, th, imax = v["i"], v["vf"], v["if_ref"], v["rs"], v["theta"], v["i_max"]
    n, vt = 1.1, 0.025865
    isat = iref / (math.exp(max(vf - iref * rs, 0.05) / (n * vt)) - 1)
    top = max(imax * 1.5, i * 1.2)
    deck = ["I1 0 a DC 0", "D1 a 0 DS", f".model DS D(IS={isat:.4e} N={n} RS={rs})", f".dc I1 {top / 400:.4g} {top:.4g} {top / 400:.4g}"]
    d = sim(deck)
    va = d["v(a)"]
    cur = np.linspace(top / 400, top, len(va))
    vfi = float(np.interp(i, cur, va))
    p = vfi * i
    tj = 25 + p * th
    ms = [metric("Forward drop", vfi, "V"), metric("Loss", p, "W"),
          metric("Junction temperature", tj, "C", "fail" if tj > 125 else "warn" if tj > 100 else "pass", "125 C max"),
          metric("Current", i, "A", "fail" if i > imax else "pass", f"max {imax:g} A")]
    plot = {"title": "Forward voltage against current", "x": {"label": "Current", "unit": "A"}, "y": {"label": "Vf", "unit": "V"},
            "series": [{"name": "Vf", "pts": pts(cur, va)}], "vlines": [{"x": i, "label": f"{i:g} A"}], "dot": [i, vfi]}
    return ms, [f"A Schottky drops {vfi:.2f} V here; a P-MOSFET for reverse polarity would drop far less."], plot, deck


def bench_charger(v):
    vin, rprog, vbat, th = v["vin"], v["rprog"], v["vbat"], v["theta"]
    iset = min(1200 / rprog, 1.0)

    def current(vb):
        lim = (120 - 25) / (th * max(vin - vb, 1e-3))
        taper = 1.0 if vb < 4.15 else max(0.0, (4.2 - vb) / 0.05)
        return min(iset, lim) * taper

    i = current(vbat)
    p = (vin - vbat) * i
    tj = 25 + p * th
    hours = v["mah"] / 1e3 / max(iset, 1e-3) * 1.25
    ms = [metric("Charge current (set by PROG)", iset * 1e3, "mA", "pass", "1200 V / Rprog"),
          metric("Charge current now", i * 1e3, "mA", "warn" if i < iset * 0.98 else "pass"),
          metric("Dissipation", p, "W"), metric("Chip temperature", tj, "C", "warn" if tj >= 119 else "pass", "limits at 120 C"),
          metric("Full charge", hours, "h")]
    notes = ["Thermal regulation cuts the current near 120 C, so a full-current charge at 5 V needs copper under the pad."]
    if v["mah"] / 1e3 < iset:
        notes.append(f"Charging faster than 1 C ({v['mah']:g} mAh at {iset * 1e3:.0f} mA) wears most cells: raise Rprog.")
    xs = [2.9 + k * 0.0026 for k in range(501)]
    plot = {"title": "Charge current over the charge", "x": {"label": "Battery", "unit": "V"}, "y": {"label": "Current", "unit": "mA"},
            "series": [{"name": "Charge current", "pts": pts(xs, [current(x) * 1e3 for x in xs])}],
            "vlines": [{"x": vbat, "label": f"{vbat:g} V"}], "dot": [vbat, i * 1e3]}
    return ms, notes, plot, []


def bench_timer(v):
    import numpy as np
    from spice import crossing
    vcc, r1, r2, c = v["vcc"], v["r1"], v["r2"], v["c_nf"] * 1e-9
    f_calc = 1.44 / ((r1 + 2 * r2) * c)
    per = 1 / f_calc
    deck = [f"V1 vcc 0 {vcc}", f"R1 vcc dis {r1}", f"R2 dis c {r2}", f"C1 c 0 {c:.4g} IC={vcc / 3:.4g}",
            "S1 dis 0 c 0 SW555", f".model SW555 SW(VT={vcc / 2:.4g} VH={vcc / 6:.4g} RON=10 ROFF=1e10)",
            f".tran {per / 500:.4g} {per * 4.2:.4g} UIC"]
    d = sim(deck)
    t, y = d["time"], d["v(c)"]
    ups = []
    s = 0.0
    while len(ups) < 4:
        x = crossing(t, y, vcc / 2, True, s)
        if x is None:
            break
        ups.append(x)
        s = x + per / 50
    f_sim = 1 / float(np.mean(np.diff(ups[1:]))) if len(ups) >= 3 else None
    duty = (r1 + r2) / (r1 + 2 * r2)
    ms = [metric("Frequency (simulated)", f_sim, "Hz", "pass" if f_sim else "fail"),
          metric("Frequency (1.44 / ((R1 + 2 R2) C))", f_calc, "Hz"),
          metric("Duty cycle", duty * 100, "%"),
          metric("Discharge pin current", vcc / r1 * 1e3, "mA", "warn" if vcc / r1 > 0.05 else "pass")]
    notes = ["The duty cycle is always above 50 % in this circuit; a diode across R2 gets it below."]
    plot = {"title": "Timing capacitor", "x": {"label": "Time", "unit": "ms"}, "y": {"label": "Voltage", "unit": "V"},
            "series": [{"name": "V(C)", "pts": pts(t * 1e3, y)}],
            "hlines": [{"y": vcc * 2 / 3, "label": "2/3", "status": "pass"}, {"y": vcc / 3, "label": "1/3", "status": "pass"}]}
    return ms, notes, plot, deck


def bench_motor(v):
    import numpy as np
    vm, rmot, l, duty, f, rds, th = v["vm"], v["r_motor"], v["l_uh"] * 1e-6, v["duty"] / 100, v["f_khz"] * 1e3, v["rds"], v["theta"]
    per = 1 / f
    tau = l / (rmot + rds)
    tstop = max(5 * tau, 10 * per) + 6 * per
    on = max(min(duty, 0.999), 0.001) * per
    deck = [f"V1 a 0 PULSE(0 {vm} 0 10n 10n {on:.4g} {per:.4g})", f"R1 a b {rds}", f"L1 b c {l:.4g}", f"R2 c 0 {rmot}",
            f".tran {per / 200:.4g} {tstop:.4g}"]
    d = sim(deck)
    t, i = d["time"], -d["i(v1)"]
    last = t > tstop - 5 * per
    il = d["v(c)"] / rmot
    avg, rms = float(np.mean(il[last])), float(np.sqrt(np.mean(il[last] ** 2)))
    ripple = float(np.ptp(il[last]))
    p = rms * rms * rds
    tj = 25 + p * th
    ms = [metric("Average motor current", avg, "A", "fail" if rms > 1.5 else "pass", "1.5 A RMS per bridge"),
          metric("Ripple", ripple, "A", "warn" if ripple > 0.3 * max(avg, 1e-6) else "pass"),
          metric("Peak current", float(np.max(il[last])), "A", "fail" if np.max(il[last]) > 2.0 else "pass", "2 A peak"),
          metric("Driver loss", p, "W"), metric("Junction temperature", tj, "C", "fail" if tj > 150 else "warn" if tj > 110 else "pass")]
    notes = [f"Stall current is about {vm / (rmot + rds):.2f} A: the motor draws that at start-up and when blocked."]
    del i
    plot = {"title": "Motor current with PWM", "x": {"label": "Time", "unit": "us"}, "y": {"label": "Current", "unit": "A"},
            "series": [{"name": "I motor", "pts": pts(t[last] * 1e6, il[last])}]}
    return ms, notes, plot, deck


RUNNERS = {k: globals()[f"bench_{k}"] for k in BENCHES}


def run_bench(btype, overrides):
    title, params = params_for(btype, overrides)
    vals = {p["key"]: p["value"] for p in params}
    t0 = time.time()
    try:
        ms, notes, plot, deck = RUNNERS[btype](vals)
        status = worst(m["status"] for m in ms)
        err = None
    except Exception as e:  # a broken bench must not take the suite down
        ms, notes, plot, deck, status, err = [], [], None, [], "fail", f"{type(e).__name__}: {e}"
    return {"type": btype, "title": title, "params": params, "metrics": ms, "notes": notes, "plot": plot, "deck": deck,
            "engine": "ngspice" if deck else "formula", "status": status, "error": err, "ms": round((time.time() - t0) * 1e3)}


# ---------------------------------------------------------------------------------------------- library tests
PAD = re.compile(r'\(pad\s+"([^"]*)"\s+(\w+)')


def pad_numbers(fpid):
    lib, _, name = fpid.partition(":")
    path = footprint_dir(lib) / f"{name}.kicad_mod"
    text = path.read_text(encoding="utf-8", errors="replace")
    return {n for n, kind in PAD.findall(text) if n and kind != "np_thru_hole"}


def clean_name(n):
    return re.sub(r"[~{}/]", "", n or "").upper()


def pad_list(num):
    """KiCad 10 stacked pins: '[1,15,38,39]' (or '[1-4]') is one pin on several pads."""
    m = re.fullmatch(r"\[(.*)\]", num or "")
    if not m:
        return [num]
    out = []
    for piece in m.group(1).split(","):
        a, _, b = piece.strip().partition("-")
        if b and a.isdigit() and b.isdigit():
            out += [str(k) for k in range(int(a), int(b) + 1)]
        elif piece.strip():
            out.append(piece.strip())
    return out


def library_tests(part, online=True):
    from parts import pin_rows
    out = []
    rows = None
    try:
        rows, props, _ = pin_rows(part["symbol"])
        out.append({"name": "Symbol", "status": "pass", "detail": f"{part['symbol']}: {len(rows)} pins"})
    except SystemExit as e:
        out.append({"name": "Symbol", "status": "fail", "detail": str(e)})
    pads = None
    try:
        pads = pad_numbers(part["footprint"])
        out.append({"name": "Footprint", "status": "pass", "detail": f"{part['footprint']}: {len(pads)} pads"})
    except (OSError, FileNotFoundError) as e:
        out.append({"name": "Footprint", "status": "fail", "detail": str(e)})
    if rows is not None and pads is not None:
        nums = {n for r in rows for n in pad_list(r[0])}
        missing = sorted(nums - pads)
        extra = sorted(pads - nums)
        st = "fail" if missing else "pass"
        det = (f"pins without a pad: {', '.join(missing[:12])}" if missing else f"all {len(nums)} pins have pads")
        if extra:
            det += f"; pads with no pin: {', '.join(extra[:8])}"
        out.append({"name": "Pins match pads", "status": st, "detail": det})
    if rows is not None and part.get("pins"):
        names = {}
        for r in rows:
            for n in pad_list(r[0]):
                alts = {clean_name(x) for x in re.split(r"/", re.sub(r"[{}~]", "", r[1] or ""))} | {clean_name(r[1])}
                names.setdefault(n, set()).update(alts | {x.replace("_", "") for x in alts})
        bad = []
        for num, pat in part["pins"].items():
            got = names.get(num)
            if not got or not any(re.fullmatch(f"(?:{pat})", g, re.I) for g in got):
                bad.append(f"pin {num} is {'/'.join(sorted(got)) if got else 'missing'}, datasheet {pat.replace(chr(92), '')}")
        out.append({"name": "Datasheet pins", "status": "fail" if bad else "pass",
                    "detail": "; ".join(bad) if bad else f"{len(part['pins'])} key pins match the datasheet"})
    if part.get("lcsc"):
        out.append(lcsc_test(part, online))
    return out


def lcsc_test(part, online):
    cache_f = OUT / "lcsc.json"
    try:
        cache = json.loads(cache_f.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        cache = {}
    code = part["lcsc"]
    hit = cache.get(code)
    if (not hit or time.time() - hit.get("t", 0) > 86400) and online:
        from parts import jlc_search
        import contextlib
        import io
        with contextlib.redirect_stdout(io.StringIO()):
            found = [c for c in jlc_search(code, 5) if f"C{c.get('lcsc')}" == code]
        if found:
            c = found[0]
            hit = {"t": time.time(), "mfr": c.get("mfr", ""), "stock": c.get("stock"), "price": c.get("price"),
                   "package": c.get("package", ""), "basic": c.get("is_basic")}
        else:
            hit = {"t": time.time(), "missing": True}
        cache[code] = hit
        OUT.mkdir(parents=True, exist_ok=True)
        cache_f.write_text(json.dumps(cache, indent=1), encoding="utf-8")
    if not hit:
        return {"name": "LCSC stock", "status": "skip", "detail": f"{code}: offline"}
    if hit.get("missing"):
        return {"name": "LCSC stock", "status": "warn", "detail": f"{code} not found in the parts search"}
    norm = lambda s: re.sub(r"[^A-Z0-9]", "", s.upper())  # noqa: E731
    if part.get("mpn") and norm(part["mpn"]) not in norm(hit["mfr"]):
        return {"name": "LCSC stock", "status": "fail", "detail": f"{code} is {hit['mfr']}, not {part['mpn']}"}
    stock = hit.get("stock")
    det = f"{code} {hit['mfr']} ({hit.get('package', '')})" + (f", {stock:,} in stock" if isinstance(stock, int) else "")
    if isinstance(hit.get("price"), (int, float)):
        det += f", ${hit['price']:.3g}"
    st = "warn" if stock == 0 else "pass"
    return {"name": "LCSC stock", "status": st, "detail": det + (" - out of stock" if stock == 0 else ""), "stock": stock}


def part_summary(part):
    keys = ("id", "name", "category", "maker", "summary", "datasheet", "symbol", "footprint", "lcsc")
    return {k: part.get(k, "") for k in keys}


def run_part(part, online=True, only=None, overrides=None):
    lib = library_tests(part, online)
    benches = []
    for btype, defaults in part.get("bench", []):
        if only and btype != only:
            continue
        vals = dict(defaults)
        vals.update(overrides or {})
        benches.append(run_bench(btype, vals))
    res = part_summary(part)
    res.update({"library": lib, "benches": benches, "time": time.time(),
                "status": worst([t["status"] for t in lib] + [b["status"] for b in benches])})
    (OUT / "parts").mkdir(parents=True, exist_ok=True)
    if not only and not overrides:
        (OUT / "parts" / f"{part['id']}.json").write_text(json.dumps(res), encoding="utf-8")
    return res


def write_catalog():
    OUT.mkdir(parents=True, exist_ok=True)
    data = {"categories": CATEGORIES, "parts": [dict(part_summary(p), benches=[b for b, _ in p.get("bench", [])],
                                                     defaults={b: d for b, d in p.get("bench", [])}) for p in PARTS],
            "benches": {k: {"title": t, "params": ps} for k, (t, ps) in BENCHES.items()}}
    (OUT / "catalog.json").write_text(json.dumps(data), encoding="utf-8")
    return data


def print_part(res, verbose=True):
    mark = {"pass": "ok  ", "warn": "WARN", "fail": "FAIL", "skip": "skip", "info": "info"}
    print(f"{mark[res['status']]} {res['name']} ({res['id']})")
    if not verbose:
        return
    for t in res["library"]:
        print(f"    {mark[t['status']]} {t['name']}: {t['detail']}")
    for b in res["benches"]:
        print(f"    {mark[b['status']]} bench {b['type']} ({b['engine']}, {b['ms']} ms)" + (f": {b['error']}" if b["error"] else ""))
        for m in b["metrics"]:
            if m["value"] is not None:
                print(f"         {mark[m['status']]} {m['name']}: {m['value']:g} {m['unit']}" + (f"  [{m['limit']}]" if m["limit"] else ""))


# ---------------------------------------------------------------------------------------------- board checks
GND_RE = re.compile(r"^(GND|VSS|0V|AGND|DGND|PGND|GNDA|GNDD|EARTH)\w*$|.*GND$", re.I)
SUPPLY_RE = re.compile(r"^\+|VCC|VDD|VBUS|VIN|VBAT|VSYS|3V3|5V|1V8|12V|V\+", re.I)


class Board:
    def __init__(self, netlist):
        from parts import pin_rows
        from power import volts
        self.volts = volts
        self.parts = {p["ref"]: p for p in netlist["parts"]}
        self.nets = {}
        for p in netlist["parts"]:
            for pin, net in p["pins"].items():
                if net:
                    self.nets.setdefault(net, []).append((p["ref"], pin))
        self.names, self.types = {}, {}
        cache = {}
        for ref, p in self.parts.items():
            sym = p["symbol"]
            if sym not in cache:
                try:
                    cache[sym] = pin_rows(sym)[0]
                except SystemExit:
                    cache[sym] = []
            self.names[ref] = {n: clean_name(r[1]).replace("_", "") if re.match(r"^V_", clean_name(r[1])) else clean_name(r[1])
                               for r in cache[sym] for n in pad_list(r[0])}
            self.types[ref] = {n: r[2] for r in cache[sym] for n in pad_list(r[0])}

    def is_gnd(self, net):
        return bool(net) and bool(GND_RE.match(net))

    def is_supply(self, net):
        return bool(net) and not self.is_gnd(net) and (self.volts(net) is not None or bool(SUPPLY_RE.search(net)))

    def kind(self, ref):
        sym = self.parts[ref]["symbol"].split(":")[-1].upper()
        lib = self.parts[ref]["symbol"].split(":")[0]
        if lib == "Device" and re.match(r"^R(_|$)", sym):
            return "R"
        if lib == "Device" and re.match(r"^C(_|$)|^CP", sym):
            return "C"
        if "LED" in sym and lib in ("Device", "LED") and not re.search(r"WS2812|SK6812|APA102", sym):
            return "LED"
        if lib == "Device" and sym.startswith("CRYSTAL"):
            return "Y"
        return ""

    def other(self, ref, pin):
        p = self.parts[ref]["pins"]
        return next((n for k, n in p.items() if k != pin), None)

    def on_net(self, net, kind):
        """(ref, other net) for each 2-pin part of a kind on the net."""
        out = []
        for ref, pin in self.nets.get(net, []):
            if self.kind(ref) == kind and len(self.parts[ref]["pins"]) == 2:
                out.append((ref, self.other(ref, pin)))
        return out

    def pins_named(self, ref, pat):
        rx = re.compile(f"^(?:{pat})$", re.I)
        return [(num, net) for num, net in self.parts[ref]["pins"].items() if rx.match(self.names[ref].get(num, ""))]

    def ohms(self, ref):
        from power import value_ohms
        return value_ohms(self.parts[ref]["value"])

    def farads(self, ref):
        m = re.match(r"^\s*([\d.]+)\s*([pnuµm]?)", self.parts[ref]["value"].replace(",", "."))
        if not m:
            return None
        return float(m.group(1)) * {"p": 1e-12, "n": 1e-9, "u": 1e-6, "µ": 1e-6, "m": 1e-3, "": 1}[m.group(2)]


def match_catalog(b, ref):
    p = b.parts[ref]
    norm = lambda s: re.sub(r"[^A-Z0-9]", "", (s or "").upper())  # noqa: E731
    generic = ("Device:", "Connector:", "Connector_Generic:")
    for c in PARTS:
        if p.get("lcsc") and p["lcsc"] == c.get("lcsc"):
            return c
    for c in PARTS:
        if not c["symbol"].startswith(generic) and p["symbol"] == c["symbol"]:
            return c
    val = norm(p["value"])
    for c in PARTS:
        if c.get("mpn") and len(norm(c["mpn"])) >= 5 and norm(c["mpn"]) in val:
            return c
    if re.search(r"SSD1306|OLED", p["value"], re.I):
        return BY_ID["ssd1306_i2c"]
    if re.search(r"SH1106", p["value"], re.I):
        return BY_ID["sh1106_i2c"]
    if re.search(r"ST7789|TFT", p["value"], re.I):
        return BY_ID["st7789_spi"]
    if re.search(r"1602|HD44780|LCD", p["value"], re.I):
        return BY_ID["lcd1602_i2c"]
    if "USB_C_Receptacle" in p["symbol"]:
        return BY_ID["usb_c_16p"]
    return None


def check_rule(b, ref, pat, rule):
    """(status, text) for one 'needs' rule on every pin whose name matches."""
    pins = b.pins_named(ref, pat)
    if not pins:
        return None
    for num, net in pins:
        label = f"{b.names[ref].get(num, '')} (pin {num})"
        if not net:
            return "fail", f"{label} is not connected"
        rs, cs = b.on_net(net, "R"), b.on_net(net, "C")
        if rule == "connected":
            ok = len(b.nets.get(net, [])) >= 2 or b.is_supply(net) or b.is_gnd(net)
        elif rule == "pullup":
            ok = b.is_supply(net) or any(b.is_supply(o) for _, o in rs)
        elif rule == "pulldown":
            ok = b.is_gnd(net) or any(b.is_gnd(o) for _, o in rs)
        elif rule == "cap_to_gnd":
            ok = any(b.is_gnd(o) for _, o in cs)
        elif rule == "cap":
            ok = bool(cs)
        elif rule == "series_r":
            ok = any(o and not b.is_gnd(o) and not b.is_supply(o) for _, o in rs) or len(b.nets.get(net, [])) < 2
        elif rule == "res_to_gnd":
            ok = any(b.is_gnd(o) for _, o in rs)
        else:
            ok = True
        if not ok:
            return "fail", f"{label} on {net}"
    return "pass", ", ".join(f"pin {n}" for n, _ in pins)


CORE_PIN = re.compile(r"^(DVDD|VCORE|VCAP\w*|VREG_VOUT|VREG_LX|REGOUT|V3|VINT|VCP|CPOUT)$")


def board_checks(name, power=None, netlist=None):
    from common import board_paths
    paths = board_paths(name) if name else None
    if netlist is None:
        netlist = json.loads(paths["netlist_json"].read_text(encoding="utf-8"))
    b = Board(netlist)
    if power:  # rails whose name has no voltage (VSYS, VIN_RAW) take it from the power analysis
        known = {r["net"]: r["v"] for r in power.get("rails", []) if r.get("v")}
        plain = b.volts
        b.volts = lambda n: plain(n) if plain(n) is not None else known.get(n)
    checks = []
    matched = {}

    def add(status, refs, what, rule, part=None, bench=None, res=None):
        if res and status in ("fail", "warn"):  # say which simulated value broke which limit
            why = [f"{m['name'].lower()} {m['value']:.3g} {m['unit']}" + (f" ({m['limit']})" if m["limit"] else "")
                   for m in res["metrics"] if m["status"] == status and m["value"] is not None]
            if why:
                what += ": " + "; ".join(why[:2])
        checks.append({"status": status, "refs": refs, "what": what, "rule": rule, "part": part, "bench": bench})

    rail_amps = {}
    if power:
        rail_amps = {r["net"]: r.get("current", 0) for r in power.get("rails", [])}
    sev = {"error": "fail", "warning": "warn", "info": "info"}

    for ref, p in sorted(b.parts.items()):
        c = match_catalog(b, ref)
        if not c:
            continue
        matched[ref] = c["id"]
        # supply range on power pins
        if c.get("supply") and not c.get("module"):
            lo, hi, absmax = c["supply"]
            for num, net in p["pins"].items():
                if b.types[ref].get(num) == "power_in" and net and not b.is_gnd(net) and not CORE_PIN.match(b.names[ref].get(num, "")):
                    v = b.volts(net)
                    if v is None:
                        continue
                    nm = b.names[ref].get(num, num)
                    if v > absmax:
                        add("fail", [ref], f"{ref} {c['name']}: {nm} is on {net} ({v:g} V), above its {absmax:g} V absolute maximum", "supply", c["id"])
                    elif v > hi or v < lo:
                        add("warn", [ref], f"{ref} {c['name']}: {nm} on {net} ({v:g} V) is outside {lo:g}-{hi:g} V", "supply", c["id"])
        # decoupling on every supply net of an IC
        if c.get("supply") and not c.get("module") and c["category"] not in ("LED",):
            nets = {net for num, net in p["pins"].items() if b.types[ref].get(num) == "power_in" and net and not b.is_gnd(net)
                    and not CORE_PIN.match(b.names[ref].get(num, ""))}
            bare = sorted(n for n in nets if not any(b.is_gnd(o) for _, o in b.on_net(n, "C")))
            if bare:
                add("warn", [ref], f"{ref} {c['name']}: no capacitor to GND on {', '.join(bare)}", "decoupling", c["id"])
            elif nets:
                add("pass", [ref], f"{ref} {c['name']}: decoupled ({', '.join(sorted(nets))})", "decoupling", c["id"])
        # datasheet rules
        for pat, rule, severity, why in c.get("needs", []):
            r = check_rule(b, ref, pat, rule)
            if r is None:
                continue
            st, where = r
            add("pass" if st == "pass" else sev[severity], [ref],
                f"{ref} {c['name']}: {why}" + ("" if st == "pass" else f" - {where}"), rule, c["id"])
        # regulators: the LDO bench with the real input and load
        if c.get("regulator"):
            reg = c["regulator"]
            vin_net = next((n for num, n in b.pins_named(ref, "VI|VIN")), None)
            vout_net = next((n for num, n in b.pins_named(ref, "VO|VOUT")), None)
            vin = b.volts(vin_net) if vin_net else None
            if vin:
                load = rail_amps.get(vout_net)
                assumed = load is None
                if load is None:
                    on_out = {r2 for r2, _ in b.nets.get(vout_net, [])}
                    load = sum((match_catalog(b, r2) or {}).get("i_supply", 0) or 0 for r2 in on_out) or 0.05
                params = {"vin": vin, "vout": reg["vout"], "load": round(max(load, 0.001), 4), "vdo": reg["vdo"],
                          "vdo0": 0.9 if c["id"] == "ams1117_33" else 0, "i_max": reg["i_max"], "iq": reg["iq"] * 1e3, "theta": reg["theta"]}
                res = run_bench("ldo", params)
                tj = next((m["value"] for m in res["metrics"] if m["name"].startswith("Junction")), None)
                add(res["status"], [ref], f"{ref} {c['name']}: {vin:g} V in, {params['load'] * 1e3:.0f} mA out"
                    + (" (estimated)" if assumed else "") + f", {tj:.0f} C junction", "ldo", c["id"], {"type": "ldo", "params": params}, res)
        # USB-C: two separate Rd
        if c["id"] == "usb_c_16p":
            cc = b.pins_named(ref, "CC1") + b.pins_named(ref, "CC2")
            if len(cc) == 2 and cc[0][1] and cc[0][1] == cc[1][1]:
                add("fail", [ref], f"{ref}: CC1 and CC2 share one net: a USB-C charger with an e-marked cable gives no power",
                    "usbc", c["id"], {"type": "usbc", "params": {"rd": 5100, "shared": 1, "emarked": 1}})
            else:
                rds = [r for _, n in cc for r, o in b.on_net(n, "R") if b.is_gnd(o)]
                if len(rds) == 2:
                    rd = b.ohms(rds[0]) or 5100
                    res = run_bench("usbc", {"rd": rd})
                    add(res["status"], [ref] + rds, f"{ref}: CC pulled down by {eng(rd, 'ohm')}: a charger "
                        + ("turns VBUS on" if res["status"] == "pass" else "does NOT turn VBUS on"), "usbc", c["id"],
                        {"type": "usbc", "params": {"rd": rd}}, res)
        # modules: header pin order
        if c.get("module"):
            nets = [p["pins"].get(str(k + 1)) or "" for k in range(len(c["module"]["variants"][0]))]

            def fits(want, net):
                if want == "GND":
                    return b.is_gnd(net)
                if want == "VCC":
                    return b.is_supply(net)
                return want[:2] in net.upper() or (want == "SCL" and "SCK" in net.upper()) or (want == "SDA" and "MOSI" in net.upper())

            good = [v for v in c["module"]["variants"] if all(fits(w, n) for w, n in zip(v, nets) if n)]
            if good:
                add("pass", [ref], f"{ref} {c['name']}: header order {' '.join(good[0])}", "module", c["id"])
            elif any(nets):
                add("warn", [ref], f"{ref} {c['name']}: header nets {' '.join(n or '-' for n in nets)} match no common module "
                    f"({' / '.join(' '.join(v) for v in c['module']['variants'])}); check the silkscreen on yours", "module", c["id"])
            vcc = next((n for n in nets if b.is_supply(n)), None)
            if c["module"].get("pullups_to_vcc") and vcc and (b.volts(vcc) or 0) > 3.6:
                for n in nets:
                    for r2, pin in b.nets.get(n, []):
                        m = match_catalog(b, r2)
                        if m and m.get("io") and not m["io"]["five_v"] and m["category"] == "Microcontroller":
                            add("fail", [ref, r2], f"{ref}: the backpack pulls {n} up to {vcc} ({b.volts(vcc):g} V); "
                                f"{r2} {m['name']} pins are not 5 V tolerant: use a level shifter", "levels", c["id"])

    # LEDs with their series resistors
    for ref in sorted(r for r in b.parts if b.kind(r) == "LED"):
        p = b.parts[ref]
        a = next((n for num, n in p["pins"].items() if b.names[ref].get(num) == "A" or num == "2"), None)
        k = next((n for num, n in p["pins"].items() if b.names[ref].get(num) == "K" or num == "1"), None)
        col = re.search(r"red|green|blue|white|yellow|orange|amber", p["value"], re.I)
        vf = {"RED": 2.0, "ORANGE": 2.0, "AMBER": 2.0, "YELLOW": 2.1, "GREEN": 2.9, "BLUE": 3.0, "WHITE": 3.0}.get(
            col.group(0).upper() if col else "", 2.0)
        cat = next((c for c in PARTS if c.get("lcsc") and c["lcsc"] == p.get("lcsc") and c.get("led")), None)
        if cat:
            vf = cat["led"]["vf"]
        if b.is_supply(a) and b.is_gnd(k):
            add("fail", [ref], f"{ref}: LED straight across {a} and {k} with no resistor: it burns out", "led")
            continue
        free = lambda n: n and not b.is_supply(n) and not b.is_gnd(n)  # noqa: E731
        rs = ([(r, o, "A") for r, o in b.on_net(a, "R") if o] if free(a) else []) + \
             ([(r, o, "K") for r, o in b.on_net(k, "R") if o] if free(k) else [])
        if not rs:
            continue
        r, far, side = rs[0]
        ohm = b.ohms(r)
        drive = None
        vs = None
        if side == "A":
            vs = b.volts(far)
            if vs is None:
                drv = [(r2, m) for r2, _ in b.nets.get(far, []) if (m := match_catalog(b, r2)) and m.get("io")]
                if drv:
                    drive = drv[0]
                    vs = drv[0][1]["io"]["v"]
        else:
            vs = b.volts(a)
            drv = [(r2, m) for r2, _ in b.nets.get(far, []) if (m := match_catalog(b, r2)) and m.get("io")]
            if drv:
                drive = drv[0]
        if vs and ohm:
            params = {"vs": vs, "r": ohm, "vf": vf, "if_test": 20, "if_max": (cat or {}).get("led", {}).get("if_max", 0.025) * 1e3,
                      "io_ma": drive[1]["io"]["ma"] if drive else 0}
            res = run_bench("led", params)
            ma = res["metrics"][0]["value"]
            who = f" from {drive[0]}" if drive else ""
            add(res["status"], [ref, r] + ([drive[0]] if drive else []), f"{ref}: {ma:.1f} mA through {r} ({p['value']}{who}, {vs:g} V)",
                "led", cat["id"] if cat else None, {"type": "led", "params": params}, res)

    # addressable LEDs: data level and strip current
    leds = [r for r, c in matched.items() if c in ("ws2812b", "sk6812mini")]
    if leds:
        first = leds[0]
        c = BY_ID[matched[first]]
        vdd_net = next((n for _, n in b.pins_named(first, "VDD")), None)
        vdd = b.volts(vdd_net) if vdd_net else None
        drivers = []
        for r in leds:
            din = next((n for _, n in b.pins_named(r, "DIN|DI")), None)
            chain = [din] + [o for _, o in b.on_net(din, "R") if o] if din else []
            for n in chain:
                drivers += [(r2, m) for r2, _ in b.nets.get(n, []) if (m := match_catalog(b, r2)) and m["category"] == "Microcontroller"]
        if vdd:
            vl = drivers[0][1]["io"]["v"] if drivers else vdd
            params = dict(c["bench"][0][1], vdd=vdd, vlogic=vl, count=len(leds))
            res = run_bench("ws2812", params)
            lvl = res["metrics"][0]
            st = "warn" if lvl["status"] == "fail" else res["status"]
            add(st, leds[:1] + ([drivers[0][0]] if drivers else []),
                f"{len(leds)} x {c['name']} on {vdd_net} ({vdd:g} V)" + (f", data from {drivers[0][0]} at {vl:g} V" if drivers else "")
                + (f": below VIH ({0.7 * vdd:.2f} V), out of spec" if lvl["status"] == "fail" else ""), "ws2812", c["id"],
                {"type": "ws2812", "params": params})

    # I2C buses
    seen = set()
    for net in sorted(b.nets):
        on = [(r, pin) for r, pin in b.nets[net] if re.fullmatch(r"SDA|SCL|SCK|SDI", b.names[r].get(pin, "")) and match_catalog(b, r)]
        mods = [r for r, pin in b.nets[net] if (m := match_catalog(b, r)) and (m.get("module") or {}).get("i2c")]
        if not re.search(r"SDA|SCL", net, re.I) or (not on and not mods) or net in seen:
            continue
        seen.add(net)
        pulls = [(r, o) for r, o in b.on_net(net, "R") if b.is_supply(o)]
        devs = sorted({r for r, _ in on} | set(mods))
        speed = 100 if any(matched.get(r) == "lcd1602_i2c" for r in devs) else 400
        if not pulls:
            st = "warn" if mods else "fail"
            add(st, devs, f"{net}: no pull-up resistor" + (" (modules usually carry their own; check yours)" if mods else ""), "i2c")
            continue
        rp = 1 / sum(1 / (b.ohms(r) or 4700) for r, _ in pulls)
        vb = b.volts(pulls[0][1]) or 3.3
        cpf = 10 * len(b.nets[net]) + 20
        params = {"vbus": vb, "pullup": round(rp), "c_pf": cpf, "f_khz": speed}
        res = run_bench("i2c", params)
        tr = res["metrics"][0]["value"]
        add(res["status"], devs + [r for r, _ in pulls], f"{net}: {eng(rp, 'ohm')} pull-up to {pulls[0][1]}, ~{cpf} pF, "
            f"rise {tr:.0f} ns at {speed} kHz" if tr else f"{net}: the line never rises", "i2c", None, {"type": "i2c", "params": params}, res)
        for r, pin in on:
            m = match_catalog(b, r)
            if m and m.get("io") and not m["io"]["five_v"] and vb > m["io"]["v"] + 0.3:
                add("fail", [r] + [x for x, _ in pulls], f"{net} is pulled up to {vb:g} V but {r} {m['name']} is not 5 V tolerant", "levels", m["id"])

    # crystals and their load capacitors
    for ref in sorted(r for r in b.parts if b.kind(r) == "Y"):
        p = b.parts[ref]
        pins = [n for num, n in sorted(p["pins"].items()) if n and not b.is_gnd(n)]
        caps = [[(r, b.farads(r)) for r, o in b.on_net(n, "C") if b.is_gnd(o)] for n in pins[:2]]
        m = re.search(r"([\d.]+)\s*M", p["value"], re.I)
        if len(pins) < 2:
            continue
        if not all(caps):
            add("fail", [ref], f"{ref}: a crystal pin has no load capacitor to GND", "crystal")
            continue
        if not m:
            continue
        c1, c2 = (caps[0][0][1] or 15e-12) * 1e12, (caps[1][0][1] or 15e-12) * 1e12
        cat = next((c for c in PARTS if c.get("lcsc") and c["lcsc"] == p.get("lcsc") and c["category"] == "Timing"), None)
        cl = cat["bench"][0][1]["cl_pf"] if cat else 10
        params = {"f_mhz": float(m.group(1)), "cl_pf": cl, "c1_pf": c1, "c2_pf": c2, "stray_pf": 3}
        res = run_bench("crystal", params)
        ppm = res["metrics"][1]["value"]
        add(res["status"], [ref, caps[0][0][0], caps[1][0][0]], f"{ref} {p['value']}: {c1:g} + {c2:g} pF load, {ppm:+.1f} ppm"
            + ("" if cat else f" (assuming the crystal wants CL = {cl} pF: check its datasheet)"), "crystal",
            cat["id"] if cat else None, {"type": "crystal", "params": params}, res)

    counts = {s: sum(1 for c in checks if c["status"] == s) for s in ("pass", "info", "warn", "fail")}
    res = {"board": name, "matched": matched, "checks": checks, "counts": counts, "time": time.time()}
    if paths:
        (paths["build"] / "partlab.json").write_text(json.dumps(res, indent=1), encoding="utf-8")
    return res


def board_selftest():
    """A made-up board with one mistake per rule; every rule must catch its mistake. Returns failures."""
    P_ = lambda ref, sym, val, pins, lcsc="": {"ref": ref, "symbol": sym, "value": val, "footprint": "", "lcsc": lcsc,  # noqa: E731
                                               "mpn": "", "dnp": False, "pins": pins}
    netlist = {"parts": [
        P_("U1", "MCU_RaspberryPi:RP2040", "RP2040", {"1": "+3V3", "2": "LED_DIN", "20": "XIN", "21": "XOUT", "45": "+1V1",
                                                      "56": "", "57": "GND"}),
        P_("C1", "Device:C", "100nF", {"1": "+3V3", "2": "GND"}), P_("C2", "Device:C", "1uF", {"1": "+1V1", "2": "GND"}),
        P_("U2", "Sensor:BME280", "BME280", {"1": "GND", "2": "", "3": "SDA", "4": "SCL", "5": "GND", "6": "+5V", "7": "GND", "8": "+5V"}),
        P_("R1", "Device:R", "4.7k", {"1": "+5V", "2": "SDA"}),
        P_("J1", "Connector:USB_C_Receptacle_USB2.0_16P", "USB-C", {"A5": "CC", "B5": "CC", "A4": "+5V", "A1": "GND"}),
        P_("R3", "Device:R", "5.1k", {"1": "CC", "2": "GND"}),
        P_("D1", "Device:LED", "red", {"1": "GND", "2": "+5V"}),
        P_("D2", "Device:LED", "red", {"1": "GND", "2": "N1"}), P_("R2", "Device:R", "100", {"1": "+5V", "2": "N1"}),
        P_("U3", "LED:WS2812B", "WS2812B", {"1": "+5V", "2": "", "3": "GND", "4": "LED_DIN"}),
        P_("Y1", "Device:Crystal_GND24", "12MHz", {"1": "XIN", "2": "GND", "3": "XOUT", "4": "GND"}),
        P_("C3", "Device:C", "15pF", {"1": "XIN", "2": "GND"}),
        P_("U5", "Regulator_Linear:AP2112K-3.3", "AP2112K-3.3", {"1": "+5V", "2": "GND", "3": "", "5": "+3V3"}),
    ]}
    res = board_checks(None, None, netlist)
    want = [("supply", "fail", "U2"), ("needs", "fail", "QSPI_SS (pin 56) is not connected"), ("needs", "fail", "CSB"), ("i2c", "fail", "SCL: no pull-up"),
            ("levels", "fail", "not 5 V tolerant"), ("usbc", "fail", "share one net"), ("led", "fail", "no resistor"),
            ("led", "fail", "D2"), ("ws2812", "warn", "below VIH"), ("crystal", "fail", "no load capacitor"),
            ("needs", "fail", "EN must be driven"), ("needs", "pass", "1 uF on its output")]
    missing = []
    for rule, st, text in want:
        if not any(c["status"] == st and text in c["what"] and (rule == "needs" or c["rule"] == rule) for c in res["checks"]):
            missing.append(f"{rule}/{st} '{text}'")
    return missing, res


# ---------------------------------------------------------------------------------------------- CLI
def parse_sets(args):
    out = {}
    for a in args:
        k, _, v = a.partition("=")
        out[k] = float(v)
    return out


COMMANDS = ("list", "catalog", "bench", "run", "test", "board", "selftest")


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    if not argv or argv[0] in ("-h", "--help"):
        print(__doc__)
        return 0
    cmd, rest = argv[0], argv[1:]
    if cmd not in COMMANDS and (BUILD / cmd / "netlist.json").exists():
        # partlab.py <board> [command ...]: what Studio's pipeline runner and the AI's run_pipeline send
        board = cmd
        cmd, rest = (rest[0], rest[1:]) if rest and rest[0] in COMMANDS else ("board", [board] + rest)
        if cmd == "board" and rest[:1] != [board]:
            rest = [board] + rest
    online = "--offline" not in rest
    rest = [a for a in rest if a != "--offline"]
    sets = []
    while "--set" in rest:
        i = rest.index("--set")
        sets.append(rest[i + 1])
        del rest[i:i + 2]
    only = None
    if "--bench" in rest:
        i = rest.index("--bench")
        only = rest[i + 1]
        del rest[i:i + 2]
    OUT.mkdir(parents=True, exist_ok=True)
    if cmd == "list":
        for cat in CATEGORIES:
            print(cat.upper())
            for p in PARTS:
                if p["category"] == cat:
                    print(f"  {p['id']:<16} {p['name']:<30} {', '.join(b for b, _ in p.get('bench', []))}")
        return 0
    if cmd == "catalog":
        d = write_catalog()
        print(f"CATALOG: {len(d['parts'])} parts, {len(d['benches'])} benches -> {OUT / 'catalog.json'}")
        return 0
    if cmd == "bench":
        if not rest or rest[0] not in BENCHES:
            raise SystemExit(f"Benches: {', '.join(BENCHES)}")
        res = run_bench(rest[0], parse_sets(sets))
        (OUT / "bench.json").write_text(json.dumps(res), encoding="utf-8")
        print_part({"id": rest[0], "name": res["title"], "status": res["status"], "library": [], "benches": [res]})
        for n in res["notes"]:
            print("   ", n)
        return 1 if res["status"] == "fail" else 0
    if cmd == "run":
        if not rest or rest[0] not in BY_ID:
            raise SystemExit(f"Unknown part. Parts: {', '.join(BY_ID)}")
        res = run_part(BY_ID[rest[0]], online, only, parse_sets(sets))
        if only or sets:
            (OUT / "bench.json").write_text(json.dumps(res), encoding="utf-8")
        print_part(res)
        for b in res["benches"]:
            for n in b["notes"]:
                print("   ", n)
        return 1 if res["status"] == "fail" else 0
    if cmd == "selftest":
        missing, res = board_selftest()
        for ch in res["checks"]:
            print(f"  {ch['status']:<4} {ch['rule']:<10} {ch['what']}")
        print("BOARD RULES selftest", "passed" if not missing else "FAILED, not caught: " + "; ".join(missing))
        return 1 if missing else 0
    if cmd == "test":
        write_catalog()
        ids = rest or [p["id"] for p in PARTS]
        bad = [i for i in ids if i not in BY_ID]
        if bad:
            raise SystemExit(f"Unknown part(s): {', '.join(bad)}")
        t0 = time.time()
        results = {}
        for i in ids:
            res = run_part(BY_ID[i], online)
            results[i] = {"status": res["status"], "fails": [t["name"] for t in res["library"] if t["status"] == "fail"]
                          + [b["type"] for b in res["benches"] if b["status"] == "fail"]}
            print_part(res, verbose=res["status"] != "pass")
        if not rest:  # the full suite also proves the board rules catch the mistakes they are for
            missing, _ = board_selftest()
            results["_board_rules"] = {"status": "fail" if missing else "pass", "fails": missing}
            print(("ok   " if not missing else "FAIL ") + "Board rules catch a mistake each" + (f": missed {'; '.join(missing)}" if missing else ""))
        summary = {s: sum(1 for r in results.values() if r["status"] == s) for s in ("pass", "warn", "fail")}
        old = {}
        try:
            old = json.loads((OUT / "results.json").read_text(encoding="utf-8")).get("parts", {})
        except (OSError, ValueError):
            pass
        old.update(results)
        (OUT / "results.json").write_text(json.dumps({"time": time.time(), "parts": old}), encoding="utf-8")
        print(f"PARTS LAB: {len(ids)} parts, {summary['pass']} pass, {summary['warn']} warn, {summary['fail']} fail "
              f"({time.time() - t0:.1f} s)")
        return 1 if summary["fail"] else 0
    if cmd == "board":
        if not rest:
            raise SystemExit("Give the board name")
        name = rest[0]
        pj = BUILD / name / "power.json"
        power = json.loads(pj.read_text(encoding="utf-8")) if pj.exists() else None
        res = board_checks(name, power)
        c = res["counts"]
        print(f"PARTS {name}: {len(res['matched'])} known parts, {len(res['checks'])} checks, {c['fail']} errors, {c['warn']} warnings")
        for ch in res["checks"]:
            if ch["status"] in ("fail", "warn") or "--quiet" not in rest:
                tag = {"fail": "[ERROR]", "warn": "[WARNING]", "pass": "  ok", "info": "  info"}[ch["status"]]
                print(f"  {tag} {ch['what']}")
        return 1 if c["fail"] else 0
    raise SystemExit(f"Unknown command {cmd}. See --help.")


if __name__ == "__main__":
    raise SystemExit(main())
