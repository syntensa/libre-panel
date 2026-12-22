"""The service `mqtt` in the whole program (rust/services/src/mqtt.rs, which has its own tests
of the messages): this PC's readings to a broker, here one of the test's own, as the app runs,
sleeps, wakes and quits, and as its Settings switch the service and keep its password."""

from __future__ import annotations

import contextlib
import json
import os
import signal
import socket
import subprocess
import threading
import time
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import Any

from test_rust_app import _asked, _libraries, _program, _run
from test_rust_server import WITH, _get, _post

from libre_panel.datadir import DATA

DEMO = 'theme = "red"\nfps = 2\n[device]\ndriver = "virtual"\noutput = "panel.png"\n'
# (a theme without a letter: what draws letters is not everywhere the tests run)
RED = {"format": "libre-panel-theme/1", "name": "Red",
       "display": {"model": "turing-5", "orientation": "landscape", "width": 800, "height": 480},
       "palette": {"bg": "#DC1E1E"}, "font": "builtin:Barlow-Medium",
       "background": {"color": "@bg", "image": None}, "refresh_ms": 1000,
       "widgets": []}  # fmt: skip


def settings(home: Path, config: str) -> None:
    """config.toml of ``home``, and the theme it names."""
    folder = home / "themes" / "red"
    folder.mkdir(parents=True)
    (folder / "theme.json").write_text(json.dumps(RED), encoding="utf-8")
    (home / "config.toml").write_text(config, encoding="utf-8")


class Broker:
    """What it heard: each client's CONNECT, the messages (topic, payload, whether they are to
    be kept), the topics asked for and the goodbyes, in turn; and the messages it holds."""

    def __init__(self) -> None:
        self.heard: list[tuple[Any, ...]] = []
        self.held: dict[str, str] = {}
        self.listener = socket.create_server(("127.0.0.1", 0))
        self.port = self.listener.getsockname()[1]
        threading.Thread(target=self._serve, daemon=True).start()

    def _serve(self) -> None:
        with contextlib.suppress(OSError):  # (the test is over: the listener is closed)
            while True:
                client, _ = self.listener.accept()
                with client, contextlib.suppress(OSError, EOFError):
                    self._talk(client, client.makefile("rb"))

    def _talk(self, client: socket.socket, stream: Any) -> None:
        def exactly(count: int) -> bytes:
            data = stream.read(count)
            if len(data) < count:
                raise EOFError
            return data

        while True:
            first, size, shift = exactly(1)[0], 0, 0
            while True:
                byte = exactly(1)[0]
                size |= (byte & 0x7F) << shift
                shift += 7
                if not byte & 0x80:
                    break
            body = exactly(size)
            texts, at = [], 10 if first == 0x10 else 0
            while first == 0x10 and at < len(body):
                end = at + 2 + int.from_bytes(body[at : at + 2], "big")
                texts.append(body[at + 2 : end].decode())
                at = end
            if first == 0x10:
                self.heard.append(("client", body[7], *texts))
                client.sendall(b"\x20\x02\x00\x00")
            elif first & 0xF0 == 0x30:
                end = 2 + int.from_bytes(body[:2], "big")
                topic, payload = body[2:end].decode(), body[end:].decode()
                self.heard.append(("message", topic, payload, bool(first & 1)))
                self.held[topic] = payload
            elif first == 0x82:
                self.heard.append(("topic", body[4:-1].decode()))
                client.sendall(b"\x90\x03" + body[:2] + b"\x00")
            elif first == 0xC0:
                client.sendall(b"\xd0\x00")
            elif first == 0xE0:
                self.heard.append(("goodbye",))
                return

    def says(self, topic: str) -> list[str]:
        return [said[2] for said in self.heard if said[:2] == ("message", topic)]


@contextlib.contextmanager
def broker() -> Iterator[Broker]:
    made = Broker()
    try:
        yield made
    finally:
        made.listener.close()


def until(done: Callable[[], Any], seconds: float = 40.0) -> bool:
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if done():
            return True
        time.sleep(0.05)
    return bool(done())


