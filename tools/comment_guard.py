"""Takes a malware lure out of a comment on an issue (.github/workflows/comment-guard.yml).

Bots answer reports with "fixes": a line to paste into PowerShell that downloads a program and
starts it, or an archive with its password. What they wrote is replaced by a warning, which the
person who asked sees in its place (GitHub has sent them the comment by e-mail already); it stays
in the comment's history for whoever reports the account. Only strangers' comments are looked at
(the workflow says whose), and the comment is read as text and never run.
"""

from __future__ import annotations

import json
import os
import re
import sys
import urllib.request

NOTICE = """\
**Removed automatically.** This comment told readers to download and start a program from an \
unknown place. That is how malware is spread, and nobody from Libre Panel asks for anything like it.

If it reached you by e-mail: please don't do what it says. If you already did: disconnect the PC \
from the internet, run a full scan (Microsoft Defender's *Offline scan*) and change your important \
passwords from another device.
"""

RUNS = r"\b(?:iex|invoke-expression)\b"
FETCHES = (
    r"\b(?:irm|iwr|invoke-restmethod|invoke-webrequest|start-bitstransfer|curl|wget)\b"
    r"|\.\s*download(?:string|file|data)\b"
)
ALONE = re.compile(
    r"\bmshta(?:\.exe)?\s+[\"']?https?:"
    r"|\b(?:powershell|pwsh)(?:\.exe)?\b[^\n]{0,200}\s-e(?:nc|ncodedcommand)?\s+[\"']?[a-z0-9+/=]{24,}"
    r"|\bmsiexec(?:\.exe)?\b[^\n]{0,80}\s[/-]i\s+[\"']?https?:"
    r"|\bcertutil(?:\.exe)?\b[^\n]{0,80}-urlcache\b"
    r"|\bbitsadmin(?:\.exe)?\b[^\n]{0,80}/transfer\b"
)
ARCHIVE = re.compile(
    r"https?://\S+?(?:\.(?:zip|rar|7z|exe|msi|scr)\b|mediafire|mega\.nz|gofile\.io)"
)
PASSWORD = re.compile(r"\b(?:password|passcode|pwd)\s*(?:is\b|[:=])|\bpass\s*[:=]")
# (letters that show nothing, and what PowerShell and cmd leave out: i`e`x, i^e^x)
NOTHING = re.compile(r"[\u00ad\u200b-\u200f\u202a-\u202e\u2060-\u2064\ufeff^]|(?<=\w)`(?=\w)")


def lure(text: str) -> bool:
    """Whether a comment tells its readers to fetch a program from somewhere and start it."""
    text = NOTHING.sub("", text).lower()
    # (what is attached to a comment lies on GitHub's own address: people's logs and pictures)
    text = text.replace("https://github.com/user-attachments/", "")
    if ALONE.search(text) or (ARCHIVE.search(text) and PASSWORD.search(text)):
        return True
    # (both within a few lines: one command, however it is broken up)
    return any(
        re.search(FETCHES, text[max(0, found.start() - 300) : found.end() + 300])
        for found in re.finditer(RUNS, text)
    )


def main() -> int:
    with open(os.environ["GITHUB_EVENT_PATH"], encoding="utf-8") as file:
        comment = json.load(file)["comment"]
    if not lure(comment["body"] or ""):
        print("nothing to take out")
        return 0
    request = urllib.request.Request(
        f"{os.environ['GITHUB_API_URL']}/repos/{os.environ['GITHUB_REPOSITORY']}"
        f"/issues/comments/{int(comment['id'])}",
        json.dumps({"body": NOTICE}).encode(),
        {
            "Authorization": f"Bearer {os.environ['GITHUB_TOKEN']}",
            "Accept": "application/vnd.github+json",
        },
        method="PATCH",
    )
    with urllib.request.urlopen(request, timeout=30) as answer:
        answer.read()
    # (a warning on the run's page, for the maintainer: the account can still be reported)
    print(f"::warning::a lure was taken out of comment {int(comment['id'])}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
