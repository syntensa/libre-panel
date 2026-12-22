"""Make the program of the website's page that reads USB captures (site/capture).

    python tools/web_capture.py [--out site/capture/program.js] [--check]

The page drops a capture into rust/usbtrace, the same reader as ``libre-panel usb-capture``,
built as plain WebAssembly (rust/web/capture, docs/WEBSITE.md). The page may open no connection,
not even to its own site, so the program does not lie beside it as a .wasm to be fetched: it is
packed (gzip) and written as text into a script, which the page loads before any file is chosen.

It needs the Rust target wasm32-unknown-unknown (``rustup target add wasm32-unknown-unknown``)
and nothing else. The file is kept in the repository, as the live panel's are, and made anew
where the reader or the catalog of the panels changed: it names what it was made of, and
``--check`` says whether that is still so (without building anything).
"""

from __future__ import annotations

import argparse
import base64
import gzip
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CRATE = ROOT / "rust" / "web" / "capture"
PROGRAM = ROOT / "site" / "capture" / "program.js"
TARGET = "wasm32-unknown-unknown"


def sources() -> list[Path]:
    """What the program is made of: the reader, its web side, and the app's catalog in it."""
    crates = [ROOT / "rust" / "usbtrace", CRATE]
    files = [path for crate in crates for path in (crate / "src").rglob("*.rs")]
    files += [crate / "Cargo.toml" for crate in crates]
    return sorted([*files, ROOT / "rust" / "devices" / "src" / "table.rs"])


def made_of() -> str:
    """One number for all of them: another where any of them changed."""
    whole = hashlib.sha256()
    for path in sources():
        # (a checkout on Windows may have other line ends: the same source)
        text = path.read_bytes().replace(b"\r\n", b"\n")
        whole.update(f"{path.relative_to(ROOT).as_posix()} {len(text)}\n".encode())
        whole.update(text)
    return whole.hexdigest()


def build() -> bytes:
    """The program: cargo's, for a browser."""
    command = ["cargo", "build", "--release", "--locked", "--target", TARGET]
    # (where this folder is on this computer is nobody's business: the same program anywhere)
    flags = f"{os.environ.get('RUSTFLAGS', '')} --remap-path-prefix={ROOT}=.".strip()
    env = {**os.environ, "CARGO_INCREMENTAL": "0", "RUSTFLAGS": flags}
    done = subprocess.run([*command, "--message-format", "json"], cwd=CRATE, env=env,
                          stdout=subprocess.PIPE, encoding="utf-8")  # fmt: skip
    if done.returncode:
        raise SystemExit(f"{' '.join(command)} failed")
    for line in done.stdout.splitlines():
        for name in json.loads(line).get("filenames", []):
            if name.endswith(".wasm"):
                return Path(name).read_bytes()
    raise SystemExit("cargo made no .wasm")


def script(program: bytes, made: str) -> str:
    # (the same bytes give the same file: no time and no name in the packing's head)
    text = base64.b64encode(gzip.compress(program, 9, mtime=0)).decode("ascii")
    return (
        "// The reader of USB captures (rust/usbtrace): WebAssembly, packed and written as text.\n"
        f"// Made by tools/web_capture.py: {len(program)} bytes; do not change it by hand.\n"
        f"// Of the sources {made}\n"
        f'window.captureProgram = "{text}";\n'
    )


def stands(out: Path) -> bool:
    """Whether the file was made of the sources as they are now."""
    if not out.is_file():
        return False
    found = re.search(r"^// Of the sources (\w+)$", out.read_text(encoding="utf-8"), re.M)
    return bool(found) and found[1] == made_of()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=PROGRAM, help="the script to write")
    parser.add_argument("--check", action="store_true", help="only say whether it is up to date")
    args = parser.parse_args(argv)
    if args.check:
        fresh = stands(args.out)
        print(f"{args.out.name} is {'up to date' if fresh else 'made of other sources'}")
        return 0 if fresh else 1
    program = build()
    text = script(program, made_of())
    args.out.write_text(text, encoding="utf-8", newline="\n")
    print(f"{args.out}: {len(program)} bytes of program, {len(text)} of script")
    return 0


if __name__ == "__main__":
    sys.exit(main())
