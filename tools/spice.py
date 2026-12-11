"""SPICE simulation with the ngspice library that ships with KiCad (bin/ngspice.dll), through ctypes.

    uv run tools/spice.py --selftest      # divider, RC step and LC resonance against closed-form answers
    uv run tools/spice.py <file.cir>      # run a netlist and print the vectors' last values

    from spice import simulate
    vecs = simulate(["V1 in 0 5", "R1 in out 1k", "R2 out 0 1k", ".op"])   # {"v(out)": array([2.5]), ...}

Each call loads a new circuit into the same ngspice instance (ngspice keeps one per process). Vector names are
lower case: v(node), i(vsource), frequency, time, and v-sweep / sweep names for .dc.
"""

import ctypes
import math
import os
import sys
import threading
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import KICAD_BIN, KICAD_HOME  # noqa: E402

import numpy as np  # noqa: E402


class _VecInfo(ctypes.Structure):
    _fields_ = [("v_name", ctypes.c_char_p), ("v_type", ctypes.c_int), ("v_flags", ctypes.c_short),
                ("v_realdata", ctypes.POINTER(ctypes.c_double)), ("v_compdata", ctypes.POINTER(ctypes.c_double)),
                ("v_length", ctypes.c_int)]


_SendChar = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_void_p)
_SendStat = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_void_p)
_Exit = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_int, ctypes.c_bool, ctypes.c_bool, ctypes.c_int, ctypes.c_void_p)


class SpiceError(RuntimeError):
    pass


class _Ngspice:
    def __init__(self):
        dll = KICAD_BIN / "ngspice.dll"
        if not dll.exists():
            raise SpiceError(f"ngspice.dll not found in {KICAD_BIN} (it comes with KiCad 10)")
        os.add_dll_directory(str(KICAD_BIN))
        # ngspice reads its code models from SPICE_LIB_DIR; KiCad keeps them in lib/ngspice
        os.environ.setdefault("SPICE_LIB_DIR", str(KICAD_HOME / "share" / "ngspice"))
        self.lib = ctypes.CDLL(str(dll))
        self.out = []
        self._cb = (_SendChar(self._char), _SendStat(lambda *_: 0), _Exit(lambda *_: 0))
        self.lib.ngSpice_Init(self._cb[0], self._cb[1], self._cb[2], None, None, None, None)
        self.lib.ngSpice_Command.argtypes = [ctypes.c_char_p]
        self.lib.ngGet_Vec_Info.argtypes = [ctypes.c_char_p]
        self.lib.ngGet_Vec_Info.restype = ctypes.POINTER(_VecInfo)
        self.lib.ngSpice_CurPlot.restype = ctypes.c_char_p
        self.lib.ngSpice_AllVecs.argtypes = [ctypes.c_char_p]
        self.lib.ngSpice_AllVecs.restype = ctypes.POINTER(ctypes.c_char_p)
        self.lock = threading.Lock()

    def _char(self, text, _id, _user):
        self.out.append((text or b"").decode("utf-8", "replace"))
        return 0

    def cmd(self, c):
        self.lib.ngSpice_Command(c.encode())

    def run(self, lines):
        with self.lock:
            self.out = []
            self.cmd("destroy all")
            self.cmd("remcirc")
            deck = ["* aipcb"] + [ln for ln in lines if ln.strip()] + [".end"]
            arr = (ctypes.c_char_p * (len(deck) + 1))(*[ln.encode() for ln in deck], None)
            if self.lib.ngSpice_Circ(arr) != 0 or any("error" in o.lower() and "no error" not in o.lower()
                                                      for o in self.out if o.startswith("stderr")):
                raise SpiceError(self._errors() or "ngspice rejected the circuit")
            self.out = []
            self.cmd("run")
            plot = self.lib.ngSpice_CurPlot()
            names = []
            vp = self.lib.ngSpice_AllVecs(plot)
            i = 0
            while vp and vp[i]:
                names.append(vp[i].decode())
                i += 1
            if not names or plot in (b"const", None):
                raise SpiceError(self._errors() or "the simulation produced no data")
            vecs = {}
            for n in names:
                info = self.lib.ngGet_Vec_Info(f"{plot.decode()}.{n}".encode())
                if not info:
                    continue
                v = info.contents
                key = n.lower()
                if key.endswith("#branch"):
                    key = f"i({key[:-7]})"
                elif key not in ("time", "frequency") and "(" not in key and not key.endswith("-sweep"):
                    key = f"v({key})"
                if v.v_realdata:
                    vecs[key] = np.ctypeslib.as_array(v.v_realdata, shape=(v.v_length,)).copy()
                elif v.v_compdata:
                    raw = np.ctypeslib.as_array(v.v_compdata, shape=(v.v_length * 2,)).copy()
                    vecs[key] = raw[0::2] + 1j * raw[1::2]
            return vecs

    def _errors(self):
        bad = [o.split(" ", 1)[-1] for o in self.out if o.startswith("stderr") and o.strip() != "stderr"]
        return "; ".join(dict.fromkeys(b.strip() for b in bad if b.strip()))[:600]


