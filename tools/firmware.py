"""Run MicroPython firmware on a simulated microcontroller whose pins drive the board's real parts.

    uv run tools/firmware.py <board> pins                 # what each GPIO drives (read this before writing code)
    uv run tools/firmware.py <board> check [file] [--seconds 5] [--press SW1@1.5[:0.2]]   # simulated time: what happened
    uv run tools/firmware.py <board> run [file]           # run in real time: JSON events out, commands in (Studio)
    uv run tools/firmware.py <board> new                  # write firmware/<board>/main.py (blink the first LED)
    uv run tools/firmware.py <board> flash [file]         # copy it (and firmware/lib modules) to a real board (mpremote)

The firmware is ordinary MicroPython (firmware/<board>/main.py; libraries in firmware/lib/, e.g. ssd1306.py), so
the same file runs on the real board. Supported here: machine.Pin (in/out, pulls, irq), PWM, ADC, I2C/SoftI2C,
SPI and UART (written bytes only), Timer, time/utime, neopixel, framebuf, micropython, and simulated devices on the
board: LEDs (through resistors or transistors), WS2812 chains, buttons, servos on 3-pin headers, SSD1306/SH1106
OLEDs and sensors on I2C, buzzers, ADC dividers. Chips: RP2040/RP2350 (Pin(25), "GP25"), ESP32 modules (Pin(2)),
STM32 (Pin("PA5")). Parts that are not on the board can be plugged in for the simulation with comment lines:

    # sim: J4 = oled          an SSD1306 on the I2C header J4 (connector nets named SDA/SCL)
    # sim: J3.3 = led red     an LED with 330 ohm on pin 3 of J3
    # sim: IO5 = button       a push button from that net to GND
    # sim: J3.4 = servo       a servo whose signal is that pin
    # sim: GPIO6 = neopixel 8 a WS2812 strip of 8
    # sim: GPIO26 = pot       a potentiometer the ADC reads (a slider in Studio)

Events (run): one JSON object per line: hello (chip, pins, devices), pin (edge), dev (device state), print,
error (with the line in main.py), end. Commands on stdin: {"k":"press","id":"btn:SW1","down":true},
{"k":"adc","id":"pot:GPIO26","v":1.2}.
"""

import json
import math
import os
import re
import sys
import threading
import time as _rtime
import traceback
import types
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import BUILD, ROOT, board_paths  # noqa: E402

FIRMWARE = ROOT / "firmware"
LIB = FIRMWARE / "lib"

I2C_ADDR = {"ssd1306_i2c": 0x3C, "sh1106_i2c": 0x3C, "lcd1602_i2c": 0x27, "bme280": 0x76, "mpu6050": 0x68,
            "sht31": 0x44, "pca9685": 0x40}
LED_VF = {"RED": 2.0, "ORANGE": 2.0, "AMBER": 2.0, "YELLOW": 2.1, "GREEN": 2.9, "BLUE": 3.0, "WHITE": 3.0, "PINK": 3.0}
LED_RGB = {"RED": (255, 50, 40), "ORANGE": (255, 140, 20), "AMBER": (255, 170, 0), "YELLOW": (255, 225, 40),
           "GREEN": (60, 255, 90), "BLUE": (60, 120, 255), "WHITE": (240, 245, 255), "PINK": (255, 90, 200)}


# ---------------------------------------------------------------------------------------------- the board
def led_color(value):
    m = re.search(r"red|orange|amber|yellow|green|blue|white|pink", value or "", re.I)
    return m.group(0).upper() if m else "RED"


