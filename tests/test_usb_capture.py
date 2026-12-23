"""The reader of USB captures (rust/usbtrace) where the drivers themselves speak: what
Libre Panel's engine sends a TURZX panel, and what the app's driver of Thermaltake's LCD sends
its, put into captures as Wireshark saves them and read by ``libre-panel usb-capture``. (The
crate's own tests hold every protocol, traffic changed on purpose, and any bytes at all.)"""

from __future__ import annotations

import base64
import re
from pathlib import Path

import pytest
from PIL import Image
from rust_check import image, run
from test_rust_app import VIDEO, Rig, _run, draws
from usb_wire import INTERRUPT, Bus, type_keys

FORM = "https://github.com/syntensa/libre-panel/issues/new?template=panel_support.yml"
KEYBOARD, PANEL = 9, 5


def body(report: str) -> str:
    """The report without its head, which counts the whole file's packets."""
    return report[report.index("\n**") :]


def read(home: Path, bus: Bus) -> str:
    """The bus as both systems capture it, read: one text."""
    reports = []
    for name, data in (("windows.pcapng", bus.usbpcap()), ("linux.pcap", bus.usbmon())):
        file = home / name
        file.write_bytes(data)
        done = _run(home, "usb-capture", str(file))
        assert done.returncode == 0, done.stderr
        # (the report alone on stdout, so that it can go into a file; where it goes, beside it)
        assert done.stdout.startswith("### A USB capture") and FORM in done.stderr
        # not the file's name, nor the folder it is in
        assert name not in done.stdout and str(home) not in done.stdout
        reports.append(done.stdout)
    assert body(reports[0]) == body(reports[1])
    return reports[0]


def thermaltake() -> Bus:
    """Thermaltake's LCD opened by its driver and shown three pictures, a keyboard beside it on
    which a password is typed."""
    ok = base64.b64encode(b"HTTP/1.1 200 OK").decode()
    frames = [Image.linear_gradient("L").resize((1480, 720)).convert("RGB")]
    frames.append(frames[0].transpose(Image.Transpose.ROTATE_180))
    frames.append(Image.blend(*frames, 0.3))
    steps = [{"show": image(frame), "region": None} for frame in frames]
    [got] = run([{"op": "usb_session", "driver": "thermaltake", "model": None, "product": "LCD",
                  "interfaces": [{"number": 0, "class": 3,
                                  "endpoints": [[0x01, 1024, True], [0x81, 1024, True]]}],
                  "answers": [None, ok, ok, ok], "options": {}, "steps": steps}],
                checked=False)  # fmt: skip
    if got["error"]:
        pytest.skip(f"no JPEGs here: {got['error']}")
    bus = Bus()
    bus.plug(PANEL, (0x264A, 0x2347), "TT LCD", "TT-7Q55-A1",
             [((3, 0, 0), [(0x01, 3, 1024), (0x81, 3, 1024)])])  # fmt: skip
    bus.plug(KEYBOARD, (0x046D, 0xC31C), "USB Keyboard", "KB-7", [((3, 1, 1), [(0x81, 3, 8)])])
    answers = [ok, ok, ok]
    for event in got["events"]:
        if event[0] == "write":
            data = base64.b64decode(event[2])
            if data[:4] == b"\x5c\x03\xfd\x00" and data[6:8] == b"\0\0":
                type_keys(bus, KEYBOARD, "hunter")
                bus.pause(30)
            bus.put(PANEL, event[1], data, INTERRUPT)
            if data[0] == 0x5A:
                answer = base64.b64decode(answers.pop())
                bus.put(PANEL, 0x81, answer.ljust(1024, b"\0"), INTERRUPT)
    return bus


@draws
def test_what_the_engine_sends_a_turzx_panel_is_read_back(tmp_path: Path) -> None:
    rig = Rig(tmp_path)
    bus = Bus()
    bus.plug(PANEL, (0x1CBE, 0x0092), "TURZX", "SN-44-81",
             [((255, 0, 0), [(0x01, 2, 512), (0x81, 2, 512)])])  # fmt: skip
    fake_write, fake_read = rig.fake.write, rig.fake.read

    def write(data: bytes, timeout: int) -> None:
        fake_write(data, timeout)
        bus.put(PANEL, 0x01, data)

    def answered(length: int, timeout: int) -> bytes:
        answer = fake_read(length, timeout)
        bus.put(PANEL, 0x81, answer)
        return answer

    rig.fake.write, rig.fake.read = write, answered
    try:
        rig.config(VIDEO)
        done = rig.run("run", "--demo", "--frames", "30")
        assert done.returncode == 0, done.stderr
        assert rig.sock.errors == []
    finally:
        rig.close()
    report = read(tmp_path, bus)
    assert "**This speaks the TURZX USB protocol (Turing V1.x hardware).**" in report, report
    model = 'Turing 9.2" (`turing-9.2-usb`)'
    assert f"| Model | {model}, by its USB ids and its pictures' size |" in report
    # its video, as the engine encodes it, one slice a picture, and the last picture as a PNG
    assert re.search(r"H\.264 \(high\), 480 x 1920: \d+ of .* 1 slice a picture", report), report
    assert "PNG (RGBA), 480 x 1920: 2 of" in report
    assert "71 of 102 (69 %)" in report and "the panel calls itself turzx_00" in report
    assert "Nothing: every command, every header" in report, report
    assert "SN-44-81" not in report


def test_the_app_s_driver_of_a_hid_screen_is_read_back_and_no_key_is_told(tmp_path: Path) -> None:
    report = read(tmp_path, thermaltake())
    assert "**This speaks Thermaltake's LCD protocol (HID, JPEG pictures).**" in report, report
    assert "1480 x 720: 3 of" in report and "Nothing: every command" in report, report
    assert "left out and not read: a keyboard." in report
    for private in ("TT-7Q55-A1", "KB-7", "USB Keyboard", "046d", "hunter"):
        assert private not in report, report


def test_a_file_that_is_no_capture_is_refused_in_the_person_s_language(tmp_path: Path) -> None:
    text = tmp_path / "notes.txt"
    text.write_text("ffff8801 S Bo:1:005:2 -115 6 = 45454545\n", encoding="utf-8")
    refused = _run(tmp_path, "usb-capture", str(text), LANG="C", LC_ALL="C", LANGUAGE="")
    assert refused.returncode != 0 and refused.stdout == ""
    assert "This is text, not a capture" in refused.stderr
    (tmp_path / "config.toml").write_text('language = "de"\n', encoding="utf-8")
    assert "Das ist Text, kein Mitschnitt" in _run(tmp_path, "usb-capture", str(text)).stderr
    for asked in ((), ("--all",), ("a", "b"), (str(tmp_path / "gone.pcapng"),)):
        done = _run(tmp_path, "usb-capture", *asked)
        assert done.returncode != 0 and done.stdout == "" and done.stderr, asked