_ENGINE = None


def simulate(lines):
    """Run a SPICE deck (element lines and one analysis card) and return {vector name: numpy array}."""
    global _ENGINE
    if _ENGINE is None:
        _ENGINE = _Ngspice()
    return _ENGINE.run(list(lines))


def crossing(t, y, level, rising=True, start=0.0):
    """First time after `start` at which y crosses `level` (linear interpolation), or None."""
    t, y = np.asarray(t), np.asarray(y)
    for k in range(1, len(t)):
        if t[k] < start:
            continue
        a, b = y[k - 1], y[k]
        if (rising and a < level <= b) or (not rising and a > level >= b):
            return float(t[k - 1] + (level - a) / (b - a) * (t[k] - t[k - 1]))
    return None


def selftest():
    ok = True

    def check(name, got, want, tol):
        nonlocal ok
        err = abs(got - want) / abs(want)
        good = err <= tol
        ok &= good
        print(f"  {'ok ' if good else 'BAD'} {name}: {got:.6g} (expected {want:.6g}, {err * 100:.2f} %)")

    print("SPICE selftest (ngspice from KiCad)")
    v = simulate(["V1 in 0 5", "R1 in out 1k", "R2 out 0 3k", ".op"])
    check("divider 5 V * 3k/4k", float(v["v(out)"][0]), 3.75, 1e-6)
    v = simulate(["V1 in 0 PULSE(0 1 0 1n 1n 1 2)", "R1 in out 1k", "C1 out 0 1n", ".tran 1n 5u"])
    t63 = crossing(v["time"], v["v(out)"], 1 - math.exp(-1))
    check("RC step reaches 63.2 % at tau = 1 us", t63 - 0.5e-9, 1e-6, 0.01)
    v = simulate(["V1 in 0 AC 1", "R1 in a 1", "L1 a b 1u", "C1 b 0 1n", ".ac dec 400 1meg 100meg"])
    f = v["frequency"].real
    i = np.abs(v["i(v1)"])
    check("series LC peaks at 1/(2 pi sqrt(LC))", float(f[np.argmax(i)]), 1 / (2 * math.pi * math.sqrt(1e-6 * 1e-9)), 0.01)
    v = simulate(["V1 in 0 0", "D1 in 0 DX", ".model DX D(IS=1e-14 N=1)", ".dc V1 0.5 0.8 0.01"])
    k = np.argmin(abs(v["v(in)"] - 0.7))
    want = 1e-14 * (math.exp(0.7 / (1.380649e-23 * 300.15 / 1.602176634e-19)) - 1)
    check("diode current at 0.7 V (Shockley)", float(-v["i(v1)"][k]), want, 0.03)
    print("SPICE selftest", "passed" if ok else "FAILED")
    return 0 if ok else 1


def main(argv):
    if not argv or argv[0] in ("-h", "--help"):
        print(__doc__)
        return 0
    if argv[0] == "--selftest":
        return selftest()
    vecs = simulate(Path(argv[0]).read_text(encoding="utf-8").splitlines())
    for n, a in vecs.items():
        print(f"{n}: {a[-1]}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
