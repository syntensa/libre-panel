"""A phone or tablet as a panel, in a browser: the phone's page (data/phone) against a stand-in
for the PC and for the program that draws (phone_pc.py, phone_program.js), and Settings' card
with the page against the app's own server (rust/app/src/phones.rs). The server's own rules, who
is answered and what a request may be, are in its tests. Skipped without Playwright or Chromium."""

from __future__ import annotations

import contextlib
import io
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import time
import tomllib
from pathlib import Path

import pytest

pytest.importorskip("playwright.sync_api")

from phone_pc import Pc  # noqa: E402
from PIL import Image  # noqa: E402
from playwright import sync_api as playwright  # noqa: E402
from playwright.sync_api import expect  # noqa: E402
from test_app_browser import (  # noqa: E402, F401
    PICTURE,
    app_answer,
    app_url,
    browser_page,
    running_app,
    settings_config,
    waits_for,
)
from test_rust_app import _engine  # noqa: E402
from test_rust_server import x11  # noqa: E402, F401

UPRIGHT = {"width": 412, "height": 915}
LYING = {"width": 915, "height": 412}
TABLET = (
    "Mozilla/5.0 (Linux; Android 9; SM-T510) AppleWebKit/537.36 (KHTML, like Gecko) "
    "Chrome/120.0.0.0 Safari/537.36"
)
IPHONE = (
    "Mozilla/5.0 (iPhone; CPU iPhone OS 15_8 like Mac OS X) AppleWebKit/605.1.15 "
    "(KHTML, like Gecko) Version/15.6 Mobile/15E148 Safari/604.1"
)


@contextlib.contextmanager
def a_phone(size=UPRIGHT, agent=TABLET, expected=(), browser=None):
    """A page of a phone's browser (of ``browser``, else one of its own). What its console says
    is an error of the test's, but for what is ``expected`` (a request that is refused is one
    there)."""
    if browser is None:
        with playwright.sync_playwright() as p:
            try:
                browser = p.chromium.launch()
            except Exception as exc:  # browser not installed
                pytest.skip(f"chromium not available: {exc}")
            with a_phone(size, agent, expected, browser) as page:
                yield page
            browser.close()
        return
    context = browser.new_context(
        viewport=size, device_scale_factor=2, is_mobile=True, has_touch=True, user_agent=agent
    )
    page = context.new_page()
    said = []
    page.on("pageerror", lambda error: said.append(str(error)))
    page.on("console", lambda m: said.append(m.text) if m.type == "error" else None)
    yield page
    context.close()
    wrong = [text for text in said if not any(re.search(part, text) for part in expected)]
    assert wrong == []


def until(page, there, what="", timeout=10):
    """Waits while the page goes on."""
    end = time.monotonic() + timeout
    while not there():
        assert time.monotonic() < end, what or "it did not come"
        page.wait_for_timeout(20)


def started(page, pc):
    """The page let in with the code in its address, and its first visit there."""
    before = len(pc.visits)
    page.goto(f"{pc.url}#{pc.code}")
    page.locator("#go").tap()
    until(page, lambda: len(pc.visits) > before, "no visit")


def colour(page):
    """The panel's colour at its bottom right, where the stand-in program draws no bar."""
    return page.evaluate(
        "() => { const c = document.getElementById('panel');"
        " return [...c.getContext('2d').getImageData(c.width - 2, c.height - 2, 1, 1).data]; }"
    )[:3]


def shows(page, wanted, timeout=10):
    page.wait_for_selector("#panel:visible", timeout=timeout * 1000)
    until(page, lambda: colour(page) == list(wanted), f"not {wanted}", timeout)


def heard(page, pc):
    """What the stand-in program was told and given, as the page passed it on, the frames it drew,
    and the rates it was told. (The page says so with every word about itself: every ten
    seconds.)"""
    said = [json.loads(body) for _, path, body in list(pc.asked) if path == "/told"]
    told = [word for each in said for word in each["warnings"]]
    counts: dict[str, list[int]] = {"frames": [], "fps": []}
    words = []
    for word in told:
        kind, _, number = word.partition(" ")
        if kind in counts:
            counts[kind].append(int(number))
        else:
            words.append(word)
    return words, counts["frames"], counts["fps"]


# -- getting in ---------------------------------------------------------------------------------


def test_one_tap_lets_a_phone_in_and_fills_its_screen():
    with Pc() as pc, a_phone() as page:
        page.goto(f"{pc.url}#{pc.code}")
        expect(page.locator("#go")).to_have_text("Start now")
        expect(page.locator("#code")).to_be_hidden()
        assert pc.asked == [] and pc.visits == []  # nothing before the tap
        assert pc.code not in page.url
        page.locator("#go").tap()
        until(page, lambda: pc.visits)
        ((_, path, body),) = pc.asked
        assert path == "/pair"
        assert json.loads(body) == {
            "code": pc.code, "name": "SM-T510", "screen": {**UPRIGHT, "ratio": 2},
        }  # fmt: skip
        expect(page.locator("#start")).to_be_hidden()
        expect(page.locator("#note")).to_have_text("Waiting for the first picture…")
        pc.look(412, 916, colour=(20, 60, 120))
        shows(page, (20, 60, 120))
        expect(page.locator("#note")).to_be_hidden()
        assert page.evaluate("Boolean(document.fullscreenElement)")
        # as large as the screen, whatever the frames' own size, their edge's colour round it
        box = page.locator("#panel").bounding_box()
        assert abs(box["height"] - 915) <= 1 and abs(box["width"] - 412) <= 1
        assert page.evaluate("getComputedStyle(document.body).getPropertyValue('--round')") == (
            "rgb(20, 60, 120)"
        )
        assert page.url == pc.url
        # opened again: known, a tap and no code
        page.reload()
        expect(page.locator("#lead")).to_have_text("This device is a panel of your PC.")
        page.locator("#go").tap()
        until(page, lambda: len(pc.visits) == 2)
        assert [path for _, path, _ in pc.asked if path == "/pair"] == ["/pair"]