class Target:
    """The board seen from the microcontroller: GPIO -> net -> what is attached."""

    def __init__(self, name, sim_lines=()):
        import partlab
        self.name = name
        paths = board_paths(name)
        netlist = json.loads(paths["netlist_json"].read_text(encoding="utf-8"))
        self.b = partlab.Board(netlist)
        self.match = partlab.match_catalog
        power = None
        pj = BUILD / name / "power.json"
        if pj.exists():
            power = json.loads(pj.read_text(encoding="utf-8"))
        rails = {r["net"]: r["v"] for r in (power or {}).get("rails", []) if r.get("v")}
        plain = self.b.volts
        self.volts = lambda n: plain(n) if n and plain(n) is not None else rails.get(n)
        self.mcu, self.family, self.cat = self.find_mcu()
        self.gpio = {}  # key ("GPIO25", "IO2", "PA5") -> (pad, net)
        self.io_v = 3.3
        if self.mcu:
            self.io_v = (self.cat or {}).get("io", {}).get("v", 3.3)
            for num, pname in self.b.names[self.mcu].items():
                key = self.gpio_key(pname)
                if key:
                    self.gpio[key] = (num, self.b.parts[self.mcu]["pins"].get(num))
        self.devices = []  # dicts: id, kind, ref, gpio, label, ...
        self.reset_pins = set()
        self.scan_devices()
        self.virtual(sim_lines)

    def find_mcu(self):
        best = None
        for ref, p in sorted(self.b.parts.items()):
            c = self.match(self.b, ref)
            sym = p["symbol"]
            if (c and c["category"] == "Microcontroller") or sym.startswith(("MCU_", "RF_Module:ESP")):
                s = (c["id"] if c else sym).lower()
                fam = ("rp2" if "rp2" in s else "esp32" if "esp32" in s else "stm32" if "stm32" in s
                       else "avr" if ("atmega" in s or "attiny" in s) else "other")
                if best is None or fam in ("rp2", "esp32", "stm32"):
                    best = (ref, fam, c)
        return best or (None, None, None)

    def gpio_key(self, pname):
        n = pname.upper()
        if self.family == "rp2":
            m = re.match(r"^GPIO(\d+)", n)
            return f"GPIO{int(m.group(1))}" if m else None
        if self.family == "esp32":
            m = re.match(r"^(?:IO|GPIO)(\d+)$", n)
            return f"IO{int(m.group(1))}" if m else None
        if self.family == "stm32":
            m = re.match(r"^P([A-K])(\d+)", n)
            return f"P{m.group(1)}{int(m.group(2))}" if m else None
        return None

    def resolve(self, pid):
        """MicroPython Pin id -> our key."""
        if isinstance(pid, Pin):
            return pid.key
        if isinstance(pid, int):
            return {"rp2": f"GPIO{pid}", "esp32": f"IO{pid}"}.get(self.family, f"GPIO{pid}")
        s = str(pid).upper()
        if self.family == "rp2":
            if s in ("LED", "WL_GPIO0"):
                return "GPIO25"
            m = re.match(r"^(?:GP|GPIO)(\d+)$", s)
            if m:
                return f"GPIO{int(m.group(1))}"
        if self.family == "esp32":
            m = re.match(r"^(?:IO|GPIO|D)?(\d+)$", s)
            if m:
                return f"IO{int(m.group(1))}"
        m = re.match(r"^P([A-K])(\d+)$", s)
        if m:
            return f"P{m.group(1)}{int(m.group(2))}"
        return s

    # -- topology helpers
    def via_r(self, net):
        """[(net, series ohms)]: the net itself and nets one series resistor away."""
        out = [(net, 0.0)]
        for r, o in self.b.on_net(net, "R"):
            if o and not self.b.is_supply(o) and not self.b.is_gnd(o):
                out.append((o, self.b.ohms(r) or 0.0))
        return out

    def led_path(self, ref, from_pin):
        """Resistance on the LED's other side and what that side ends on."""
        p = self.b.parts[ref]["pins"]
        other_pin = next((k for k in p if k != from_pin), None)
        o = p.get(other_pin)
        if self.b.is_gnd(o) or self.b.is_supply(o):
            return 0.0, o
        for r, far in self.b.on_net(o, "R"):
            if self.b.is_gnd(far) or self.b.is_supply(far):
                return self.b.ohms(r) or 0.0, far
        return 0.0, o

    def add(self, **d):
        if not any(x["id"] == d["id"] for x in self.devices):
            self.devices.append(d)

    def led_dev(self, ref, key, active_high, r, supply_v):
        p = self.b.parts[ref]
        col = led_color(p["value"])
        vf = LED_VF[col]
        i = max(0.0, (supply_v - vf) / max(r, 1.0)) if r else 0.02
        self.add(id=f"led:{ref}", kind="led", ref=ref, gpio=key, active_high=active_high, color=LED_RGB[col],
                 full=min(1.0, i / 0.004), ma=round(i * 1e3, 1), label=f"{ref} {col.lower()} LED", r=r)

    def scan_devices(self):
        b = self.b
        for key, (num, net) in self.gpio.items():
            if not net:
                continue
            for n, rs in self.via_r(net):
                for ref, pin in b.nets.get(n, []):
                    if ref == self.mcu:
                        continue
                    k = b.kind(ref)
                    part = b.parts[ref]
                    pname = b.names[ref].get(pin, "")
                    sym = part["symbol"].upper()
                    if k == "LED":
                        r_other, far = self.led_path(ref, pin)
                        if pname == "A" or pin == "2":
                            self.led_dev(ref, key, True, rs + r_other, self.io_v)
                        else:
                            self.led_dev(ref, key, False, rs + r_other, self.volts(far) or self.io_v)
                    elif "NPN" in sym and pname == "B" or ("N-CH" in sym or "Q_NMOS" in sym or "AO3400" in sym) and pname == "G":
                        cpin = next((x for x, nm in b.names[ref].items() if nm in ("C", "D")), None)
                        cnet = part["pins"].get(cpin)
                        for lref, lpin in b.nets.get(cnet, []):
                            if b.kind(lref) == "LED":
                                r_other, far = self.led_path(lref, lpin)
                                self.led_dev(lref, key, True, r_other, self.volts(far) or 5.0)
                    elif re.search(r"WS2812|SK6812|NEOPIXEL", sym) and re.match(r"DI", pname):
                        chain = self.ws_chain(ref)
                        self.add(id=f"np:{ref}", kind="np", ref=ref, refs=chain, gpio=key, n=len(chain),
                                 label=f"{len(chain)} x WS2812 ({ref}...)")
                    elif sym.startswith("SWITCH:"):
                        other = b.other(ref, pin)
                        self.add(id=f"btn:{ref}", kind="btn", ref=ref, gpio=key, level=0 if b.is_gnd(other) else 1,
                                 label=f"{ref} {part['value']} button")
                    elif "BUZZER" in sym or "SPEAKER" in sym:
                        self.add(id=f"buzz:{ref}", kind="buzz", ref=ref, gpio=key, label=f"{ref} buzzer")
                    elif part["symbol"].startswith(("Connector", "Connector_Generic")):
                        nets = list(part["pins"].values())
                        if len(nets) == 3 and any(b.is_gnd(x) for x in nets) and any(b.is_supply(x) for x in nets):
                            self.add(id=f"servo:{ref}", kind="servo", ref=ref, gpio=key, label=f"{ref} servo {part['value']}")
            # pull resistors decide what an input reads with nothing pressed
        # reset buttons: a switch on RUN / EN / NRST
        if self.mcu:
            for num, pname in self.b.names[self.mcu].items():
                if re.fullmatch(r"RUN|EN|CHIP_PU|NRST|RESET|RST", pname):
                    net = self.b.parts[self.mcu]["pins"].get(num)
                    for ref, _ in self.b.nets.get(net, []):
                        if self.b.parts[ref]["symbol"].upper().startswith("SWITCH:"):
                            self.reset_pins.add(ref)
                            self.add(id=f"rst:{ref}", kind="rst", ref=ref, gpio=None, label=f"{ref} reset button")
        # I2C devices the chip can reach
        for ref in sorted(self.b.parts):
            c = self.match(self.b, ref)
            if c and c["id"] in I2C_ADDR and ref != self.mcu:
                addr = I2C_ADDR[c["id"]]
                if c["id"] == "bme280":
                    sdo = next((n for _, n in self.b.pins_named(ref, "SDO")), None)
                    addr = 0x77 if self.b.is_supply(sdo) else 0x76
                nets = self.i2c_nets(ref)
                self.add(id=f"i2c:{ref}", kind="oled" if c["id"] in ("ssd1306_i2c", "sh1106_i2c") else "i2c", ref=ref,
                         gpio=None, addr=addr, part=c["id"], nets=nets, label=f"{ref} {c['name']} @0x{addr:02X}",
                         w=128, h=64)
        # ADC: dividers on analog-capable pins
        for key, (num, net) in self.gpio.items():
            if net and self.adc_channel(key) is not None and self.b.on_net(net, "R"):
                v = self.dc_voltage(net)
                if v is not None:
                    self.add(id=f"pot:{key}", kind="pot", ref=None, gpio=key, v=round(v, 3),
                             label=f"{key} reads {net} ({v:.2f} V)")

    def i2c_nets(self, ref):
        p = self.b.parts[ref]
        out = {}
        for num, net in p["pins"].items():
            nm = self.b.names[ref].get(num, "") or (net or "")
            for want in ("SDA", "SCL"):
                if want in nm.upper() or (want == "SCL" and nm.upper() in ("SCK",)) or (want == "SDA" and nm.upper() == "SDI"):
                    out[want] = net
            if net and "SDA" in net.upper():
                out.setdefault("SDA", net)
            if net and "SCL" in net.upper():
                out.setdefault("SCL", net)
        return out

    def ws_chain(self, first):
        chain, ref, seen = [first], first, {first}
        while True:
            dout = next((n for _, n in self.b.pins_named(ref, "DOUT|DO")), None)
            nxt = None
            for r2, pin in self.b.nets.get(dout, []):
                if r2 not in seen and re.match(r"DI", self.b.names[r2].get(pin, "")):
                    nxt = r2
            if not nxt:
                return chain
            chain.append(nxt)
            seen.add(nxt)
            ref = nxt

    def adc_channel(self, key):
        if self.family == "rp2":
            n = int(key[4:])
            return n - 26 if 26 <= n <= 29 else None
        if self.family == "esp32":
            return int(key[2:])
        return 0 if key.startswith("PA") else None

    def dc_voltage(self, net):
        """DC voltage of a net set by resistors between known rails (a divider), or None."""
        import numpy as np
        nets, edges = {}, []
        todo, seen = [net], {net}
        fixed = {}
        while todo:
            n = todo.pop()
            if self.b.is_gnd(n):
                fixed[n] = 0.0
                continue
            v = self.volts(n)
            if v is not None:
                fixed[n] = v
                continue
            nets.setdefault(n, len(nets))
            for r, o in self.b.on_net(n, "R"):
                if o:
                    edges.append((n, o, 1 / max(self.b.ohms(r) or 1e9, 1e-3)))
                    if o not in seen:
                        seen.add(o)
                        todo.append(o)
        if net not in nets:
            return fixed.get(net)
        if len(set(fixed.values())) < 2:  # not a divider between two known voltages
            return None
        a = np.zeros((len(nets), len(nets)))
        rhs = np.zeros(len(nets))
        for x, y, g in edges:
            for p, q in ((x, y), (y, x)):
                if p in nets:
                    a[nets[p], nets[p]] += g
                    if q in nets:
                        a[nets[p], nets[q]] -= g
                    else:
                        rhs[nets[p]] += g * fixed.get(q, 0.0)
        try:
            return float(np.linalg.solve(a + np.eye(len(nets)) * 1e-12, rhs)[nets[net]])
        except np.linalg.LinAlgError:
            return None

    def virtual(self, lines):
        """'# sim: J4 = oled' lines: parts plugged in for the simulation only."""
        for ln in lines:
            m = re.match(r"\s*#\s*sim:\s*([\w.+-]+)\s*=\s*(\w+)\s*(.*)$", ln)
            if not m:
                continue
            where, kind, arg = m.group(1), m.group(2).lower(), m.group(3).strip()
            ref, _, pin = where.partition(".")
            nets = []
            if ref in self.b.parts:
                pins = self.b.parts[ref]["pins"]
                nets = [pins.get(pin)] if pin else list(pins.values())
            else:
                key = self.resolve(where)
                if key in self.gpio:
                    nets = [self.gpio[key][1]]
                elif where in self.b.nets:
                    nets = [where]
            keys = [k for k, (_, n) in self.gpio.items() if n and any(n == x or n in dict(self.via_r(x)) for x in nets if x)]
            key = keys[0] if keys else None
            at = ref if ref in self.b.parts else (self.mcu or "")
            if kind == "oled":
                sig = {}
                for n in nets:
                    for w in ("SDA", "SCL"):
                        if n and w in n.upper():
                            sig[w] = n
                self.add(id=f"oled:{where}", kind="oled", ref=at, gpio=None, addr=0x3C, part="ssd1306_i2c", nets=sig,
                         label=f"OLED on {where} (simulated)", w=128, h=64, virtual=True)
            elif kind == "led" and key:
                col = led_color(arg)
                i = max(0.0, (self.io_v - LED_VF[col]) / 330)
                self.add(id=f"led:{where}", kind="led", ref=at, gpio=key, active_high=True, color=LED_RGB[col],
                         full=min(1.0, i / 0.004), ma=round(i * 1e3, 1), label=f"{col.lower()} LED on {where} (simulated)",
                         virtual=True, r=330)
            elif kind == "button" and key:
                self.add(id=f"btn:{where}", kind="btn", ref=at, gpio=key, level=0, label=f"button on {where} (simulated)", virtual=True)
            elif kind == "servo" and key:
                self.add(id=f"servo:{where}", kind="servo", ref=at, gpio=key, label=f"servo on {where} (simulated)", virtual=True)
            elif kind == "neopixel" and key:
                n = int(arg.split()[0]) if arg.split() and arg.split()[0].isdigit() else 8
                self.add(id=f"np:{where}", kind="np", ref=at, refs=[], gpio=key, n=n, label=f"{n} x WS2812 on {where} (simulated)", virtual=True)
            elif kind == "pot" and key:
                self.add(id=f"pot:{key}", kind="pot", ref=at, gpio=key, v=self.io_v / 2, label=f"potentiometer on {where} (simulated)", virtual=True)
            elif kind == "buzzer" and key:
                self.add(id=f"buzz:{where}", kind="buzz", ref=at, gpio=key, label=f"buzzer on {where} (simulated)", virtual=True)

    def pin_table(self):
        rows = []
        for key in sorted(self.gpio, key=lambda k: (re.sub(r"\d+", "", k), int(re.sub(r"\D", "", k) or 0))):
            num, net = self.gpio[key]
            what = [d["label"] for d in self.devices if d.get("gpio") == key]
            for d in self.devices:
                if d["kind"] in ("i2c", "oled") and net in d.get("nets", {}).values():
                    what.append(f"{[k for k, v in d['nets'].items() if v == net][0]} of {d['label']}")
            rows.append({"gpio": key, "pad": num, "net": net, "what": what})
        return rows


