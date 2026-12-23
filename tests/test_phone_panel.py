"""A phone or tablet as a panel in the whole app, while none is there: the
panel waits, quietly, and the app answers every question about it as about any other. (What a
phone is told and draws: rust/app/src/phone_tests.rs, rust/phone/tests.)"""

from __future__ import annotations

import json
import os
import signal
import subprocess
import tomllib
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import Any

import pytest
from test_rust_app import DATA, _asked, _libraries, _program
from test_rust_server import WITH, _get, _waited

CONFIG = """theme = "lumen"
fps = 10
language = "en"
[device]
driver = "browser"
phone = "first-Phone_1"
[sensors]
providers = []
[[panels]]
theme = "libre-default"
driver = "browser"
phone = "second"
[[panels]]
theme = "libre-default"
driver = "virtual"
output = "beside.png"
"""


@pytest.fixture
def app(tmp_path: Path) -> Iterator[tuple[Path, Callable[..., tuple[int, Any]]]]:
    """The app running with these panels: its settings folder, and what asks it."""
    (tmp_path / "config.toml").write_text(CONFIG, encoding="utf-8")
    env = {**os.environ, "LIBRE_PANEL_HOME": str(tmp_path), "LIBRE_PANEL_DATA": str(DATA),
           **_libraries()}  # fmt: skip
    with subprocess.Popen([str(_program()), "start", "--port", "0", "--no-browser"], env=env,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          encoding="utf-8") as program:  # fmt: skip
        try:
            assert program.stdout is not None
            address = program.stdout.readline().split(" running at ")[1].split()[0]
            port, token = int(address.split(":")[2].split("/")[0]), address.split("#token=")[1]

            def ask(path: str, payload: Any = None) -> tuple[int, Any]:
                if payload is None:
                    request = _get(path, WITH)
                else:
                    body = json.dumps(payload)
                    request = _get(path, WITH, f"Content-Length: {len(body)}", method="POST",
                                   body=body)  # fmt: skip
                request = request.replace("{host}", f"localhost:{port}").replace("{token}", token)
                status, headers, body = _asked(port, request.encode())
                told = json.loads(body) if "json" in headers.get("Content-Type", "") else body
                return int(status.split()[1]), told

            yield tmp_path, ask
        finally:
            program.send_signal(signal.SIGTERM if os.name == "nt" else signal.SIGINT)
            program.wait(timeout=30)


def test_a_phone_that_is_not_there_is_waited_for_and_every_page_answers(app: Any) -> None:
    home, ask = app
    waits = "the phone is not connected: open Libre Panel's page on it"

    def panels() -> dict[str, Any] | None:
        told: dict[str, Any] = ask("/api/app")[1]["panel"]
        states = [told["state"], *(panel["state"] for panel in told["more"])]
        return told if states == ["waiting", "waiting", "showing"] else None

    # (the panel beside them runs all the same: it does not wait for a phone)
    told = _waited(panels, 30)
    assert told, ask("/api/app")[1]["panel"]
    assert told["detail"] == waits and told["more"][0]["detail"] == waits

    # every page that asks about the panel
    for path in ("/api/settings", "/api/panel", "/api/devices", "/api/mirror", "/api/player",
                 "/api/start-screen", "/api/clip", "/api/system", "/api/pages", "/api/themes",
                 "/api/doctor", "/api/specs"):  # fmt: skip
        status, answer = ask(path)
        assert status == 200, (path, status, answer)
    settings = ask("/api/settings")[1]
    values = settings["config"]
    assert values["device"]["driver"] == "browser"
    assert values["device"]["phone"] == "first-Phone_1"
    # as bright as the phone itself is set, unless it is asked for
    assert values["device"]["brightness"] == 100
    beside = values["panels"][0]
    assert (beside["phone"], beside["brightness"], beside["follow_brightness"]) == (
        "second", 100, False)  # fmt: skip
    assert values["panels"][1]["follow_brightness"] is True
    # it has no video mode, no port and no start screen, and nothing is looked for on the bus
    panel = ask("/api/panel")[1]
    assert panel["model"] is None and panel["found"] is None and panel["maybe"] == [], panel
    assert (panel["video"]["usb"], panel["video"]["on"], panel["video"]["gaps"]) == (
        False, False, [])  # fmt: skip
    assert [more["usb"] for more in panel["more_video"]] == [False, True], panel["more_video"]
    assert ask("/api/start-screen")[1]["model"] is None
    status, answer = ask("/api/start-screen", {"action": "write", "panel": 0, "logo": {}})
    assert status == 400, answer
    # the Player and a monitor can be shown on them
    for path in ("/api/player", "/api/mirror"):
        assert [each["number"] for each in ask(path)[1]["panels"]] == [1, 2, 3]

    # what is saved is written as it is, and an id that is none is not
    status, answer = ask("/api/settings", {"set": {"device.brightness": 70}})
    assert status == 200, answer
    text = (home / "config.toml").read_text(encoding="utf-8")
    assert "brightness = 70" in text and 'phone = "first-Phone_1"' in text
    status, answer = ask("/api/settings", {"set": {"device.phone": "../../secret"}})
    assert status == 400, answer
    assert (home / "config.toml").read_text(encoding="utf-8") == text
    # an edit under "More panels" sends the whole list: the phones stay in it
    more = values["panels"]
    more[0]["theme"] = "almanac"
    status, answer = ask("/api/settings", {"set": {"panels": more}})
    assert status == 200, answer
    kept = tomllib.loads((home / "config.toml").read_text(encoding="utf-8"))
    assert kept["panels"][0] == {"theme": "almanac", "driver": "browser", "phone": "second"}
    assert kept["device"]["phone"] == "first-Phone_1"

    # quietly: not a word in the log each time it is looked for
    log = "".join(path.read_text(encoding="utf-8") for path in home.glob("**/*.log"))
    assert "not connected" not in log, log