def test_nothing_in_the_page_counts_on_where_it_is():
    """Its addresses are relative: a shell round it, or a way there through another server."""
    with Pc(under="/some/where", constants={"STREAMS": True}) as pc, a_phone() as page:
        started(page, pc)
        name = pc.name(b"a font")
        pc.look(files=[name])
        shows(page, (200, 40, 60))
        assert page.evaluate("document.fonts.check('16px Barlow')")
        assert page.evaluate("document.getElementById('mark').naturalWidth") > 0
        pc.tell("video", on=True)
        until(page, lambda: has(page, "streams"))
        until(page, lambda: pc.told(), timeout=20)
        assert {path for _, path, _ in pc.asked} == {"/pair", f"/file/{name}", "/told"}


def test_the_code_is_typed_where_the_address_has_none():
    refused = [r"status of 403"]
    with Pc(words={"Connect": "Verbinden"}, language="de") as pc, a_phone(expected=refused) as page:
        page.goto(pc.url)
        expect(page.locator("#go")).to_have_text("Verbinden")
        assert page.evaluate("document.documentElement.lang") == "de"
        page.locator("#go").tap()  # (nothing typed: nothing asked)
        assert pc.asked == [] and page.evaluate("document.activeElement.id") == "code"
        page.locator("#code").fill("wrng-code")
        page.locator("#go").tap()
        expect(page.locator("#wrong")).to_have_text("That is not the code.")
        page.wait_for_timeout(500)  # (it may still have been on its way)
        assert not page.evaluate("Boolean(document.fullscreenElement)")
        page.locator("#code").fill("abcd-efgh")
        page.locator("#go").tap()
        until(page, lambda: pc.visits)
        expect(page.locator("#start")).to_be_hidden()


def test_a_pc_that_does_not_answer_is_said():
    with Pc() as pc, a_phone(expected=[r"ERR_"]) as page:
        page.goto(f"{pc.url}#{pc.code}")
        page.wait_for_selector("#go:visible")
        pc.away = True
        page.locator("#go").tap()
        expect(page.locator("#wrong")).to_contain_text("The PC does not answer.")
        expect(page.locator("#go")).to_be_enabled()


def test_an_iphones_home_screen_gets_the_token_with_the_address():
    """Its home screen opens a page with a memory of its own: the token is in the address there,
    after the # that no request carries. No other browser has it in its address."""
    # (what is there tells the page, not the browser's name)
    safari = (
        "Object.defineProperty(navigator, 'standalone', { value: false });"
        "delete Element.prototype.requestFullscreen;"
        "delete Element.prototype.webkitRequestFullscreen;"
    )
    with Pc() as pc, a_phone(agent=IPHONE) as page:
        page.add_init_script(safari)
        page.goto(f"{pc.url}#{pc.code}")
        page.locator("#hints summary").tap()
        hints = page.locator("#hints-list li")
        expect(hints).to_have_count(3)
        expect(hints.first).to_contain_text("Add to Home Screen")
        expect(hints.nth(1)).to_contain_text("Auto-Lock")
        page.locator("#go").tap()
        until(page, lambda: pc.visits)
        assert page.url == f"{pc.url}#t={pc.token}"
        assert json.loads(pc.asked[0][2])["name"] == "iPhone"
        # (sound on: Safari lets the screen go dark over a video that is muted)
        assert page.evaluate("document.getElementById('awake').muted") is False
        icon = page.context.browser.new_context(user_agent=IPHONE).new_page()
        icon.add_init_script(safari)
        icon.goto(page.url)
        icon.wait_for_selector("#go:visible")
        icon.locator("#go").click()
        until(icon, lambda: len(pc.visits) == 2)


def test_the_screen_is_kept_on_by_a_video_that_goes_round():
    with Pc() as pc, a_phone() as page:
        # (as on an address at home: what https alone has is not there)
        page.add_init_script("Object.defineProperty(navigator, 'wakeLock', { value: undefined })")
        started(page, pc)
        video = "document.getElementById('awake')"
        until(page, lambda: page.evaluate(f"{video}.currentTime") > 0.3)
        assert page.evaluate(f"[{video}.paused, {video}.muted, {video}.loop]") == [
            False, True, False,
        ]  # fmt: skip
        # seen, as a browser counts it: as large as the page, and no less than seen
        assert page.locator("#awake").bounding_box() == {"x": 0, "y": 0, **UPRIGHT}
        # before its end it goes back to its beginning, and plays on (one that ends lets go)
        page.evaluate(f"{video}.addEventListener('ended', () => (window.ended = true))")
        page.evaluate(f"{video}.currentTime = {video}.duration - 2.5")
        until(page, lambda: page.evaluate(f"{video}.currentTime") < 2)
        then = page.evaluate(f"{video}.currentTime")
        until(page, lambda: page.evaluate(f"{video}.currentTime") > then + 0.3)
        assert page.evaluate(f"[{video}.paused, Boolean(window.ended)]") == [False, False]
        expect(page.locator("#note")).not_to_contain_text("go dark")


@pytest.mark.parametrize("play", ["Promise.reject(new Error('no'))", "Promise.resolve()"])
def test_a_browser_that_plays_no_video_is_told_what_to_set(play):
    """One that refuses to, and one that says it does and stands still."""
    with Pc() as pc, a_phone() as page:
        page.add_init_script(
            "Object.defineProperty(navigator, 'wakeLock', { value: undefined });"
            f"HTMLMediaElement.prototype.play = () => {play};"
        )
        started(page, pc)
        pc.look()
        expect(page.locator("#note")).to_contain_text("set a longer screen timeout")


# -- the panel ----------------------------------------------------------------------------------


