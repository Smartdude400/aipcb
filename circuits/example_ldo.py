"""Example board: 5 V in on a 2-pin header -> AMS1117-3.3 LDO -> 3.3 V, with a power LED.

Pipeline smoke test. LCSC numbers are typical JLCPCB basic parts; verify stock before ordering.
"""

from skidl import POWER, Net, Part

BOARD = {"width": 30, "height": 20}  # mm

# mm from board top-left: [x, y, rotation_deg, side]
PLACEMENT = {
    "J1": [4, 8.73, 0],
    "C1": [9, 14, 90],
    "U1": [15, 9, 0],
    "C2": [21, 14, 90],
    "R1": [23, 5, 0],
    "D1": [26.5, 5, 180],
}

# Nets
vin = Net("+5V")
v33 = Net("+3V3")
gnd = Net("GND")
vin.drive = POWER  # driven from the external supply
gnd.drive = POWER
led_a = Net("LED_A")

# Parts
j1 = Part("Connector_Generic", "Conn_01x02", value="5V IN",
          footprint="Connector_PinHeader_2.54mm:PinHeader_1x02_P2.54mm_Vertical")
u1 = Part("Regulator_Linear", "AMS1117-3.3", footprint="Package_TO_SOT_SMD:SOT-223-3_TabPin2", lcsc="C6186")
c_in = Part("Device", "C", value="10uF", footprint="Capacitor_SMD:C_0805_2012Metric", lcsc="C15850")
c_out = Part("Device", "C", value="10uF", footprint="Capacitor_SMD:C_0805_2012Metric", lcsc="C15850")
r_led = Part("Device", "R", value="1k", footprint="Resistor_SMD:R_0402_1005Metric", lcsc="C11702")
d1 = Part("Device", "LED", value="RED", footprint="LED_SMD:LED_0603_1608Metric", lcsc="C2286")

# Connections
vin += j1[1], u1["VI"], c_in[1]
gnd += j1[2], u1["GND"], c_in[2], c_out[2], d1["K"]
v33 += u1["VO"], c_out[1], r_led[1]
led_a += r_led[2], d1["A"]