# ---------------------------------------------------------------------------------------------- the simulator
class Stop(BaseException):
    pass


class Sim:
    def __init__(self, target, realtime=True, seconds=None):
        self.t = target
        self.realtime = realtime
        self.limit = seconds
        self.vclock = 0.0
        self.t0 = _rtime.monotonic()
        self.lock = threading.RLock()
        self.out_mode = {}  # key -> "out" | "in" | "pwm" | "od"
        self.level = {}  # key -> 0/1 driven level
        self.pull = {}
        self.pwm = {}  # key -> (freq, duty 0..1)
        self.pressed = set()
        self.adc_v = {d["gpio"]: d["v"] for d in target.devices if d["kind"] == "pot"}
        self.irqs = {}
        self.dev_state = {}
        self.pending = {}
        self.edges = {}  # key -> [times]
        self.prints = []
        self.errors = []
        self.events = 0
        self.i2c = {d["id"]: I2CDevice(d) for d in target.devices if d["kind"] in ("i2c", "oled")}
        self.timers = []
        self.stopped = False
        self.restart = False
        self.script = []  # check --press: [(t, device id, down)] in simulated time

    def now(self):
        return (_rtime.monotonic() - self.t0) if self.realtime else self.vclock

    def emit(self, ev):
        self.events += 1
        if self.realtime:
            ev["t"] = round(self.now(), 4)
            line = json.dumps(ev, separators=(",", ":"))
            with self.lock:
                sys.stdout.write(line + "\n")
                sys.stdout.flush()

    def sleep(self, s):
        if self.stopped:
            raise Stop()
        if s < 0:
            return
        if self.realtime:
            end = _rtime.monotonic() + s
            while True:
                left = end - _rtime.monotonic()
                if left <= 0 or self.stopped:
                    break
                _rtime.sleep(min(left, 0.05))
            if self.stopped:
                raise Stop()
        else:
            end = self.vclock + s
            while self.script and self.script[0][0] <= end:
                t, did, down = self.script.pop(0)
                self.vclock = max(self.vclock, t)
                self.run_timers()
                self.prints.append(f"[{'pressed' if down else 'released'} {did.split(':')[-1]} at {self.vclock:.2f} s]")
                self.press(did, down)
                if self.stopped:
                    raise Stop()
            self.vclock = end
            self.run_timers()
            if self.limit is not None and self.vclock >= self.limit:
                raise Stop()

    def run_timers(self):
        for tm in list(self.timers):
            while tm.active and tm.next <= self.vclock:
                tm.next += tm.period
                if tm.oneshot:
                    tm.active = False
                tm.fire()

    # -- pins
    def drive(self, key, v):
        v = 1 if v else 0
        with self.lock:
            old = self.level.get(key)
            self.level[key] = v
            if key in self.pwm:
                del self.pwm[key]
        if old != v:
            self.edges.setdefault(key, []).append(self.now())
            self.emit({"k": "pin", "g": key, "v": v})
        self.update(key)

    def set_pwm(self, key, freq, duty):
        with self.lock:
            self.pwm[key] = (freq, max(0.0, min(1.0, duty)))
        self.emit({"k": "pwm", "g": key, "f": freq, "d": round(duty, 4)})
        self.update(key)

    def read(self, key):
        for d in self.t.devices:
            if d["kind"] == "btn" and d["gpio"] == key and d["id"] in self.pressed:
                return d["level"]
        if self.out_mode.get(key) == "out":
            return self.level.get(key, 0)
        net = self.t.gpio.get(key, (None, None))[1]
        if net:
            for r, o in self.t.b.on_net(net, "R"):
                if self.t.b.is_supply(o):
                    return 1
                if self.t.b.is_gnd(o):
                    return 0
            if self.t.b.is_supply(net):
                return 1
            if self.t.b.is_gnd(net):
                return 0
        p = self.pull.get(key)
        return 1 if p == 1 else 0

    def duty(self, key):
        if key in self.pwm:
            return self.pwm[key][1]
        return float(self.level.get(key, 0))

    def update(self, key):
        for d in self.t.devices:
            if d.get("gpio") != key:
                continue
            k = d["kind"]
            if k == "led":
                du = self.duty(key)
                on = du if d["active_high"] else 1 - du
                self.set_dev(d["id"], {"b": round(on * d["full"], 3)})
            elif k == "servo" and key in self.pwm:
                f, du = self.pwm[key]
                us = du / f * 1e6 if f else 0
                ang = max(0.0, min(180.0, (us - 500) / 2000 * 180)) if 400 < us < 2700 else None
                self.set_dev(d["id"], {"us": round(us), "angle": None if ang is None else round(ang, 1)})
            elif k == "buzz":
                hz = self.pwm[key][0] if key in self.pwm and self.pwm[key][1] > 0 else 0
                self.set_dev(d["id"], {"hz": hz, "on": self.level.get(key, 0) or bool(hz)})

    def set_dev(self, did, state):
        if self.dev_state.get(did) == state:
            return
        self.dev_state[did] = state
        with self.lock:
            self.pending[did] = state

    def flusher(self):
        while not self.stopped:
            _rtime.sleep(0.02)
            self.flush()

    def flush(self):
        with self.lock:
            items, self.pending = self.pending, {}
        for did, st in items.items():
            self.emit(dict({"k": "dev", "id": did}, **st))

    def press(self, did, down):
        dev = next((d for d in self.t.devices if d["id"] == did), None)
        if not dev:
            return
        if dev["kind"] == "rst":
            if down:
                self.restart = True
                self.stopped = True
            return
        key = dev["gpio"]
        before = self.read(key)
        (self.pressed.add if down else self.pressed.discard)(did)
        after = self.read(key)
        self.set_dev(did, {"down": down})
        if before != after and key in self.irqs:
            h, trig = self.irqs[key]
            if (after == 0 and trig & Pin.IRQ_FALLING) or (after == 1 and trig & Pin.IRQ_RISING):
                try:
                    h(PIN_OBJ.get(key) or Pin(key))
                except Exception as e:  # noqa: BLE001
                    self.report(e)

    def report(self, e):
        tb = traceback.extract_tb(e.__traceback__)
        main_file = getattr(self, "src", "main.py")
        line = next((f.lineno for f in reversed(tb) if f.filename == main_file), None)
        text = "".join(traceback.format_exception_only(type(e), e)).strip()
        where = next((f"{Path(f.filename).name}:{f.lineno}" for f in reversed(tb) if "firmware" in f.filename or f.filename == main_file), "")
        self.errors.append({"text": text, "line": line, "where": where})
        self.emit({"k": "error", "text": text, "line": line, "where": where})

    def stdin_loop(self):
        for raw in sys.stdin:
            try:
                c = json.loads(raw)
            except ValueError:
                continue
            if c.get("k") == "press":
                self.press(c.get("id"), bool(c.get("down")))
            elif c.get("k") == "adc":
                d = next((d for d in self.t.devices if d["id"] == c.get("id")), None)
                if d:
                    self.adc_v[d["gpio"]] = float(c.get("v", 0))
            elif c.get("k") == "stop":
                self.stopped = True
                return