def test_the_files_a_look_needs_come_once_each_and_a_few_at_a_time():
    with Pc() as pc, a_phone() as page:
        started(page, pc)
        pc.look(colour=(10, 20, 30))
        shows(page, (10, 20, 30))
        pc.held = 0.2
        names = [pc.name(f"file {n}".encode()) for n in range(9)]
        pc.look(colour=(90, 10, 10), files=names)
        pc.tell("readings", colour=[10, 20, 30])  # (asked for meanwhile: none a second time)
        page.wait_for_timeout(250)
        assert colour(page) == [10, 20, 30]  # as it was, until all of them are there
        shows(page, (90, 10, 10))
        fetched = [path for method, path, _ in pc.asked if method == "GET"]
        assert sorted(fetched) == sorted(f"/file/{name}" for name in names)
        assert 2 <= pc.most_at_once <= 4
        # a look that needs a file already there: nothing is fetched
        pc.look(colour=(1, 2, 3), files=names[:2])
        shows(page, (1, 2, 3))
        assert len([path for method, path, _ in pc.asked if method == "GET"]) == 9


def test_messages_reach_the_program_in_their_order_and_nothing_else_does():
    with Pc() as pc, a_phone() as page:
        started(page, pc)
        pc.look()
        for kind in ("readings", "notice", "light", "readings"):
            pc.tell(kind, text="ein Gruß, zwei\nZeilen", brightness=40)
        until(page, lambda: pc.told(), timeout=20)
        said, *_ = heard(page, pc)
        assert said == ["start en", "look", "readings", "notice", "light 40", "readings"]


def test_nothing_is_drawn_while_nothing_moves():
    with Pc() as pc, a_phone() as page:
        started(page, pc)
        pc.look(colour=(5, 5, 5))
        shows(page, (5, 5, 5))
        until(page, lambda: len(heard(page, pc)[1]) >= 2, timeout=25)
        _, frames, _ = heard(page, pc)
        assert frames == [1, 1]  # one frame, and none in the ten seconds after it
        pc.tell("readings", colour=[6, 6, 6])
        shows(page, (6, 6, 6))


def counted(page, ms=1500):
    """The frames put on the screen in that time, a second."""
    page.evaluate(
        """() => { if (window.put === undefined) {
          const put = CanvasRenderingContext2D.prototype.putImageData;
          CanvasRenderingContext2D.prototype.putImageData = function (...all) {
            window.put += 1; return put.apply(this, all); }; }
        window.put = 0; }"""
    )
    page.wait_for_timeout(ms)
    return page.evaluate("window.put") * 1000 / ms


def test_the_rate_is_what_the_phone_manages_with_half_its_time_left():
    with Pc() as pc, a_phone() as page:
        started(page, pc)
        pc.look(moves=True)
        shows(page, (200, 40, 60))
        page.wait_for_timeout(1500)
        assert 24 <= counted(page) <= 32  # an easy one: 30 a second
        # one that costs 40 ms a frame: ten a second take less than half of the time
        pc.look(moves=True, cost=40, colour=(1, 1, 1))
        shows(page, (1, 1, 1))
        page.wait_for_timeout(2500)
        assert 7 <= counted(page, 2000) <= 12
        until(page, lambda: pc.told() and pc.told()["fps"] == 10, timeout=20)
        assert 38 <= pc.told()["frame_ms"] <= 60
        # easy again: up a step at a time, after some seconds of room
        pc.look(moves=True, colour=(2, 2, 2))
        shows(page, (2, 2, 2))
        page.wait_for_timeout(1500)
        assert counted(page) <= 12
        until(page, lambda: pc.told()["fps"] >= 15, timeout=30)
        # (the program knows the rate: what glides is laid out for it)
        rates = heard(page, pc)[2]
        assert rates[:3] == [20, 30, 25] and 10 in rates and rates[-1] == pc.told()["fps"]


def test_a_phone_that_is_turned_says_so_once_it_rests():
    with Pc() as pc, a_phone() as page:
        started(page, pc)
        pc.look(412, 916)
        shows(page, (200, 40, 60))
        page.evaluate("document.exitFullscreen()")  # (a window of that size cannot be made another)
        page.wait_for_function("!document.fullscreenElement")
        for size in ({"width": 600, "height": 700}, LYING):
            page.set_viewport_size(size)
            page.wait_for_timeout(150)
        until(page, lambda: any(path == "/screen" for _, path, _ in pc.asked))
        page.wait_for_timeout(700)
        told = [json.loads(body) for _, path, body in pc.asked if path == "/screen"]
        assert told == [{**LYING, "ratio": 2}]
        # (until the panel comes in its new shape the old one fits in the screen)
        box = page.locator("#panel").bounding_box()
        assert abs(box["height"] - 412) <= 1 and box["width"] < 200
        assert len(pc.visits) == 1


def test_a_page_out_of_sight_draws_nothing_and_leaves():
    hide = """(hidden) => {
      Object.defineProperty(document, 'hidden', { value: hidden, configurable: true });
      document.dispatchEvent(new Event('visibilitychange')); }"""
    with Pc() as pc, a_phone() as page:
        started(page, pc)
        pc.look(moves=True)
        shows(page, (200, 40, 60))
        page.evaluate(hide, True)
        page.wait_for_timeout(300)
        assert counted(page, 1000) == 0
        pc.look(colour=(9, 9, 9))
        page.wait_for_timeout(5500)  # (after five seconds it no longer asks for anything)
        assert colour(page) == [200, 40, 60] and len(pc.visits) == 1
        page.evaluate(hide, False)
        until(page, lambda: len(pc.visits) == 2)
        pc.look(colour=(9, 9, 9))
        shows(page, (9, 9, 9))


# -- the PC's own pictures as a stream (data/phone/video.js, a stand-in here) -------------------


def test_a_page_that_shows_no_stream_says_so_at_once():
    """So the PC sends single pictures, and the program hears nothing of a stream."""
    with Pc(constants={"STREAMS": False}) as pc, a_phone() as page:
        started(page, pc)
        pc.look()
        shows(page, (200, 40, 60))
        pc.tell("video", on=True)
        until(page, lambda: pc.told(), timeout=3)
        assert pc.told()["video"] is False and pc.videos == 0
        pc.look(colour=(1, 2, 3))
        shows(page, (1, 2, 3))
        until(page, lambda: "look" in heard(page, pc)[0], timeout=20)
        assert "video" not in heard(page, pc)[0]


