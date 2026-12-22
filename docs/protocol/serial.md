# Serial panel protocols

Libre Panel's serial drivers follow the protocol implementations of
[turing-smart-screen-python](https://github.com/mathoudebine/turing-smart-screen-python)
(`library/lcd/lcd_comm_rev_*.py`, `lcd_comm_weact_*.py`, GPL-3.0), which
were worked out on the hardware. Owners have run Libre Panel on the Turing
3.5" (rev. A), the Turing 8.8" V0.x (rev. C) and the WeAct 0.96"; the others
are listed as "unverified" in [HARDWARE.md](../HARDWARE.md).
`libre-panel doctor` and a report are what changes that.

All of them run at 115200 baud with RTS/CTS flow control and show up as a
serial port. Libre Panel finds the port by USB id and serial number
(`device.port` names it if that is not enough). Each driver sends only
display commands: no reset, no firmware, nothing the panel stores. The
drivers in `rust/devices/src/` (`serial_panel.rs`, `turing_rev_c.rs`) hold the
byte-level details; `tests/test_rust_serial_drivers.py` holds them to the
bytes the drivers of the Python app sent, on ports the test scripts.

| Family | Panels | USB id (serial number) | Bitmaps | Brightness | Never sent |
|---|---|---|---|---|---|
| rev. A (`RevA`) | Turing 3.5", UsbPCMonitor 3.5"/5"/7" | 1a86:5722 (`USB35INCHIPS…`) | 6-byte command, box packed 10 bits per number; RGB565 little endian | 110: 0 brightest – 255 darkest; 108/109 screen off/on | 101 reset, 102 clear, 103 |
| rev. B (`RevB`) | XuanFang 3.5", flagship | 1a86:5722 (`2017-2-25`) | 10-byte packets framed by the command; box 16-bit big endian; RGB565 big endian; 50 ms pause after each | 0–255, or only on/off (HELLO says which) | 0xCD backplate LED |
| rev. C (`RevC`) | Turing 2.1", 5", 8", 8.8" (V0.x) | asleep 1a86:ca21 (`CT21INCH`, `USB7INCH`, `CT88INCH`); awake 0525:a4a7, 1d6b:0121/0106 (`20080411`), the 8" 1d6b:a080 (none) | 250-byte blocks; whole frames BGRA, boxes row by row at framebuffer offsets (BGR or BGRA by size and ROM) | 0–255 | RESTART, TURNOFF/TURNON, OPTIONS |
| rev. D (`RevD`) | Kipye Qiye 3.5" | 454d:4e41 | box x0, x1, y0, y1 big endian; RGB565 big endian in 64-byte packets (0x50 + 63) | 0–500, sent twice | fill colour, mirrored / upside-down modes |
| WeAct (`WeAct`) | Display FS V1 3.5", 0.96" | 1a86:fe0c (`AB…` 3.5", `AD…` 0.96") | commands end with 0x0A; box 16-bit little endian; RGB565 little endian | 0–255 with a fade time | fill, sensor reports, release |

## Where Libre Panel differs from the reference

- **Rev. A, screen off.** The reference turns the screen off (108) each
  time it quits; Libre Panel only with `[device] dark_on_quit` on, after the
  darkest brightness, and else leaves the last picture. Like the reference
  it sends 109 (screen on) each time it connects, so a screen turned off
  lights up again; one whose USB port stays powered while the PC is off
  stays dark until then.
- **Rev. C, OPTIONS.** The reference sends it to set the orientation; it
  also stores the panel's start mode and sleep interval, which the owner
  may have set in the vendor app. Rev. C turns frames in software, so
  Libre Panel leaves it out. If a rev. C panel stays dark without it,
  please report it.
- **Rev. C 8".** The Nox Hummer case's 8" (1280×800, issue 76 on GitHub) is
  not in the reference. Libre Panel drives it as Hummer, its maker's program,
  does in its owner's USB captures: it is awake as 1d6b:a080 without a serial
  number and says `chs_8inch`, which settles its size; after STOP_MEDIA come
  `81 … 02` (what it sets is not known) and the brightness at 255. Hummer then
  sends OPTIONS `FF 00 00 01 00` at each start; Libre Panel leaves it out, as
  for the family's others: it stores the panel's settings, and what a panel
  stores is tried on a panel first (RELEASING.md). A whole frame has the brightness after START_DISPLAY_BITMAP,
  DISPLAY_BITMAP `C8 EF 69 00 3E 80` (the pixels' size, nothing after it) and
  goes twice; its framebuffer is 800 pixels a row (portrait), a landscape frame
  in it a quarter turn anticlockwise; a box's row of one pixel has 0x80 on its
  offset and no width. Hummer's own boxes are no rectangles: each holds only the
  pixels that changed, as runs of any width, several in one row (up to 1,652 in the
  captures), each written like such a row; where nothing changed, it sends a box of
  `80 00 00 00 00 00`. Hummer's once-a-second opening of 1a86:ca21 (no data)
  is left out.
- **Rev. C 8.8" in portrait.** For a box (not a whole frame) the reference
  computes the column from the panel's height, which leaves the 480 px wide
  framebuffer. Libre Panel puts the box where the whole frame's half turn
  puts the same pixels; the test suite checks that boxes and whole frames
  agree for every size and orientation.
- **Rev. C awake ids** are the generic Linux USB gadget ids. With
  `model = "auto"` a port with them counts only with the panels' serial
  number, so other gadgets (a Raspberry Pi in gadget mode) are left alone.
  Windows may not tell that number: *Settings → Panel* then names the port
  as a possible Turing panel with its sizes to choose from, and the doctor
  asks which panel it is; nothing is sent to it before.
- **Partial updates.** Libre Panel sends only the box that changed; the
  reference does the same for its widgets.
- **Rev. C box numbers.** UPDATE_BITMAP carries the box's number. The panel
  counts the boxes from 0 after each whole frame and leaves out a box of
  another number; it then answers `needReSend:1` to every box until a whole
  frame comes (f4ww4z found it for the reference, its pull request 1149, on
  a 2.1"). The reference counts on across whole frames, which it sends only
  at its start; Libre Panel sends one at each switch of screens, and starts
  counting from 0 again after each (issue 90 on GitHub: counted on, a 5"
  got only whole frames after a switch, a frame or two a second).
- **Rev. C sizes.** The HELLO answer does not tell the size reliably (a 2.1"
  says 5inch). Libre Panel takes it from the config, from the serial number
  of the sleeping panel, or from the size of the first frame.

## The Hongtai family and the MAJESTY

The Hongtai / Jungle Leopard screens and the MAJESTY 9.16" are serial panels
of another kind: 2 000 000 baud without flow control, whole JPEG pictures in
frames of their own (55 AA, the length, the command, its data, the sum). Their
driver, `rust/devices/src/hongtai.rs`, holds the byte-level details in its
notes (from InfoPanel's JL-PROTOCOL.md, and from the MAJESTY's and the 9.16"
V2's owners); `tests/test_rust_devices.py` holds the family to the bytes the
Python app's driver sent, and the MAJESTY to what its owner found on the
panel.

- **Which panel it is.** The USB ids name it: `33c3:7788` the family,
  `33c3:7792` the MAJESTY (on firmware 5 the 9.16" V2). Its answer to 06 can
  settle more: a panel on the family's ids that calls itself as the MAJESTY
  does (`D215-` first, issue #89) is the MAJESTY from that answer on, by its
  firmware as the MAJESTY is, and its model is the MAJESTY 9.16" where none is
  chosen. What goes before that answer is the family's opening,
  FF D9 FF D9 00 00 00 00 in one write: the same bytes as the MAJESTY's, which
  come in two. A panel on the family's ids that calls itself otherwise is
  driven as the family, as before.
- **Never sent:** 01 (restart), 0C (firmware update), 14, 15 (but the
  MAJESTY's setting up), 20 (the region), 23 (the serial number), 25 (the
  pump's motor), 26 (but the V2's setting up).