def test_the_app_sends_its_readings_until_it_sleeps_quits_or_is_told_not_to(
    tmp_path: Path,
) -> None:
    """Switched on without a broker of its own, the service takes `[sensors.mqtt]`'s, its name
    and password with it (one of digits too). Home Assistant gets a sensor for each number of
    the hardware and none for what tells of the person; the state follows, and `offline` as the
    computer sleeps, as the service is switched off and as the app quits. The password is in no
    answer, no line and no file but config.toml."""
    with broker() as home:
        settings(
            tmp_path,
            f'{DEMO}[sensors]\nproviders = ["demo"]\n[sensors.mqtt]\nhost = "127.0.0.1"\n'
            f'port = {home.port}\nusername = "panel"\npassword = 80154362\ntopics = ["x/#"]\n'
            '[services]\nenabled = ["mqtt"]\n[services.mqtt]\nevery_s = 2\nprefix = "pcs/desk"\n',
        )
        env = {**os.environ, "LIBRE_PANEL_HOME": str(tmp_path), "LIBRE_PANEL_DATA": str(DATA),
               "LIBRE_PANEL_CONTROL": "stdin", "XDG_CONFIG_HOME": str(tmp_path / "xdg"),
               "LP_TEST_RIGHTS": "user", **_libraries()}  # fmt: skip
        command = [str(_program()), "start", "--port", "0", "--no-browser"]
        pipe = subprocess.PIPE
        with subprocess.Popen(command, env=env, stdin=pipe, stdout=pipe, stderr=pipe,
                              encoding="utf-8") as program:  # fmt: skip
            assert program.stdin is not None and program.stdout is not None
            said: list[str] = []
            stderr = program.stderr
            reading = threading.Thread(target=lambda: said.extend(stderr or ()), daemon=True)
            reading.start()
            address = program.stdout.readline().split(" running at ")[1].split()[0]
            port, token = int(address.split(":")[2].split("/")[0]), address.split("#token=")[1]
            answers: list[str] = []

            def told(line: str) -> None:
                assert program.stdin is not None
                program.stdin.write(line + "\n")
                program.stdin.flush()

            def asked(request: str | bytes) -> Any:
                text = request if isinstance(request, bytes) else request.encode()
                text = text.replace(b"{host}", f"127.0.0.1:{port}".encode())
                status, _, body = _asked(port, text.replace(b"{token}", token.encode()))
                answers.append(body.decode())
                assert " 200 " in status, (status, body)
                return json.loads(body)

            try:
                status = "pcs/desk/status"
                assert until(lambda: home.says(status) == ["online"]), (home.heard, said)
                _, flags, client, *rest = home.heard[0]
                assert flags == 0b11100110 and client.startswith("libre-panel-")
                assert rest == [status, "offline", "panel", "80154362"]
                assert ("topic", "homeassistant/status") in home.heard

                # each sensor: valid, its reading in the state, everything kept by the broker
                state = json.loads(home.held["pcs/desk/state"])
                sensors = {topic: json.loads(text) for topic, text in home.held.items()
                           if topic.endswith("/config")}  # fmt: skip
                assert len(sensors) == len(state) > 5, home.held
                for topic, sensor in sensors.items():
                    assert topic.startswith("homeassistant/sensor/pcs-desk/"), topic
                    key = sensor["value_template"].split("'")[1]
                    assert isinstance(state[key], (int, float)), (key, state)
                    assert sensor["state_topic"] == "pcs/desk/state"
                    assert sensor["availability_topic"] == status
                    assert sensor["expire_after"] > 60 and sensor["name"]
                    assert sensor["device"]["identifiers"] == ["pcs-desk"]
                assert len({sensor["unique_id"] for sensor in sensors.values()}) == len(sensors)
                assert {"cpu.load", "cpu.temp", "gpu.temp"} <= state.keys()
                private = ("media.", "calendar.", "weather.", "ai.", "mqtt.", "net.ip")
                assert not [key for key in state if key.startswith(private)], state
                assert all(kept for what, *_, kept in home.heard if what == "message")
                assert until(lambda: len(home.says("pcs/desk/state")) >= 3), home.heard

                # Settings: whether there is a password, never which; the card's word of it
                asked(_post("/api/settings", {"set": {"services.mqtt.password": "Zebra-77"}}))
                read = asked(_get("/api/settings", WITH))
                options = read["config"]["services"]["options"]["mqtt"]
                assert options == {"every_s": 2, "prefix": "pcs/desk", "password_set": True}
                config = (tmp_path / "config.toml").read_text(encoding="utf-8")
                assert 'password = "Zebra-77"' in config

                def card() -> Any:
                    rows = asked(_get("/api/plugins/control/services", WITH))["services"]
                    return next(row for row in rows if row["name"] == "mqtt")

                assert until(lambda: (card()["summary"] or {}).get("readings") == len(state))
                summary = card()["summary"]
                assert summary["state"] == "connected" and summary["topic"] == "pcs/desk/state"
                assert summary["broker"] == f"127.0.0.1:{home.port}"
                asked(_post("/api/settings", {"set": {"services.mqtt.password": None}}))
                read = asked(_get("/api/settings", WITH))
                assert "password_set" not in read["config"]["services"]["options"]["mqtt"]

                # the computer sleeps: offline and a goodbye, nothing more until it wakes
                assert until(lambda: home.held[status] == "online")
                told("sleep")
                assert until(lambda: home.held[status] == "offline"), home.heard
                assert until(lambda: home.heard[-1] == ("goodbye",)), home.heard
                heard = len(home.heard)
                time.sleep(2.5)
                assert len(home.heard) == heard
                told("wake")
                assert until(lambda: home.held[status] == "online"), home.heard

                # switched off: offline, a goodbye, and no connection any more
                switch = "/api/plugins/control/services/enable"
                asked(_post(switch, {"service": "mqtt", "enabled": False}))
                assert until(lambda: home.heard[-1] == ("goodbye",)), home.heard
                assert home.held[status] == "offline"
                heard = len(home.heard)
                time.sleep(2.5)
                assert len(home.heard) == heard
                asked(_post(switch, {"service": "mqtt", "enabled": True}))
                assert until(lambda: home.held[status] == "online"), home.heard
            finally:
                if os.name == "nt":
                    program.terminate()
                else:
                    program.send_signal(signal.SIGINT)
                program.wait(timeout=30)
                reading.join(10)
        if os.name != "nt":  # (there the program is ended without a word: the will's work)
            assert until(lambda: home.heard[-1] == ("goodbye",)), home.heard
            assert home.held[status] == "offline"
    lines = "".join(said)
    assert "panicked" not in lines and "service 'mqtt' started" in lines, lines
    kept = [path for path in tmp_path.rglob("*") if path.is_file() and path.name != "config.toml"]
    assert any(path.name == "sent.json" for path in kept), kept
    everywhere = lines + "".join(answers) + "".join(
        path.read_bytes().decode("utf-8", "replace") for path in kept)  # fmt: skip
    for secret in ("80154362", "Zebra-77"):
        assert secret not in everywhere, secret