SIM = None
PIN_OBJ = {}


class I2CDevice:
    """A device on the bus: SSD1306/SH1106 decode commands into a framebuffer; sensors answer from registers."""

    def __init__(self, d):
        self.d = d
        self.addr = d["addr"]
        self.oled = d["kind"] == "oled"
        self.w, self.h = d.get("w", 128), d.get("h", 64)
        self.ram = bytearray(self.w * self.h // 8)
        self.col = self.page = 0
        self.c0, self.c1, self.p0, self.p1 = 0, self.w - 1, 0, self.h // 8 - 1
        self.on = False
        self.invert = False
        self.reg = 0
        self.regs = {}
        part = d.get("part")
        if part == "bme280":
            self.regs = {0xD0: [0x60]}
        elif part == "mpu6050":
            self.regs = {0x75: [0x68], 0x3B: [0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x0B, 0x00, 0, 0, 0, 0, 0, 0]}
        elif part == "sht31":
            self.regs = {}
        self.cmdq = []

    def write(self, data):
        if self.oled:
            self.oled_write(bytes(data))
        elif data:
            self.reg = data[0]
            for i, v in enumerate(data[1:]):
                self.regs[self.reg + i] = [v]

    def read(self, n):
        if self.d.get("part") == "sht31":
            raw = [0x66, 0x66, 0x93, 0x80, 0x00, 0xA2]  # ~25 C, 50 %RH
            return bytes(raw[:n])
        out = []
        r = self.reg
        while len(out) < n:
            v = self.regs.get(r)
            if v and len(v) > 1:
                out.extend(v)
                r += len(v)
            else:
                out.append(v[0] if v else 0)
                r += 1
        return bytes(out[:n])

    def oled_write(self, data):
        i = 0
        while i < len(data):
            ctrl = data[i]
            i += 1
            if ctrl & 0x40:  # data bytes follow
                for v in data[i:]:
                    self.ram_put(v)
                SIM.set_dev(self.d["id"], {"on": self.on, "inv": self.invert, "w": self.w, "h": self.h, "bits": self.ram.hex()})
                return
            if i < len(data):
                self.cmd(data[i])
                i += 1
                if not ctrl & 0x80:  # Co = 0: the rest are commands
                    while i < len(data):
                        self.cmd(data[i])
                        i += 1

    def cmd(self, c):
        if self.cmdq:
            self.cmdq.append(c)
            need = {0x21: 3, 0x22: 3, 0x20: 2, 0x81: 2, 0xA8: 2, 0xD3: 2, 0xD5: 2, 0xD9: 2, 0xDA: 2, 0xDB: 2, 0x8D: 2}.get(self.cmdq[0], 1)
            if len(self.cmdq) >= need:
                q, self.cmdq = self.cmdq, []
                if q[0] == 0x21:
                    self.c0, self.c1 = q[1] % self.w, q[2] % self.w
                    self.col = self.c0
                elif q[0] == 0x22:
                    self.p0, self.p1 = q[1] % (self.h // 8), q[2] % (self.h // 8)
                    self.page = self.p0
            return
        if c in (0x21, 0x22, 0x20, 0x81, 0xA8, 0xD3, 0xD5, 0xD9, 0xDA, 0xDB, 0x8D):
            self.cmdq = [c]
        elif c == 0xAF:
            self.on = True
        elif c == 0xAE:
            self.on = False
        elif c in (0xA6, 0xA7):
            self.invert = c == 0xA7
        elif 0xB0 <= c <= 0xB7:
            self.page = c & 7
            self.p0, self.p1, self.c0, self.c1 = self.page, self.page, 0, self.w - 1  # page addressing (SH1106)
        elif c <= 0x0F:
            self.col = (self.col & 0xF0) | c
        elif 0x10 <= c <= 0x1F:
            self.col = (self.col & 0x0F) | ((c & 0x0F) << 4)
        if self.on or c in (0xAE, 0xAF, 0xA6, 0xA7):
            SIM.set_dev(self.d["id"], {"on": self.on, "inv": self.invert, "w": self.w, "h": self.h, "bits": self.ram.hex()})

    def ram_put(self, v):
        col = self.col - (2 if self.d.get("part") == "sh1106_i2c" else 0)
        if 0 <= col < self.w and 0 <= self.page < self.h // 8:
            self.ram[self.page * self.w + col] = v
        self.col += 1
        if self.col > self.c1:
            self.col = self.c0
            self.page += 1
            if self.page > self.p1:
                self.page = self.p0


# ---------------------------------------------------------------------------------------------- MicroPython modules
class Pin:
    IN, OUT, OPEN_DRAIN, ALT = 0, 1, 2, 3
    PULL_UP, PULL_DOWN = 1, 2
    IRQ_FALLING, IRQ_RISING = 4, 8

    def __init__(self, pid, mode=-1, pull=-1, value=None, **kw):
        self.key = SIM.t.resolve(pid)
        self.id = pid
        PIN_OBJ[self.key] = self
        self.init(mode, pull, value)

    def init(self, mode=-1, pull=-1, value=None, **kw):
        if mode == Pin.OUT or mode == Pin.OPEN_DRAIN:
            SIM.out_mode[self.key] = "out"
        elif mode == Pin.IN:
            SIM.out_mode[self.key] = "in"
        if pull in (Pin.PULL_UP, Pin.PULL_DOWN):
            SIM.pull[self.key] = 1 if pull == Pin.PULL_UP else 0
        if value is not None:
            self.value(value)
        elif mode == Pin.OUT and self.key not in SIM.level:
            SIM.drive(self.key, 0)

    def value(self, v=None):
        if v is None:
            return SIM.read(self.key)
        SIM.drive(self.key, v)

    __call__ = value

    def on(self):
        SIM.drive(self.key, 1)

    def off(self):
        SIM.drive(self.key, 0)

    high, low = on, off

    def toggle(self):
        SIM.drive(self.key, 0 if SIM.level.get(self.key) else 1)

    def irq(self, handler=None, trigger=IRQ_FALLING | IRQ_RISING, **kw):
        SIM.irqs[self.key] = (handler, trigger)

    def __repr__(self):
        return f"Pin({self.id})"


class PWM:
    def __init__(self, pin, freq=None, duty_u16=None, duty_ns=None, **kw):
        self.pin = pin if isinstance(pin, Pin) else Pin(pin)
        self._f = freq or 1000
        self._d = 0.0
        if duty_u16 is not None:
            self.duty_u16(duty_u16)
        elif duty_ns is not None:
            self.duty_ns(duty_ns)

    def _set(self):
        SIM.set_pwm(self.pin.key, self._f, self._d)

    def freq(self, f=None):
        if f is None:
            return self._f
        self._f = f
        self._set()

    def duty_u16(self, d=None):
        if d is None:
            return int(self._d * 65535)
        self._d = max(0, min(65535, int(d))) / 65535
        self._set()

    def duty(self, d=None):  # ESP32 0..1023
        if d is None:
            return int(self._d * 1023)
        self._d = max(0, min(1023, int(d))) / 1023
        self._set()

    def duty_ns(self, ns=None):
        if ns is None:
            return int(self._d / self._f * 1e9)
        self._d = min(1.0, ns * 1e-9 * self._f)
        self._set()

    def deinit(self):
        SIM.drive(self.pin.key, 0)


class ADC:
    CORE_TEMP = 4
    ATTN_11DB = 3
    WIDTH_12BIT = 3

    def __init__(self, src, **kw):
        if isinstance(src, int) and SIM.t.family == "rp2" and src <= 4:
            self.key = f"GPIO{26 + src}" if src < 4 else "TEMP"
        else:
            self.key = (src if isinstance(src, Pin) else Pin(src)).key

    def _v(self):
        if self.key == "TEMP":
            return 0.706
        if self.key in SIM.adc_v:
            return SIM.adc_v[self.key]
        net = SIM.t.gpio.get(self.key, (None, None))[1]
        v = SIM.t.dc_voltage(net) if net else None
        return v if v is not None else 0.0

    def read_u16(self):
        return max(0, min(65535, int(self._v() / SIM.t.io_v * 65535)))

    def read(self):
        return self.read_u16() >> 4

    def read_uv(self):
        return int(self._v() * 1e6)

    def atten(self, *a):
        pass

    width = atten


class I2C:
    def __init__(self, *args, scl=None, sda=None, freq=400000, **kw):
        if scl is None or sda is None:
            # defaults: the bus whose nets the board names SDA/SCL
            keys = {}
            for k, (_, n) in SIM.t.gpio.items():
                for w in ("SDA", "SCL"):
                    if n and w in n.upper():
                        keys[w] = k
            self.scl, self.sda = keys.get("SCL"), keys.get("SDA")
        else:
            self.scl = (scl if isinstance(scl, Pin) else Pin(scl)).key
            self.sda = (sda if isinstance(sda, Pin) else Pin(sda)).key

    def _reach(self):
        g = SIM.t.gpio
        nets = {g.get(self.sda, (0, None))[1], g.get(self.scl, (0, None))[1]}
        out = {}
        for did, dev in SIM.i2c.items():
            dn = dev.d.get("nets", {})
            if dn.get("SDA") in nets and dn.get("SCL") in nets:
                out[dev.addr] = dev
        return out

    def scan(self):
        return sorted(self._reach())

    def _dev(self, addr):
        d = self._reach().get(addr)
        if not d:
            raise OSError(19, "ENODEV: nothing answers at 0x%02X on these pins" % addr)
        return d

    def writeto(self, addr, buf, stop=True):
        self._dev(addr).write(bytes(buf))
        return len(buf)

    def writevto(self, addr, vector, stop=True):
        data = b"".join(bytes(v) for v in vector)
        self._dev(addr).write(data)
        return len(data)

    def readfrom(self, addr, n, stop=True):
        return self._dev(addr).read(n)

    def readfrom_into(self, addr, buf, stop=True):
        data = self.readfrom(addr, len(buf))
        buf[:] = data

    def writeto_mem(self, addr, reg, buf, **kw):
        self._dev(addr).write(bytes([reg]) + bytes(buf))

    def readfrom_mem(self, addr, reg, n, **kw):
        d = self._dev(addr)
        d.write(bytes([reg]))
        return d.read(n)

    def readfrom_mem_into(self, addr, reg, buf, **kw):
        buf[:] = self.readfrom_mem(addr, reg, len(buf))


class SPI:
    MSB, LSB = 0, 1

    def __init__(self, *a, **kw):
        pass

    def init(self, *a, **kw):
        pass

    def write(self, buf):
        pass

    def read(self, n, write=0):
        return bytes(n)

    def readinto(self, buf, write=0):
        pass

    def write_readinto(self, w, r):
        pass

    def deinit(self):
        pass


class UART:
    def __init__(self, uid=0, baudrate=115200, **kw):
        self.uid = uid

    def init(self, *a, **kw):
        pass

    def write(self, buf):
        text = bytes(buf).decode("utf-8", "replace")
        _print(f"[UART{self.uid}] {text.rstrip()}")
        return len(buf)

    def any(self):
        return 0

    def read(self, n=None):
        return None

    readline = read


class Timer:
    ONE_SHOT, PERIODIC = 0, 1

    def __init__(self, tid=-1, **kw):
        self.active = False
        if kw:
            self.init(**kw)

    def init(self, mode=PERIODIC, period=-1, freq=-1, callback=None, **kw):
        self.period = (1 / freq) if freq and freq > 0 else period / 1000
        self.oneshot = mode == Timer.ONE_SHOT
        self.cb = callback
        self.active = True
        self.next = SIM.now() + self.period
        if self not in SIM.timers:
            SIM.timers.append(self)
        if SIM.realtime:
            threading.Thread(target=self._loop, daemon=True).start()

    def _loop(self):
        while self.active and not SIM.stopped:
            _rtime.sleep(max(0.0, self.next - SIM.now()))
            if not self.active or SIM.stopped:
                return
            self.next += self.period
            if self.oneshot:
                self.active = False
            self.fire()

    def fire(self):
        try:
            if self.cb:
                self.cb(self)
        except Stop:
            raise
        except Exception as e:  # noqa: BLE001
            SIM.report(e)

    def deinit(self):
        self.active = False


def _print(*args, sep=" ", end="\n", **kw):
    text = sep.join(str(a) for a in args)
    SIM.prints.append(text)
    if SIM.realtime:
        SIM.emit({"k": "print", "text": text})


def _modules():
    machine = types.ModuleType("machine")
    for c in (Pin, PWM, ADC, I2C, SPI, UART, Timer):
        setattr(machine, c.__name__, c)
    machine.SoftI2C = I2C
    machine.SoftSPI = SPI
    machine.freq = lambda f=None: 125_000_000 if f is None else None
    machine.unique_id = lambda: b"\xa1\xb2\xc3\xd4\xe5\xf6\x07\x18"
    machine.idle = lambda: SIM.sleep(0.001)
    machine.lightsleep = machine.deepsleep = lambda ms=0: SIM.sleep(ms / 1000)

    def reset():
        SIM.restart = True
        raise Stop()

    machine.reset = machine.soft_reset = reset
    machine.disable_irq = lambda: 0
    machine.enable_irq = lambda s=0: None
    machine.time_pulse_us = lambda pin, level, timeout=1000000: -1

    t = types.ModuleType("time")
    t.sleep = lambda s: SIM.sleep(s)
    t.sleep_ms = lambda ms: SIM.sleep(ms / 1000)
    t.sleep_us = lambda us: SIM.sleep(us / 1e6)
    t.ticks_ms = lambda: int(SIM.now() * 1000) & 0x3FFFFFFF
    t.ticks_us = lambda: int(SIM.now() * 1e6) & 0x3FFFFFFF
    t.ticks_cpu = t.ticks_us
    t.ticks_add = lambda a, b: (a + b) & 0x3FFFFFFF
    t.ticks_diff = lambda a, b: ((a - b + 0x20000000) & 0x3FFFFFFF) - 0x20000000
    t.time = lambda: int(_rtime.time())
    t.time_ns = lambda: _rtime.time_ns()
    t.localtime = lambda s=None: _rtime.localtime(s)[:8]
    t.gmtime = t.localtime
    t.mktime = lambda tt: int(_rtime.mktime(tuple(tt) + (0,) * (9 - len(tt))))

    mp = types.ModuleType("micropython")
    mp.const = lambda x: x
    mp.native = mp.viper = lambda f: f
    mp.alloc_emergency_exception_buf = lambda n: None
    mp.mem_info = mp.qstr_info = lambda *a: None
    mp.schedule = lambda f, a: f(a)

    npm = types.ModuleType("neopixel")

    class NeoPixel:
        ORDER = (1, 0, 2, 3)

        def __init__(self, pin, n, bpp=3, timing=1):
            self.pin = pin if isinstance(pin, Pin) else Pin(pin)
            self.n = n
            self.buf = [(0, 0, 0)] * n

        def __len__(self):
            return self.n

        def __setitem__(self, i, v):
            self.buf[i] = tuple(int(x) & 255 for x in v[:3])

        def __getitem__(self, i):
            return self.buf[i]

        def fill(self, v):
            self.buf = [tuple(int(x) & 255 for x in v[:3])] * self.n

        def write(self):
            for d in SIM.t.devices:
                if d["kind"] == "np" and d["gpio"] == self.pin.key:
                    SIM.set_dev(d["id"], {"colors": [list(c) for c in self.buf[: max(d["n"], 1)]]})
            SIM.edges.setdefault(self.pin.key, []).append(SIM.now())

    npm.NeoPixel = NeoPixel

    gc = types.ModuleType("gc")
    gc.collect = lambda: None
    gc.mem_free = lambda: 180_000
    gc.mem_alloc = lambda: 20_000
    gc.enable = gc.disable = lambda: None

    blocked = {}
    for name, why in (("rp2", "PIO state machines aren't simulated"), ("_thread", "threads aren't simulated"),
                      ("network", "Wi-Fi isn't simulated"), ("bluetooth", "Bluetooth isn't simulated")):
        m = types.ModuleType(name)

        def nope(*a, _why=why, **k):
            raise NotImplementedError(_why)

        m.__getattr__ = lambda attr, _nope=nope: _nope
        blocked[name] = m
    mods = {"machine": machine, "time": t, "utime": t, "micropython": mp, "neopixel": npm, "gc": gc,
            "framebuf": _framebuf(), **blocked}
    return mods


# ---------------------------------------------------------------------------------------------- framebuf
_FONT = None


def font8():
    """8x8 glyphs for framebuf.text (PIL's bitmap font; close to, not the same as, MicroPython's). Cached in build/_firmware."""
    global _FONT
    if _FONT:
        return _FONT
    cache = BUILD / "_firmware" / "font8x8_v3.json"
    try:
        _FONT = {int(k): v for k, v in json.loads(cache.read_text(encoding="utf-8")).items()}
        return _FONT
    except (OSError, ValueError):
        pass
    from PIL import Image, ImageDraw, ImageFont
    f = ImageFont.load_default_imagefont()  # PIL's crisp bitmap font: rows 2..10 of its cell, 9 and 10 merged
    _FONT = {}
    for c in range(32, 127):
        img = Image.new("L", (8, 14), 0)
        ImageDraw.Draw(img).text((1, 0), chr(c), fill=255, font=f)
        px = img.load()
        on = lambda x, y: px[x, y] > 110  # noqa: E731
        cols = []
        for x in range(8):
            bits = sum(1 << (y - 2) for y in range(2, 9) if on(x, y))
            if on(x, 9) or on(x, 10):
                bits |= 1 << 7
            cols.append(bits)
        _FONT[c] = cols
    cache.parent.mkdir(parents=True, exist_ok=True)
    cache.write_text(json.dumps(_FONT), encoding="utf-8")
    return _FONT


def _framebuf():
    fb = types.ModuleType("framebuf")
    fb.MONO_VLSB, fb.MONO_HLSB, fb.MONO_HMSB, fb.RGB565, fb.GS8 = 0, 3, 4, 1, 6

    class FrameBuffer:
        def __init__(self, buf, w, h, fmt=0, stride=None):
            self.buf, self.w, self.h, self.fmt = buf, w, h, fmt

        def pixel(self, x, y, c=None):
            if not (0 <= x < self.w and 0 <= y < self.h):
                return None if c is not None else 0
            i, bit = (y // 8) * self.w + x, 1 << (y % 8)
            if c is None:
                return 1 if self.buf[i] & bit else 0
            if c:
                self.buf[i] |= bit
            else:
                self.buf[i] &= ~bit & 0xFF

        def fill(self, c):
            v = 0xFF if c else 0
            for i in range(len(self.buf)):
                self.buf[i] = v

        def fill_rect(self, x, y, w, h, c):
            for yy in range(max(0, y), min(self.h, y + h)):
                for xx in range(max(0, x), min(self.w, x + w)):
                    self.pixel(xx, yy, c)

        def hline(self, x, y, w, c):
            self.fill_rect(x, y, w, 1, c)

        def vline(self, x, y, h, c):
            self.fill_rect(x, y, 1, h, c)

        def rect(self, x, y, w, h, c, f=False):
            if f:
                return self.fill_rect(x, y, w, h, c)
            self.hline(x, y, w, c)
            self.hline(x, y + h - 1, w, c)
            self.vline(x, y, h, c)
            self.vline(x + w - 1, y, h, c)

        def line(self, x0, y0, x1, y1, c):
            dx, dy = abs(x1 - x0), -abs(y1 - y0)
            sx, sy = (1 if x0 < x1 else -1), (1 if y0 < y1 else -1)
            err = dx + dy
            while True:
                self.pixel(x0, y0, c)
                if x0 == x1 and y0 == y1:
                    break
                e2 = 2 * err
                if e2 >= dy:
                    err += dy
                    x0 += sx
                if e2 <= dx:
                    err += dx
                    y0 += sy

        def ellipse(self, x, y, xr, yr, c, f=False, m=15):
            for a in range(0, 360, 2):
                px, py = x + xr * math.cos(math.radians(a)), y + yr * math.sin(math.radians(a))
                if f:
                    self.line(x, int(round(py)), int(round(px)), int(round(py)), c)
                else:
                    self.pixel(int(round(px)), int(round(py)), c)

        def text(self, s, x, y, c=1):
            font = font8()
            for ch in str(s):
                cols = font.get(ord(ch), font[ord("?")])
                for i, col in enumerate(cols):
                    for j in range(8):
                        if col >> j & 1:
                            self.pixel(x + i, y + j, c)
                x += 8

        def scroll(self, dx, dy):
            old = bytes(self.buf)
            src = FrameBuffer(bytearray(old), self.w, self.h)
            for yy in range(self.h):
                for xx in range(self.w):
                    sx, sy = xx - dx, yy - dy
                    if 0 <= sx < self.w and 0 <= sy < self.h:
                        self.pixel(xx, yy, src.pixel(sx, sy))

        def blit(self, other, x, y, key=-1, palette=None):
            for yy in range(other.h):
                for xx in range(other.w):
                    c = other.pixel(xx, yy)
                    if c != key:
                        self.pixel(x + xx, y + yy, c)

    fb.FrameBuffer = FrameBuffer
    fb.FrameBuffer1 = FrameBuffer
    return fb


# ---------------------------------------------------------------------------------------------- running
def firmware_file(board, given=None):
    return Path(given) if given else FIRMWARE / board / "main.py"


def execute(board, path, realtime, seconds=None, presses=()):
    global SIM
    src = path.read_text(encoding="utf-8")
    target = Target(board, src.splitlines())
    while True:
        SIM = Sim(target, realtime, seconds)
        SIM.src = str(path)
        for ref, at, hold in presses:
            dev = next((d for d in target.devices if d["kind"] in ("btn", "rst") and (d["id"] == ref or d["ref"] == ref or d["id"].split(":")[-1] == ref)), None)
            if dev is None:
                raise SystemExit(f"--press {ref}: no button by that name (buttons: {', '.join(d['id'] for d in target.devices if d['kind'] in ('btn', 'rst')) or 'none'})")
            SIM.script += [(at, dev["id"], True), (at + hold, dev["id"], False)]
        SIM.script.sort(key=lambda x: x[0])
        PIN_OBJ.clear()
        mods = _modules()
        saved = {k: sys.modules.get(k) for k in mods}
        sys.modules.update(mods)
        for d in target.devices:  # buttons and pots start released / at their divider value
            if d["kind"] == "led":
                SIM.set_dev(d["id"], {"b": 0.0})
        if realtime:
            SIM.emit({"k": "hello", "board": board, "mcu": target.mcu, "family": target.family,
                      "pins": target.pin_table(), "devices": target.devices, "file": str(path.relative_to(ROOT)) if path.is_relative_to(ROOT) else str(path)})
            threading.Thread(target=SIM.flusher, daemon=True).start()
            threading.Thread(target=SIM.stdin_loop, daemon=True).start()
        g = {"__name__": "__main__", "__file__": str(path), "print": _print}
        sys.path[:0] = [str(path.parent), str(LIB)]
        try:
            exec(compile(src, str(path), "exec"), g)
            if realtime and SIM.timers:  # main returned but timers keep running
                while not SIM.stopped and any(t.active for t in SIM.timers):
                    _rtime.sleep(0.05)
        except Stop:
            pass
        except SyntaxError as e:
            SIM.errors.append({"text": f"SyntaxError: {e.msg}", "line": e.lineno, "where": f"main.py:{e.lineno}"})
            SIM.emit({"k": "error", "text": f"SyntaxError: {e.msg}", "line": e.lineno})
        except Exception as e:  # noqa: BLE001
            SIM.report(e)
        finally:
            del sys.path[:2]
            for k, v in saved.items():
                if v is None:
                    sys.modules.pop(k, None)
                else:
                    sys.modules[k] = v
        SIM.stopped = True
        SIM.flush()
        if realtime and SIM.restart:
            SIM.emit({"k": "print", "text": "--- reset ---"})
            _rtime.sleep(0.2)
            continue
        if realtime:
            SIM.emit({"k": "end"})
        return SIM, target


def summary(sim, target, seconds):
    lines = [f"FIRMWARE {target.name}: {target.mcu} ({target.family}), {seconds:g} s simulated, "
             f"{len(sim.errors)} error(s)"]
    for e in sim.errors:
        lines.append(f"  [ERROR] {e['text']}" + (f" (main.py line {e['line']})" if e.get("line") else ""))
    for key, ts in sorted(sim.edges.items()):
        n = len(ts)
        hz = (n - 1) / 2 / (ts[-1] - ts[0]) if n > 2 and ts[-1] > ts[0] else 0
        what = ", ".join(d["label"] for d in target.devices if d.get("gpio") == key) or (target.gpio.get(key, (0, "-"))[1] or "unconnected")
        lines.append(f"  {key}: {n} edges" + (f", about {hz:.2g} Hz" if hz else "") + f", ends {sim.level.get(key, '-')} -> {what}")
    for key, (f, d) in sorted(sim.pwm.items()):
        what = ", ".join(dd["label"] for dd in target.devices if dd.get("gpio") == key) or "-"
        lines.append(f"  {key}: PWM {f:g} Hz, duty {d * 100:.1f} % -> {what}")
    for did, st in sorted(sim.dev_state.items()):
        if "bits" in st:
            lit = sum(bin(int(st["bits"][i:i + 2], 16)).count("1") for i in range(0, len(st["bits"]), 2))
            lines.append(f"  {did}: display {'on' if st.get('on') else 'off'}, {lit} pixels lit")
        else:
            lines.append(f"  {did}: {json.dumps(st)}")
    if sim.prints:
        lines.append(f"  printed {len(sim.prints)} line(s): " + " | ".join(sim.prints[:8])[:400])
    if not sim.edges and not sim.pwm and not sim.dev_state and not sim.errors:
        lines.append("  nothing happened on the pins")
    return "\n".join(lines)


TEMPLATE = '''# MicroPython for {board} ({mcu}). Runs in aipcb Studio's Lab and on the real board.
from machine import Pin
import time

led = Pin({pin}, Pin.OUT)   # {what}

while True:
    led.toggle()
    time.sleep_ms(500)
'''


def flash(path):
    """Copy main.py and the firmware/lib modules it imports to a MicroPython board on USB (mpremote, via uvx)."""
    import shutil
    import subprocess
    src = path.read_text(encoding="utf-8")
    mods = set(re.findall(r"^\s*(?:import|from)\s+([A-Za-z_]\w*)", src, re.M))
    libs = [LIB / f"{m}.py" for m in sorted(mods) if (LIB / f"{m}.py").exists()]
    libs += [path.parent / f"{m}.py" for m in sorted(mods) if (path.parent / f"{m}.py").exists()]
    uvx = shutil.which("uvx") or "uvx"
    cmd = [uvx, "mpremote", "connect", "auto"]
    for f in libs + [path]:
        cmd += ["cp", str(f), ":" + ("main.py" if f == path else f.name), "+"]
    cmd += ["reset"]
    names = ", ".join(f.name for f in libs) or "no libraries"
    print(f"FLASH: copying main.py ({names}) to the board with mpremote")
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=120)
    except (OSError, subprocess.TimeoutExpired) as e:
        print(f"FLASH failed: {e}")
        return 1
    out = (r.stdout + r.stderr).strip()
    if out:
        print(out[-1500:])
    if r.returncode != 0:
        if "no device found" in out.lower() or "failed to access" in out.lower():
            print("No MicroPython board found on USB. Flash MicroPython first (RP2040: hold BOOTSEL, plug in, copy the "
                  "UF2 from micropython.org), then try again.")
        return 1
    print("FLASH done: the board restarted with the new main.py")
    return 0


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    if len(argv) < 2 or argv[0] in ("-h", "--help"):
        print(__doc__)
        return 0
    board, cmd, rest = argv[0], argv[1], argv[2:]
    seconds = 5.0
    if "--seconds" in rest:
        i = rest.index("--seconds")
        seconds = float(rest[i + 1])
        del rest[i:i + 2]
    presses = []
    while "--press" in rest:  # --press SW1@1.5 or SW1@1.5:0.4 (held 0.4 s; default 0.2 s)
        i = rest.index("--press")
        m = re.fullmatch(r"([\w:]+)@([\d.]+)(?::([\d.]+))?", rest[i + 1])
        if not m:
            print("--press wants REF@seconds[:hold], e.g. --press SW1@1.5")
            return 1
        presses.append((m.group(1), float(m.group(2)), float(m.group(3) or 0.2)))
        del rest[i:i + 2]
    path = firmware_file(board, rest[0] if rest else None)
    if cmd == "pins":
        tg = Target(board, path.read_text(encoding="utf-8").splitlines() if path.exists() else [])
        if not tg.mcu:
            print(f"PINS {board}: no microcontroller on this board (simulate it as a circuit: tools/circuitsim.py)")
            return 1
        print(f"PINS {board}: {tg.mcu} ({tg.family}, MicroPython {'yes' if tg.family in ('rp2', 'esp32', 'stm32') else 'no'}), IO {tg.io_v:g} V")
        for r in tg.pin_table():
            if r["net"]:
                print(f"  {r['gpio']:<8} pad {r['pad']:<4} {r['net']:<14} {'; '.join(r['what'])}")
        others = [d["label"] for d in tg.devices if d["kind"] in ("i2c", "oled", "rst")]
        if others:
            print("  also: " + "; ".join(others))
        return 0
    if cmd == "new":
        tg = Target(board)
        if path.exists() and "--force" not in rest:
            print(f"{path} exists (use --force to overwrite)")
            return 1
        led = next((d for d in tg.devices if d["kind"] == "led"), None)
        key = led["gpio"] if led else next(iter(tg.gpio), "GPIO25")
        num = int(re.sub(r"\D", "", key)) if tg.family in ("rp2", "esp32") else f'"{key}"'
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(TEMPLATE.format(board=board, mcu=f"{tg.mcu} {tg.family}", pin=num,
                                        what=led["label"] if led else "no LED found: pick a pin"), encoding="utf-8")
        print(f"wrote {path}")
        return 0
    if not path.exists():
        print(f"No firmware: write {path} (or: uv run tools/firmware.py {board} new)")
        return 1
    if cmd == "run":
        execute(board, path, True)
        return 0
    if cmd == "flash":
        return flash(path)
    if cmd == "check":
        tg = Target(board)
        if tg.family not in ("rp2", "esp32", "stm32"):
            print(f"FIRMWARE {board}: {tg.mcu or 'no microcontroller'} can't run MicroPython here")
            return 1

        def watchdog():
            _rtime.sleep(20)
            print(f"FIRMWARE {board}: still running after 20 s of real time: a loop without sleep()? Stopped.")
            os._exit(1)

        threading.Thread(target=watchdog, daemon=True).start()
        sim, target = execute(board, path, False, seconds, presses)
        print(summary(sim, target, seconds))
        return 1 if sim.errors else 0
    print(__doc__)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
