# SSD1306 OLED driver for MicroPython (I2C), written for aipcb. Same API as the usual ssd1306 module:
#   from machine import Pin, I2C
#   import ssd1306
#   oled = ssd1306.SSD1306_I2C(128, 64, I2C(0, scl=Pin(21), sda=Pin(20)))
#   oled.text("Hello", 0, 0); oled.show()
# Copy this file to the board next to main.py (Studio's Flash button does).
import framebuf
from micropython import const

_INIT = (
    0xAE,              # display off
    0x20, 0x00,        # horizontal addressing
    0x40,              # start line 0
    0xA1,              # column 127 is SEG0
    0xA8, 0x3F,        # multiplex (height - 1), set below
    0xC8,              # scan from COM[N-1]
    0xD3, 0x00,        # no display offset
    0xDA, 0x12,        # COM pins (0x02 for 32-row panels), set below
    0xD5, 0x80,        # clock
    0xD9, 0xF1,        # pre-charge
    0xDB, 0x30,        # VCOMH
    0x81, 0xFF,        # contrast
    0xA4,              # show RAM
    0xA6,              # not inverted
    0x8D, 0x14,        # charge pump on
    0xAF,              # display on
)
_ON = const(0xAF)
_OFF = const(0xAE)


class SSD1306(framebuf.FrameBuffer):
    def __init__(self, width, height):
        self.width = width
        self.height = height
        self.pages = height // 8
        self.buffer = bytearray(self.pages * width)
        super().__init__(self.buffer, width, height, framebuf.MONO_VLSB)
        self.init_display()

    def init_display(self):
        for c in _INIT:
            if c == 0x3F:
                c = self.height - 1
            elif c == 0x12:
                c = 0x12 if self.height == 64 else 0x02
            self.write_cmd(c)
        self.fill(0)
        self.show()

    def poweroff(self):
        self.write_cmd(_OFF)

    def poweron(self):
        self.write_cmd(_ON)

    def contrast(self, value):
        self.write_cmd(0x81)
        self.write_cmd(value)

    def invert(self, on):
        self.write_cmd(0xA7 if on else 0xA6)

    def rotate(self, flip):
        self.write_cmd(0xC0 if flip else 0xC8)
        self.write_cmd(0xA0 if flip else 0xA1)

    def show(self):
        for c in (0x21, 0, self.width - 1, 0x22, 0, self.pages - 1):
            self.write_cmd(c)
        self.write_data(self.buffer)


class SSD1306_I2C(SSD1306):
    def __init__(self, width, height, i2c, addr=0x3C, external_vcc=False):
        self.i2c = i2c
        self.addr = addr
        self.cmd = bytearray(2)
        super().__init__(width, height)

    def write_cmd(self, c):
        self.cmd[0] = 0x80
        self.cmd[1] = c
        self.i2c.writeto(self.addr, self.cmd)

    def write_data(self, buf):
        self.i2c.writevto(self.addr, (b"\x40", buf))