def seen(page):
    """What a person sees in the middle of the screen: (red, green, blue)."""
    picture = Image.open(io.BytesIO(page.screenshot())).convert("RGB")
    return picture.getpixel((picture.width // 2, picture.height * 11 // 20))


def test_a_stream_takes_turns_with_the_panel_without_a_flash():
    with Pc(constants={"STREAMS": True}) as pc, a_phone() as page:
        started(page, pc)
        # (its edge in another colour: the panel is seen, not what is round it)
        pc.look(412, 915, colour=(200, 40, 60), edge=0x101010)
        shows(page, (200, 40, 60))
        assert seen(page) == (200, 40, 60)
        # the panel's last frame stays until the stream's first picture is there
        pc.held = 0.8
        pc.tell("video", on=True)
        until(page, lambda: pc.videos == 1)
        page.wait_for_timeout(300)
        assert seen(page) == (200, 40, 60)
        until(page, lambda: seen(page) == (0, 200, 0), "no stream")
        assert page.locator("#panel").evaluate("(c) => c.classList.contains('clear')")
        # the panel's own theme again: only its first frame ends the stream
        pc.tell("video", on=False)
        until(page, lambda: seen(page) == (200, 40, 60), "no panel")
        until(page, lambda: pc.videos_over == 1)
        assert page.locator("#stream > *").count() == 0
        # and with the visit it ends too
        pc.tell("video", on=True)
        until(page, lambda: pc.videos == 2)
        pc.end()
        until(page, lambda: pc.videos_over == 2)


def test_a_browser_that_cannot_play_the_stream_gets_single_pictures():
    with Pc(constants={"STREAMS": True}) as pc, a_phone() as page:
        pc.pictures = b"no"
        started(page, pc)
        pc.look()
        shows(page, (200, 40, 60))
        pc.tell("video", on=True)
        until(page, lambda: pc.told(), timeout=3)
        assert pc.told()["video"] is False
        until(page, lambda: pc.videos_over == 1)
        pc.look(colour=(1, 2, 3))
        shows(page, (1, 2, 3))
        pc.tell("video", on=True)  # (it does not try again)
        page.wait_for_timeout(300)
        assert pc.videos == 1 and not has(page, "streams")


# -- in Libre Panel's app for Android -----------------------------------------------------------

APP = """window.calls = []; window.LibrePanelApp = {
  keepOn: (on) => window.calls.push(['keepOn', on]),
  brightness: (level) => window.calls.push(['brightness', level]),
  leave: () => window.calls.push(['leave']),
};"""


def test_in_the_app_the_page_begins_by_itself_and_hands_over_the_light():
    """The app offers a screen that stays on and its light: the page uses them, needs no tap and
    no full screen of its own, and the program does not dim what the screen dims already."""
    with Pc() as pc, a_phone() as page:
        page.add_init_script(APP)
        page.goto(f"{pc.url}#{pc.code}")  # (the link that opened the app was the tap)
        until(page, lambda: len(pc.visits) == 1)
        calls = "window.calls"
        assert page.evaluate(calls) == [["keepOn", True]]
        assert page.evaluate("document.getElementById('awake').paused")
        assert not page.evaluate("Boolean(document.fullscreenElement)")
        pc.look()
        pc.tell("light", brightness=35)
        pc.tell("light", brightness=0)
        until(page, lambda: len(page.evaluate(calls)) == 3)
        assert page.evaluate(calls)[1:] == [["brightness", 35], ["brightness", 0]]
        until(page, lambda: pc.told(), timeout=20)
        # full light for the program, but dark is dark: the screen itself does not go out
        assert heard(page, pc)[0] == ["start en", "look", "light 100", "light 0"]
        page.reload()  # (known: at once)
        until(page, lambda: len(pc.visits) == 2)
        pc.look()
        shows(page, (200, 40, 60))
        expect(page.locator("#note")).to_be_hidden()
        pc.tell("bye", why="removed")
        until(page, lambda: page.evaluate(calls)[-1] == ["leave"])
        assert ["keepOn", False] in page.evaluate(calls)


def test_an_app_that_offers_nothing_is_a_page_as_ever():
    with Pc() as pc, a_phone() as page:
        page.add_init_script("window.LibrePanelApp = {};")
        page.goto(f"{pc.url}#{pc.code}")
        until(page, lambda: len(pc.visits) == 1)
        pc.look()
        pc.tell("light", brightness=35)
        shows(page, (200, 40, 60))
        until(page, lambda: pc.told(), timeout=20)
        assert "light 35" in heard(page, pc)[0]


def test_the_way_into_the_app_is_offered_on_android():
    link = "#in-app"
    with Pc(constants={"APP_ID": ""}) as pc, a_phone() as page:  # (there is none)
        page.goto(f"{pc.url}#{pc.code}")
        page.wait_for_selector("#go:visible")
        expect(page.locator(link)).to_be_hidden()
    with Pc(constants={"APP_ID": "org.example.panel"}) as pc:
        with a_phone() as page:
            page.goto(f"{pc.url}#{pc.code}")
            expect(page.locator(link)).to_have_text("Open in the app")
            about = "https%3A%2F%2Fsyntensa.github.io%2Flibre-panel%2F%23android-app"
            assert page.locator(link).get_attribute("href") == (
                f"intent://pair?address=127.0.0.1%3A{pc.port}&code=ABCDEFGH"
                "#Intent;scheme=librepanel;package=org.example.panel;"
                f"S.browser_fallback_url={about};end"  # (where there is no app)
            )
            page.locator("#go").tap()  # (paired in the browser: no longer)
            until(page, lambda: pc.visits)
            page.reload()
            page.wait_for_selector("#go:visible")
            expect(page.locator(link)).to_be_hidden()
        with a_phone(agent=IPHONE) as page:
            page.goto(pc.url)
            page.wait_for_selector("#go:visible")
            expect(page.locator(link)).to_be_hidden()


# -- the PC goes and comes ----------------------------------------------------------------------


def has(page, name):
    return page.evaluate("(name) => document.body.classList.contains(name)", name)


def test_a_lost_connection_dims_after_a_while_and_comes_back_by_itself():
    with Pc() as pc, a_phone(expected=[r"ERR_"]) as page:
        started(page, pc)
        pc.look()
        shows(page, (200, 40, 60))
        pc.away = True
        pc.end()
        page.wait_for_timeout(2500)
        assert not has(page, "lost") and page.locator("#note").is_hidden()  # patient at first
        until(page, lambda: has(page, "lost"))
        expect(page.locator("#note")).to_have_text("The PC does not answer. Trying again…")
        assert len(pc.visits) == 1
        pc.away = False
        until(page, lambda: len(pc.visits) == 2, timeout=20)
        until(page, lambda: not has(page, "lost"))
        expect(page.locator("#note")).to_be_hidden()


def test_a_pc_that_falls_silent_is_noticed():
    with Pc() as pc, a_phone() as page:
        page.clock.install()
        started(page, pc)
        pc.silent = True
        page.wait_for_timeout(1500)
        page.clock.fast_forward(20_000)
        page.wait_for_timeout(300)
        assert len(pc.visits) == 1  # (signs of life may be as far apart)
        page.clock.fast_forward(6_000)
        page.wait_for_timeout(300)
        page.clock.fast_forward(1_500)
        until(page, lambda: len(pc.visits) == 2)


@pytest.mark.parametrize(
    ("why", "said"),
    [("quit", "Libre Panel is not running on the PC."), ("sleep", "The PC is asleep.")],
)
def test_after_a_goodbye_the_page_is_dark_and_asks_seldom(why, said):
    with Pc() as pc, a_phone() as page:
        page.clock.install()
        started(page, pc)
        pc.look()
        shows(page, (200, 40, 60))
        pc.tell("bye", why=why)
        until(page, lambda: has(page, "dark"))
        expect(page.locator("#note")).to_have_text(said)
        page.clock.fast_forward(20_000)
        page.wait_for_timeout(300)
        assert len(pc.visits) == 1
        page.clock.fast_forward(11_000)
        until(page, lambda: len(pc.visits) == 2)
        until(page, lambda: not has(page, "dark"))


def test_a_newer_window_has_the_panel_until_a_tap_takes_it_back():
    with Pc() as pc, a_phone() as page:
        started(page, pc)
        pc.look()
        shows(page, (200, 40, 60))
        pc.tell("bye", why="elsewhere")
        expect(page.locator("#note")).to_contain_text("another window")
        page.wait_for_timeout(1500)
        assert len(pc.visits) == 1  # (the two would take it from one another for ever)
        page.locator("#panel").tap()
        until(page, lambda: len(pc.visits) == 2)
        expect(page.locator("#note")).to_be_hidden()


def test_a_phone_that_was_removed_asks_for_a_code():
    with Pc() as pc, a_phone(expected=[r"status of 403"]) as page:
        started(page, pc)
        pc.look()
        shows(page, (200, 40, 60))
        pc.tell("bye", why="removed")
        expect(page.locator("#wrong")).to_contain_text("no longer paired")
        expect(page.locator("#code")).to_be_visible()
        assert page.evaluate("localStorage.getItem('token')") is None
        page.wait_for_function("!document.fullscreenElement")
        # the same where it was removed while the phone was away: its token is refused
        page.locator("#code").fill(pc.code)
        page.locator("#go").tap()
        until(page, lambda: len(pc.visits) == 2)
        pc.token = "another"
        pc.end()
        expect(page.locator("#wrong")).to_contain_text("no longer paired")


def test_a_page_open_while_libre_panel_was_updated_loads_itself_anew():
    with Pc() as pc, a_phone() as page:
        started(page, pc)
        pc.look()
        shows(page, (200, 40, 60))
        page.evaluate("window.old = true")
        pc.build = "two"
        pc.end()
        until(page, lambda: len(pc.visits) == 3)
        page.wait_for_function("window.old === undefined")
        # it goes on without a tap; the full screen needs one
        expect(page.locator("#note")).to_be_visible()
        pc.look(colour=(3, 4, 5))
        shows(page, (3, 4, 5))
        assert not page.evaluate("Boolean(document.fullscreenElement)")
        page.locator("#panel").tap()
        until(page, lambda: page.evaluate("Boolean(document.fullscreenElement)"))


def test_a_program_that_stops_begins_anew():
    with Pc() as pc, a_phone(expected=[r"unreachable"]) as page:
        started(page, pc)
        pc.look()
        shows(page, (200, 40, 60))
        pc.tell("trap")
        until(page, lambda: len(pc.visits) == 2)
        pc.look(colour=(7, 8, 9))
        shows(page, (7, 8, 9))


def test_a_browser_that_cannot_run_the_program_is_told():
    with Pc() as pc, a_phone(expected=[r"no program", r"ERR_"]) as page:
        page.route(
            re.compile("/phone/wasi.js"),
            lambda route, _: route.fulfill(
                content_type="text/javascript",
                body="async function programExports() { throw new Error('no program'); }",
            ),
        )
        page.goto(f"{pc.url}#{pc.code}")
        page.locator("#go").tap()
        expect(page.locator("#wrong")).to_contain_text("too old to draw the panel", timeout=15000)
        expect(page.locator("#start")).to_be_visible()


# -- how it looks -------------------------------------------------------------------------------


@pytest.mark.parametrize("language", ["en", "de", "ru"])
@pytest.mark.parametrize(
    "size",
    [UPRIGHT, LYING, {"width": 320, "height": 568}, {"width": 568, "height": 320},
     {"width": 768, "height": 1024}, {"width": 1280, "height": 800}],
    ids=lambda size: f"{size['width']}x{size['height']}",
)  # fmt: skip
def test_the_start_fits_every_screen(size, language):
    """The button is in view without scrolling, with the code's field too, and no text runs out
    of the screen."""
    from libre_panel.datadir import DATA

    words = {}
    if language != "en":
        words = json.loads((DATA / "locale" / f"{language}.json").read_text("utf-8"))["messages"]
    with Pc(language=language, words=words) as pc, a_phone(size) as page:
        for address in (pc.url, f"{pc.url}#{pc.code}"):
            page.goto("about:blank")
            page.goto(address)
            page.wait_for_selector("#go:visible")
            button = page.locator("#go").bounding_box()
            assert 0 <= button["y"] and button["y"] + button["height"] <= size["height"]
            assert button["height"] >= 44  # (a finger's width)
            assert page.evaluate("document.getElementById('start').scrollWidth") <= size["width"]
            assert page.locator("#mark").bounding_box()["y"] >= 0


# -- Settings, with the app's own server --------------------------------------------------------


def free_port():
    with socket.socket() as held:
        held.bind(("", 0))
        return held.getsockname()[1]


@pytest.fixture
def adapters(monkeypatch):
    """This computer's addresses, as a test makes them up."""
    monkeypatch.setenv(
        "LP_TEST_ADAPTERS",
        "vEthernet (WSL)=172.22.96.1;Ethernet=192.168.178.31;Tailscale=100.77.1.2",
    )


@contextlib.contextmanager
def settings(home, config="", allow=()):
    """The app in the background with its Settings at the phones' card: (the app, the port for
    phones, the page)."""
    port = free_port()
    home.mkdir(parents=True, exist_ok=True)
    text = f'theme = "slate"\nlanguage = "en"\n{config}\n[phones]\nport = {port}\n'
    (home / "config.toml").write_text(text, encoding="utf-8")
    with (
        running_app() as (app, url),
        browser_page(url, "settings/panel/phones", allow=(*PICTURE, *allow)) as page,
    ):
        page.wait_for_selector("#phones")
        yield app, port, page


def phones_table():
    """`[phones]` as config.toml has it."""
    return tomllib.loads(settings_config().path.read_text(encoding="utf-8")).get("phones", {})


def code_of(page):
    return page.locator("[data-code]").inner_text().replace("-", "")


def listens(port):
    with contextlib.suppress(OSError), socket.create_connection(("127.0.0.1", port), 1):
        return True
    return False


def test_a_phone_comes_in_and_goes_again(isolated_home, adapters):
    """The whole way with the app's own server: the click makes a code and opens the port, the
    phone's page is let in with it, Settings notices by itself, and its removal closes it all."""
    device = '[device]\ndriver = "virtual"\nbrightness = 40'
    with (
        settings(isolated_home, device) as (_, port, page),
        a_phone(expected=["403"], browser=page.context.browser) as phone,
    ):
        card = page.locator("#phones")
        expect(card).to_contain_text("unencrypted")
        assert not listens(port)
        card.get_by_role("button", name="Show the code").click()
        expect(card.locator("svg.phone-qr")).to_be_visible()
        assert listens(port) and phones_table()["on"] is True
        # the real card's address first, the others to choose from
        expect(card.locator("[data-url]")).to_have_text(f"http://192.168.178.31:{port}/")
        choices = card.locator(".phone-steps select option")
        expect(choices).to_have_text(
            ["192.168.178.31 · Ethernet", "172.22.96.1 · vEthernet (WSL)", "100.77.1.2 · Tailscale"]
        )
        drawn = card.locator("svg.phone-qr path").get_attribute("d")
        card.locator(".phone-steps select").select_option(label="100.77.1.2 · Tailscale")
        expect(card.locator("[data-url]")).to_have_text(f"http://100.77.1.2:{port}/")
        assert card.locator("svg.phone-qr path").get_attribute("d") != drawn
        phone.goto(f"http://127.0.0.1:{port}/#{code_of(page)}")
        phone.locator("#go").tap()
        row = card.locator(".phone-row")
        expect(row).to_contain_text("SM-T510", timeout=10000)
        expect(row).to_contain_text("Connected · 824 × 1830")
        expect(card.locator("[data-pairing]")).to_have_count(0)
        waits_for(page, lambda: settings_config().device.driver == "browser")
        assert settings_config().device.brightness == 100
        expect(page.locator("#panel-found")).to_contain_text("SM-T510")
        expect(page.locator("#panel-video")).to_have_count(0)  # (nothing on a cable to set)
        # a name of its own, shown as the text it is
        row.get_by_role("button", name="Rename").click()
        page.locator(".dialog input").fill("<b>Küche</b>")
        page.locator(".dialog .btn-primary").click()
        expect(row.locator(".settings-row-title")).to_have_text("<b>Küche</b>")
        # its page closed: gone, since when is said, and a new code brings back the same one
        phone.goto("about:blank")
        expect(row).to_contain_text("Not connected, last here", timeout=20000)
        row.get_by_role("button", name="Connect again").click()
        expect(card.locator(".phone-steps strong")).to_have_text("Connect <b>Küche</b> again")
        phone.goto(f"http://127.0.0.1:{port}/#{code_of(page)}")
        phone.locator("#go").tap()
        expect(row).to_contain_text("Connected ·", timeout=10000)
        expect(card.locator(".phone-row")).to_have_count(1)
        # removed: the phone asks for a code, its panel is gone, and nothing listens any more
        row.get_by_role("button", name="Remove").click()
        page.locator(".dialog .btn-primary").click()
        expect(card.locator(".phone-row")).to_have_count(0)
        expect(phone.locator("#code")).to_be_visible(timeout=10000)
        assert settings_config().device.driver == "virtual"
        assert settings_config().device.brightness == 40
        waits_for(page, lambda: not listens(port))


def test_the_phone_draws_the_panel_the_app_tells_it(isolated_home, adapters):
    """The app, its line and the program that draws on the phone, together: the theme fills the
    screen, another one and a turned phone are followed, and so are a message and the light."""

    def panel():
        """The picture on the phone: its size, how many colours it has, and how light it is."""
        size, colours, light = phone.evaluate(
            """() => {
              const canvas = document.getElementById("panel");
              if (canvas.hidden) return [[0, 0], 0, 0];
              const { width, height } = canvas;
              const pixels = new Uint32Array(
                canvas.getContext("2d").getImageData(0, 0, width, height).data.buffer);
              let light = 0;
              for (const pixel of pixels) light = Math.max(light, (pixel >> 8) & 255);
              return [[width, height], new Set(pixels).size, light];
            }"""
        )
        return tuple(size), colours, light

    def shape():
        (width, height), colours, _ = panel()
        return colours > 500 and round(width / height, 2)

    def theme(name):
        config = isolated_home / "config.toml"
        text = config.read_text(encoding="utf-8")
        config.write_text(
            re.sub(r'(?m)^theme = ".*"$', f'theme = "{name}"', text, count=1), "utf-8"
        )

    with (
        settings(isolated_home) as (app, port, page),
        a_phone(browser=page.context.browser) as phone,
    ):
        page.locator("#phones").get_by_role("button", name="Show the code").click()
        phone.goto(f"http://127.0.0.1:{port}/#{code_of(page)}")
        phone.locator("#go").tap()
        until(phone, lambda: shape() == 0.45, "no picture", 20)
        expect(phone.locator("#note")).to_be_hidden()
        # another theme, by the upright version made for such a screen
        theme("almanac")
        until(phone, lambda: "theme almanac-vertical" in "".join(app.said), "no other theme", 20)
        # turned: laid out for the screen as it lies now
        phone.evaluate("document.exitFullscreen()")
        phone.wait_for_function("!document.fullscreenElement")
        phone.set_viewport_size(LYING)
        until(phone, lambda: shape() == 2.22, "not turned", 20)
        assert app.state()["size"][0] > app.state()["size"][1]
        # a little light, and none
        assert panel()[2] > 200
        app._asked("api/settings", {"set": {"device.brightness": 30}})
        until(phone, lambda: 40 < panel()[2] < 100, "not dimmed", 20)
        app._asked("api/settings", {"set": {"device.brightness": 0}})
        until(phone, lambda: panel()[1:] == (1, 0), "not dark", 20)


@pytest.mark.skipif(os.name == "nt", reason="an X11 desktop")
def test_a_monitor_of_the_phones_own_has_as_many_pixels_as_its_screen(
    isolated_home,
    adapters,
    x11,  # noqa: F811
):
    """The desktop extended to a phone: the monitor X11 gets is its screen's, not the smaller
    frame its themes are drawn in; and without the phone there is none."""
    with (
        settings(isolated_home, allow=["/api/mirror"]) as (app, port, page),
        a_phone(LYING, browser=page.context.browser) as phone,
    ):
        page.locator("#phones").get_by_role("button", name="Show the code").click()
        phone.goto(f"http://127.0.0.1:{port}/#{code_of(page)}")
        phone.locator("#go").tap()
        until(phone, lambda: phone.locator("#panel").is_visible(), "no picture", 20)
        assert app._asked("api/mirror")["size"] == [1830, 824]
        assert app.state()["size"] == [1508, 680]
        page.goto(re.sub(r"#.*", "#/screen", page.url))
        page.locator("[data-mirror-source=virtual]").click()
        expect(page.locator("[data-mirror]")).to_contain_text("phone or tablet unencrypted")
        x11.write_text("", encoding="utf-8")
        page.locator("[data-mirror-start]").click()
        expect(page.locator("[data-mirror-showing]")).to_be_visible()
        calls = [line for line in x11.read_text("utf-8").splitlines() if "--setmonitor" in line]
        assert len(calls) == 1 and re.search(r" 1830/\d+x824/\d+\+", calls[0]), calls
        page.locator("[data-mirror]").get_by_role("button", name="The theme again").click()
        expect(page.locator("[data-mirror-showing]")).to_have_count(0)
        phone.goto("about:blank")
        waits_for(page, lambda: not app._asked("api/phones")["phones"][0]["connected"], 20)
        page.locator("[data-mirror-start]").click()
        expect(page.locator(".toast.error")).to_contain_text("the phone is not connected")


DESKTOP = """<body style="margin: 0; background: rgb(30, 110, 210)">
<div id="moves" style="width: 90px; height: 90px; background: rgb(230, 180, 30)"></div>
<script>let n = 0;
setInterval(() => (moves.style.marginLeft = (n++ * 7) % 500 + "px"), 33)</script>"""


@pytest.fixture
def desktop(tmp_path, monkeypatch):
    """An X11 screen of 640 x 416 of its own: what is started from here on is on it."""
    if sys.platform != "linux" or not shutil.which("Xvfb") or not shutil.which("ffmpeg"):
        pytest.skip("needs Linux with Xvfb and ffmpeg")
    ready, says = os.pipe()
    command = ["Xvfb", "-displayfd", str(says), "-screen", "0", "640x416x24", "-nolisten", "tcp"]
    with subprocess.Popen(command, pass_fds=[says], stderr=subprocess.DEVNULL) as screen:
        os.close(says)
        with os.fdopen(ready) as out:
            display = f":{out.readline().strip()}"
        # (what xrandr says of such a screen, for where it is not installed)
        folder = tmp_path / "xrandr"
        folder.mkdir()
        program = folder / "xrandr"
        program.write_text(
            "#!/bin/sh\necho 'Monitors: 1'\necho ' 0: +*screen 640/169x416/110+0+0  screen'\n"
        )
        program.chmod(0o755)
        monkeypatch.setenv("PATH", f"{folder}{os.pathsep}{os.environ['PATH']}")
        monkeypatch.setenv("DISPLAY", display)
        monkeypatch.delenv("WAYLAND_DISPLAY", raising=False)
        monkeypatch.delenv("XDG_SESSION_TYPE", raising=False)
        yield
        screen.terminate()


def programs_of(parent, word):
    """The programs a process started that are still there, with ``word`` in their command."""
    found = []
    for folder in Path("/proc").iterdir():
        with contextlib.suppress(OSError, ValueError):
            if folder.name.isdigit():
                of = int((folder / "stat").read_text().rsplit(")", 1)[1].split()[1])
                command = (folder / "cmdline").read_bytes().replace(b"\0", b" ").decode()
                if of == parent and word in command:
                    found.append(command)
    return found


@pytest.mark.parametrize("trusted", [True, False], ids=["codecs", "pieces"])
def test_a_tablet_is_a_monitor_of_the_computer(isolated_home, adapters, desktop, trusted):
    """The desktop as the app captures it, the engine makes it a stream and the page plays it:
    on a page the browser trusts, and on one with an address at home; the theme again at the
    end, and nothing goes on that was started for it."""
    if b"live" not in subprocess.run([_engine() or "true", "version"], capture_output=True).stdout:
        pytest.skip("needs libre-panel-engine (cargo build --release in engine/)")
    # (127.0.0.1 is trusted; any other name over http is not)
    own = socket.gethostname().split(".")[0].lower()
    host = "127.0.0.1" if trusted else f"{own}.lan"
    blue, yellow = (30, 110, 210), (230, 180, 30)

    def has(colour):
        seen = Image.open(io.BytesIO(phone.screenshot())).convert("RGB")
        return sum(
            count
            for count, each in seen.getcolors(seen.width * seen.height)
            if all(abs(a - b) < 16 for a, b in zip(each, colour, strict=True))
        )

    with settings(isolated_home) as (app, port, page):
        kind = page.context.browser.browser_type
        rules = f"--host-resolver-rules=MAP {host} 127.0.0.1"
        try:
            tablet = kind.launch(channel="chrome", args=[rules])
        except playwright.Error:
            pytest.skip("needs a browser with H.264 (Google Chrome; Chromium has none)")
        # (its window's own bars above the screen's edge)
        window = kind.launch(
            headless=False, args=["--window-size=640,560", "--window-position=0,-90"]
        )
        window.new_context(no_viewport=True).new_page().set_content(DESKTOP)
        with a_phone({"width": 640, "height": 416}, browser=tablet) as phone:
            page.locator("#phones").get_by_role("button", name="Show the code").click()
            phone.goto(f"http://{host}:{port}/#{code_of(page)}")
            phone.locator("#go").tap()
            until(phone, lambda: phone.locator("#panel").is_visible(), "no picture", 20)
            assert not has(blue)
            show = {"action": "show", "source": {"kind": "monitor", "id": "screen"}}
            app._asked("api/mirror", show)
            until(phone, lambda: has(blue) > 640 * 416 * 2, "no desktop", 30)
            assert has(yellow) > 5000
            stream = phone.locator("#stream > *")
            assert stream.evaluate("(e) => e.tagName") == ("CANVAS" if trusted else "VIDEO")
            app._asked("api/mirror", {"action": "stop"})
            until(phone, lambda: not has(blue), "the theme does not come back", 20)
            until(phone, lambda: stream.count() == 0, "the stream is still there")
            until(phone, lambda: not programs_of(app.process.pid, "encode"), "it goes on")
        window.close()
        tablet.close()


def test_what_may_keep_a_phone_away_is_said_when_none_comes(isolated_home, adapters):
    def nobody(route, request):
        answer = route.fetch()
        told = answer.json()
        if told.get("pairing"):
            told["pairing"]["nobody"] = True  # (as after a minute)
        route.fulfill(response=answer, json=told)

    with settings(isolated_home) as (_, port, page):
        card = page.locator("#phones")
        card.get_by_role("button", name="Show the code").click()
        expect(card.locator("[data-pairing]")).to_be_visible()
        expect(card.locator(".phone-hints")).to_have_count(0)
        page.route("**/api/phones", nobody)
        hints = card.locator(".phone-hints")
        expect(hints).to_contain_text("guest Wi-Fi", timeout=5000)
        expect(hints).to_contain_text(f"sudo ufw allow {port}/tcp")
        expect(hints).to_contain_text("another one above")
        card.get_by_role("button", name="Cancel").click()
        expect(card.locator("[data-pairing]")).to_have_count(0)
        waits_for(page, lambda: not listens(port))


def test_a_port_that_is_taken_is_said_and_can_be_changed(isolated_home, adapters):
    with settings(isolated_home, allow=()) as (_, port, page), socket.socket() as other:
        other.bind(("", port))
        other.listen()
        card = page.locator("#phones")
        card.get_by_role("button", name="Show the code").click()
        expect(card.locator(".note.error")).to_contain_text(f"Port {port} cannot be used")
        free = free_port()
        field = card.locator("input.phone-port")
        field.fill(str(free))
        field.press("Enter")
        expect(card.locator("[data-url]")).to_contain_text(f":{free}/")
        expect(card.locator(".note.error")).to_have_count(0)
        assert listens(free) and phones_table()["port"] == free


def test_there_is_room_for_as_many_as_config_toml_takes(isolated_home, adapters):
    three = '[device]\nmodel = "turing-3.5"\n' + '[[panels]]\ndriver = "virtual"\n' * 3
    with settings(isolated_home, three) as (_, port, page):
        card = page.locator("#phones")
        expect(card).to_contain_text("at most 4 panels at once")
        expect(card.get_by_role("button", name="Show the code")).to_be_disabled()
        assert not listens(port)


def test_who_has_no_panel_is_shown_the_way(app_url, isolated_home):  # noqa: F811
    """On a first start and in what needs attention: a phone can be the panel."""
    app = app_answer()
    app["panel"].update(state="waiting", target="", on_panel=False)

    def waiting(route, _):
        route.fulfill(content_type="application/json", body=json.dumps(app))

    with browser_page(app_url, "home", routes={"**/api/app": waiting}, allow=PICTURE) as page:
        page.locator("[data-use-phone]").click()
        page.wait_for_function("location.hash === '#/settings/panel/phones'")
        # (this server runs no panel: said, and no button that does nothing)
        expect(page.locator("#phones")).to_contain_text("has to run in the background")
        page.evaluate("location.hash = '#/settings/overview'")
        item = page.locator('[data-health="no-panel"]')
        item.get_by_role("button", name="Use a phone or tablet").click()
        page.wait_for_function("location.hash === '#/settings/panel/phones'")
