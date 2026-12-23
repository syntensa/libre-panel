"""Start → Themes → "Design with your AI assistant" in a real browser, in a made-up home folder:
what it says before anything is done, one click in and one click out again, and the way by hand;
skipped without Playwright or Chromium. (What the clicks write: test_rust_mcp.py.)"""

import json
import os
import re

import pytest

pytest.importorskip("playwright.sync_api")

from playwright.sync_api import expect  # noqa: E402
from test_app_browser import (  # noqa: E402, F401
    app_url,
    browser_page,
    choose_theme,
)

SECTION = re.compile("^Design with your AI assistant.*Tell Claude Code")  # (not the way to it)


@pytest.fixture
def person(tmp_path, monkeypatch, isolated_home):
    """A home folder with Claude Desktop in it and neither Claude Code nor Codex, for the app's
    program too (it starts with the first page; its settings' folder is _rust_env's)."""
    user = tmp_path / "user"
    roaming = user / "roaming" if os.name == "nt" else isolated_home / "xdg"
    (roaming / "Claude").mkdir(parents=True)
    empty = tmp_path / "no-programs"
    empty.mkdir()
    for name, folder in {
        "HOME": user, "USERPROFILE": user, "APPDATA": roaming, "LOCALAPPDATA": user / "local",
        "CODEX_HOME": user / ".codex", "PATH": empty,
    }.items():  # fmt: skip
        monkeypatch.setenv(name, str(folder))
    monkeypatch.delenv("CLAUDE_CONFIG_DIR", raising=False)
    return roaming / "Claude" / "claude_desktop_config.json"


def row(page, program):
    return page.locator(f"[data-assistant='{program}']")


def test_one_click_in_and_one_click_out_again(person, app_url, isolated_home):  # noqa: F811
    """Closed, it looks for nothing; open, it says what goes to whom before any button; Claude
    Desktop, which is here, is set up with a click, and its file is as it was after Remove."""
    choose_theme(isolated_home, "lumen")
    own = '{"mcpServers": {"files": {"command": "npx"}}}'
    person.write_text(own, encoding="utf-8")
    asked = []
    with browser_page(app_url, "home/themes") as page:
        page.on("request", lambda r: asked.append(r.url) if "/api/assistants" in r.url else None)
        toggle = page.get_by_role("button", name=SECTION)
        expect(toggle).to_have_attribute("aria-expanded", "false")
        assert asked == []
        toggle.click()
        section = page.locator(".assistant-section")
        expect(section).to_contain_text("Libre Panel contains no AI and sends nothing itself.")
        expect(section).to_contain_text("go to the maker of your assistant")
        desktop = row(page, "desktop")
        expect(desktop).to_contain_text("Not set up yet")
        for missing in ("claude", "codex"):
            expect(row(page, missing)).to_contain_text("Not found on this PC")
            expect(row(page, missing).get_by_role("button", name="Set up")).to_have_count(0)
        assert person.read_text(encoding="utf-8") == own  # (looking writes nothing)

        desktop.get_by_role("button", name="Set up").click()
        expect(desktop).to_contain_text("Knows Libre Panel's tools")
        expect(page.locator(".toast")).to_contain_text("once you quit it and start it again")
        servers = json.loads(person.read_text(encoding="utf-8"))["mcpServers"]
        assert servers["libre-panel"]["args"] == ["mcp"] and servers["files"] == {"command": "npx"}

        desktop.get_by_role("button", name="Remove").click()
        expect(desktop).to_contain_text("Not set up yet")
        assert json.loads(person.read_text(encoding="utf-8")) == json.loads(own)


def test_the_way_by_hand_and_the_address(person, app_url, isolated_home):  # noqa: F811
    """The address opens the section; under "Do it by hand" stand the command for a program
    that is not here and the entry for one with a file."""
    choose_theme(isolated_home, "lumen")
    with browser_page(app_url, "home/themes/your-assistant") as page:
        expect(page.get_by_role("button", name=SECTION)).to_have_attribute("aria-expanded", "true")
        claude = row(page, "claude")
        claude.get_by_text("Do it by hand").click()
        lines = claude.locator(".command")
        expect(lines.first).to_contain_text(re.compile(r"^claude mcp add .* -- .* mcp$"))
        expect(lines.last).to_have_text("claude mcp remove --scope user libre-panel")
        desktop = row(page, "desktop")
        desktop.get_by_text("Do it by hand").click()
        entry = json.loads(desktop.locator(".command").text_content())
        assert entry["mcpServers"]["libre-panel"]["args"] == ["mcp"]
        expect(desktop).to_contain_text(str(person))
        # in the app's smallest window the long command breaks: nothing reaches past its card
        page.set_viewport_size({"width": 960, "height": 700})
        past = page.locator(".assistant-row").evaluate_all(
            """(rows) => rows.flatMap((row) => [...row.querySelectorAll("*")].filter((el) =>
                el.getBoundingClientRect().right > row.getBoundingClientRect().right + 0.5
                || el.scrollWidth > el.clientWidth + 1 && el.matches(".command")).length)"""
        )
        assert past == [0, 0, 0]


def test_the_page_of_themes_leads_to_it_from_its_top(person, app_url, isolated_home):  # noqa: F811
    """The section is below every theme: a button at the top opens it and brings it into view,
    also a second time, when the address names it already."""
    choose_theme(isolated_home, "lumen")
    with browser_page(app_url, "home/themes") as page:
        section = page.locator(".assistant-section")
        expect(section).not_to_be_in_viewport()
        way = page.locator(".start-head").get_by_role(
            "button", name="Design with your AI assistant"
        )
        way.click()
        expect(section.locator(".assistant-row").first).to_be_in_viewport()
        way.scroll_into_view_if_needed()
        expect(section).not_to_be_in_viewport()
        way.click()
        expect(section).to_be_in_viewport()
