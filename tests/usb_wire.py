"""USB transfers as Wireshark's captures have them, for the tests of the reader of captures
(rust/usbtrace, whose own tests have more of it): what went to a panel and came from it, put
into a pcapng of USBPcap's (Windows) or a pcap of usbmon's (Linux)."""

from __future__ import annotations

import struct
from collections.abc import Callable
from dataclasses import dataclass, field

from PIL import Image

INTERRUPT, CONTROL, BULK = 1, 2, 3
# An interface: its class, and each endpoint's address, kind and packet size.
Interface = tuple[tuple[int, int, int], list[tuple[int, int, int]]]


@dataclass
class Bus:
    """What went over a bus: (microseconds, address, endpoint, kind, setup, data)."""

    now: int = 0
    transfers: list[tuple[int, int, int, int, bytes, bytes]] = field(default_factory=list)

    def put(self, address: int, endpoint: int, data: bytes, kind: int = BULK,
            setup: bytes = b"") -> None:  # fmt: skip
        self.now += 100 + len(data) // 40
        self.transfers.append((self.now, address, endpoint, kind, setup, bytes(data)))

    def pause(self, ms: float) -> None:
        self.now += int(ms * 1000)

    def plug(self, address: int, ids: tuple[int, int], name: str, serial: str,
             interfaces: list[Interface]) -> None:  # fmt: skip
        """A device plugged in: its descriptors asked, and what it says."""
        device = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x200, 0, 0, 0, 64, *ids, 0x100, 1, 2, 3, 1)
        config = bytearray((9, 2, 0, 0, len(interfaces), 1, 0, 0x80, 50))
        for number, (kind, endpoints) in enumerate(interfaces):
            config += bytes((9, 4, number, 0, len(endpoints), *kind, 0))
            for endpoint, transfer, size in endpoints:
                config += struct.pack("<BBBBHB", 7, 5, endpoint, transfer, size, 1)
        config[2:4] = struct.pack("<H", len(config))
        said = [(0x100, device), (0x200, bytes(config))]
        for n, text in ((1, "Maker"), (2, name), (3, serial)):
            wide = text.encode("utf-16-le")
            said.append((0x300 | n, bytes((len(wide) + 2, 3)) + wide))
        for value, data in said:
            self.put(address, 0x80, data, CONTROL, struct.pack("<BBHHH", 0x80, 6, value, 0, 255))

    def usbpcap(self) -> bytes:
        """As Wireshark saves it with USBPcap."""

        def block(kind: int, body: bytes) -> bytes:
            body += bytes(-len(body) % 4)
            length = struct.pack("<I", len(body) + 12)
            return struct.pack("<I", kind) + length + body + length

        out = [block(0x0A0D0D0A, struct.pack("<IHHq", 0x1A2B3C4D, 1, 0, -1)),
               block(1, struct.pack("<HHI", 249, 0, 1 << 24))]  # fmt: skip
        for n, (at, address, endpoint, kind, setup, data) in enumerate(self.transfers):
            comes_in = endpoint >= 0x80
            if kind == CONTROL:
                packets = ([(0, 0, setup), (1, 3, data)] if comes_in
                           else [(0, 0, setup + data), (1, 3, b"")])  # fmt: skip
            else:
                packets = [(0, None, b"" if comes_in else data),
                           (1, None, data if comes_in else b"")]  # fmt: skip
            for done, stage, held in packets:
                head = struct.pack("<HQIHBHHBBI", 27 if stage is None else 28, n % 97, 0, 9, done,
                                   1, address, endpoint, kind, len(held))  # fmt: skip
                packet = head + (b"" if stage is None else bytes((stage,))) + held
                body = struct.pack("<IIIII", 0, at >> 32, at & 0xFFFFFFFF, len(packet), len(packet))
                out.append(block(6, body + packet))
        return b"".join(out)

    def usbmon(self) -> bytes:
        """As tcpdump saves it with usbmon."""
        out = [struct.pack("<IHHiIII", 0xA1B2C3D4, 2, 4, 0, 0, 1 << 18, 220)]
        for n, (at, address, endpoint, kind, setup, data) in enumerate(self.transfers):
            comes_in = endpoint >= 0x80
            for submitted in (True, False):
                held = data if submitted != comes_in else b""
                packet = struct.pack(
                    "<QBBBBHBBqiiII8s16x", n % 97, ord("S" if submitted else "C"), kind, endpoint,
                    address, 1, 0 if submitted and setup else ord("-"), 0 if held else ord("<"),
                    at // 1000000, at % 1000000, -115 if submitted else 0, len(data), len(held),
                    setup if submitted else b"")  # fmt: skip
                packet += held
                times = (at // 1000000, at % 1000000)
                out.append(struct.pack("<IIII", *times, len(packet), len(packet)) + packet)
        return b"".join(out)


def type_keys(bus: Bus, address: int, text: str) -> None:
    """``text`` typed on a keyboard: a report of eight bytes for each key, and for none."""
    keys = [(0, 0)]
    for char in text:
        code = 4 + ord(char.lower()) - ord("a") if char.isalpha() else 30 + "1234567890".find(char)
        keys += [(2 if char.isupper() else 0, code), (0, 0)]
    for held, code in keys:
        bus.put(address, 0x81, bytes((held, 0, code, 0, 0, 0, 0, 0)), INTERRUPT)
        bus.pause(4)


# -- two panels spoken to, as docs/protocol says it -----------------------------------------------


def thermaltake_panel(bus: Bus, address: int, pictures: list[bytes],
                      between: Callable[[], None] = lambda: None) -> None:  # fmt: skip
    """Thermaltake's LCD plugged in, opened and shown ``pictures`` (JPEGs), as
    docs/protocol/thermaltake.md has it; ``between``: what else happens after each of them."""
    bus.plug(address, (0x264A, 0x2347), "TT LCD", "TT-7Q55-A1",
             [((3, 0, 0), [(0x01, 3, 1024), (0x81, 3, 1024)])])  # fmt: skip
    asked = [("conn", ""), ("realtimeDisplay", '{"enable":true}')]
    for number, (name, body) in enumerate(asked):
        lines = [f"POST {name} 1", f"SeqNumber={100 + number}", "Date=1792000000000"]
        if body:
            lines += ["ContentType=json", f"ContentLength={len(body)}"]
        text = ("\r\n".join(lines) + "\r\n\r\n" + body).encode()
        length = len(text) + 5
        framed = bytes((0x5A, 0, length)) + text + bytes(((length + sum(text)) & 255, 0x5A, 0))
        bus.put(address, 0x01, framed.ljust(1024, b"\0"), INTERRUPT)
        bus.put(address, 0x81, b"HTTP/1.1 200 OK".ljust(1024, b"\0"), INTERRUPT)
    for jpeg in pictures:
        pieces = [jpeg[at : at + 1000] for at in range(0, len(jpeg), 1000)]
        for number, piece in enumerate(pieces):
            head = b"\x5c\x03\xfd\x00" + struct.pack(">HHB", len(pieces), number, 1)
            bus.put(address, 0x01, (head.ljust(24, b"\0") + piece).ljust(1024, b"\0"), INTERRUPT)
        between()
        bus.pause(40)


def turing_panel(bus: Bus, address: int, pictures: list[Image.Image]) -> None:
    """A Turing 3.5" (serial, revision A) shown ``pictures``, as docs/protocol/serial.md has
    it: its pictures are bare pixels."""
    bus.plug(address, (0x1A86, 0x5722), "UsbMonitor", "USB35INCHIPSV2",
             [((2, 2, 1), [(0x81, 3, 16)]),
              ((10, 0, 0), [(0x02, 2, 64), (0x82, 2, 64)])])  # fmt: skip

    def command(number: int, x: int = 0, y: int = 0, right: int = 0, low: int = 0) -> bytes:
        return bytes((x >> 2, (x & 3) << 6 | y >> 4, (y & 15) << 4 | right >> 6,
                      (right & 63) << 2 | low >> 8, low & 255, number))  # fmt: skip

    bus.put(address, 0x02, bytes((69,)) * 6)
    bus.put(address, 0x82, bytes((1,)) * 6)
    for picture in pictures:
        width, height = picture.size
        bus.put(address, 0x02, command(197, 0, 0, width - 1, height - 1))
        colours = struct.iter_unpack("3B", picture.tobytes())
        wide = [(r >> 3) << 11 | (g >> 2) << 5 | b >> 3 for r, g, b in colours]
        pixels = struct.pack(f"<{len(wide)}H", *wide)
        for at in range(0, len(pixels), 4096):
            bus.put(address, 0x02, pixels[at : at + 4096])
        bus.pause(40)