def test_switched_off_it_says_nothing_to_any_broker(tmp_path: Path) -> None:
    """A broker that is read (`[sensors.mqtt]`) hears nothing of this PC while the service is
    off, as it is by itself."""
    with broker() as home:
        settings(
            tmp_path,
            f'{DEMO}[sensors]\nproviders = ["demo"]\n[sensors.mqtt]\nhost = "127.0.0.1"\n'
            f'port = {home.port}\ntopics = ["x/#"]\n[services.mqtt]\nevery_s = 2\n',
        )
        done = _run(tmp_path, "run", "--frames", "6")
        assert done.returncode == 0, done.stderr
        assert home.heard == [] and "MQTT" not in done.stderr, (home.heard, done.stderr)


def test_a_password_that_is_no_text_is_not_said(tmp_path: Path) -> None:
    """A wrong value of the password is told by its kind, unlike another option's."""
    with broker() as home:
        settings(
            tmp_path,
            f'{DEMO}[sensors]\nproviders = ["demo"]\n[services]\nenabled = ["mqtt"]\n'
            f'[services.mqtt]\nhost = "127.0.0.1"\nport = {home.port}\npassword = [80154362]\n',
        )
        done = _run(tmp_path, "run", "--frames", "2")
        assert done.returncode == 0 and home.heard == [], done.stderr
        wrong = "services.mqtt.password: expected string, got list"
        assert wrong in done.stderr and "80154362" not in done.stderr, done.stderr
