"""Builds and tests Libre Panel's app for Android (docs/ANDROID.md).

    python android/build.py test                 # the plain classes' tests, on this computer
    python android/build.py apk                  # android/build/libre-panel-<version>-debug.apk
    python android/build.py release              # the APK and the bundle for the store

The app is a dozen classes and some resources, with no library in it. So it is built by Android's
own four tools, one after the other, as Gradle's plugin for Android would call them: aapt2 (the
resources), javac, d8 (the classes for Android) and apksigner; bundletool makes the bundle Google
Play takes. That is one file to read, and nothing to bring up to date each year but the numbers
below; the plugin would bring some two hundred jars to check.

It needs Java 17 or newer and the Android SDK (ANDROID_HOME) with the platform and the build tools
named below. What else it takes is downloaded once and held to its SHA-256 (DOWNLOADS). Two builds
of the same commit give the same files, byte by byte: nothing of the time or the computer goes in.

`release` signs with the key in ANDROID_KEYSTORE (a file), its password in
ANDROID_KEYSTORE_PASSWORD. Without them it says so and leaves the files unsigned: such an APK
installs nowhere.
"""

from __future__ import annotations

import argparse
import functools
import hashlib
import http.client
import os
import re
import shutil
import struct
import subprocess
import sys
import time
import tomllib
import urllib.request
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
SITE = ROOT / "site" / "live"
# (the program that draws there, on the phone's page and in the demonstration)
PAGE = ROOT / "data" / "phone"

# The Android the app is made for (targetSdkVersion in the manifest): its platform and the build
# tools that came with it.
SDK = {36: ("android-36", "36.0.0"), 37: ("android-37.0", "37.0.0")}
JAVA = "17"
# (the package of the class with the resources' numbers: the app's name in the manifest may change
# without a word in the code)
CODE = "librepanel.app"
ANDROID = "{http://schemas.android.com/apk/res/android}"
LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK"
KEY = "libre-panel"  # the key's name in its file

# Maven Central, and Google's copy of it: it turns a runner away now and then (429)
MAVEN = (
    "https://repo1.maven.org/maven2/",
    "https://maven-central.storage-download.googleapis.com/maven2/",
)
AGAIN = (0, 5, 20, 60)  # seconds before each round of asking them
# where each file is found, and its SHA-256
DOWNLOADS = {
    "junit-4.13.2.jar": (
        [f"{maven}junit/junit/4.13.2/junit-4.13.2.jar" for maven in MAVEN],
        "8e495b634469d64fb8acfa3495a065cbacc8a0fff55ce1e31007be4c16dc57d3",
    ),
    "hamcrest-core-1.3.jar": (
        [f"{maven}org/hamcrest/hamcrest-core/1.3/hamcrest-core-1.3.jar" for maven in MAVEN],
        "66fdef91e9739348df7a096aa384a5685f4e875584cce89386a7a47251c4d8e9",
    ),
    "bundletool-all-1.18.3.jar": (
        ["https://github.com/google/bundletool/releases/download/1.18.3/bundletool-all-1.18.3.jar"],
        "a099cfa1543f55593bc2ed16a70a7c67fe54b1747bb7301f37fdfd6d91028e29",
    ),
}


class Failed(Exception):
    """What went wrong, for the person who builds."""


def run(
    *command: object,
    quiet: bool = False,
    env: dict[str, str] | None = None,
    cwd: Path | None = None,
) -> str:
    done = subprocess.run(
        [str(part) for part in command],
        capture_output=True,
        text=True,
        encoding="utf-8",
        env={**os.environ, **(env or {})},
        cwd=cwd,
    )
    said = "\n".join(
        line
        for line in (done.stdout + done.stderr).splitlines()
        if not line.startswith("Picked up ")  # (Java, where its options come from the system)
    )
    if done.returncode:
        raise Failed(f"{Path(str(command[0])).name}:\n{said}")
    if said and not quiet:
        print(said)
    return done.stdout


# -- what it stands on ----------------------------------------------------------------------------


def fetched(name: str, out: Path) -> Path:
    """A file of DOWNLOADS, downloaded once, from wherever it is to be had (each place is asked
    again after a while); an error where none has the one meant."""
    urls, sha256 = DOWNLOADS[name]
    kept = Path(os.environ.get("LIBRE_PANEL_ANDROID_TOOLS") or out / "tools")
    path = kept / name

    def wrong(file: Path) -> str:
        found = hashlib.sha256(file.read_bytes()).hexdigest()
        if found == sha256:
            return ""
        file.unlink()
        return f"{name} is not the file meant: its SHA-256 is {found}, not {sha256}"

    if path.is_file() and not wrong(path):
        return path
    kept.mkdir(parents=True, exist_ok=True)
    coming = path.with_suffix(".part")
    why = ""
    for pause in AGAIN:
        time.sleep(pause)
        for url in urls:
            print(f"downloading {url}")
            try:
                with urllib.request.urlopen(url, timeout=120) as answer:
                    coming.write_bytes(answer.read())
            except (OSError, http.client.HTTPException) as error:
                why = f"{url}: {error}"
            else:
                why = wrong(coming)
                if not why:
                    coming.replace(path)
                    return path
            print(why)
    raise Failed(why)


class Sdk:
    def __init__(self, target: int):
        home = os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT")
        if not home:
            raise Failed("ANDROID_HOME names no Android SDK")
        platform, tools = SDK[target]
        self.platform = Path(home) / "platforms" / platform
        self.tools = Path(home) / "build-tools" / tools
        self.jar = self.platform / "android.jar"
        for need in (self.jar, self.tools):
            if not need.exists():
                raise Failed(f"the Android SDK has no {need.relative_to(home)}")


def version() -> tuple[str, int]:
    """Libre Panel's version, and the number Android compares: 0.9.12 is 91299, and 0.9.12rc3,
    which comes before it, 91203."""
    text = tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))
    name = text["project"]["version"]
    parts = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(?:rc(\d+))?", name)
    if not parts:
        raise Failed(f"a version this does not know how to count: {name}")
    major, minor, patch = (int(part) for part in parts.groups()[:3])
    candidate = int(parts[4]) if parts[4] else 99
    if max(minor, patch, candidate) > 99 or (parts[4] and candidate == 99):
        raise Failed(f"no room for {name} in the version's number")
    return name, (major * 10000 + minor * 100 + patch) * 100 + candidate


# -- the parts of the app -------------------------------------------------------------------------


def licences() -> str:
    """The licence of the app and those of what it carries, for "Licences" in it."""
    carried = PAGE / "licenses"
    parts = [
        ("Libre Panel", ROOT / "LICENSE"),
        ("Barlow", ROOT / "data" / "fonts" / "OFL-Barlow.txt"),
        ("JetBrains Mono", ROOT / "data" / "fonts" / "OFL-JetBrainsMono.txt"),
        ("FreeType", carried / "LICENSE-freetype.txt"),
        ("FreeType", carried / "FTL-freetype.txt"),
        ("libjpeg-turbo", carried / "LICENSE-libjpeg-turbo.md"),
        ("libjpeg", carried / "README-libjpeg.ijg"),
        ("Libre Panel: notices and credits", ROOT / "NOTICE.md"),
    ]
    text = "".join(
        f"== {name} ==\n\n{path.read_text(encoding='utf-8').strip()}\n\n\n" for name, path in parts
    )
    return "Source: https://github.com/syntensa/libre-panel\n\n\n" + text


def assets(into: Path) -> None:
    """The app's own files: the demonstration with the website's live panel, and the licences."""
    shutil.copytree(HERE / "assets", into)
    live = into / "demo" / "live"
    live.mkdir()
    for name in ("panel.js", "panel.pack.gz"):
        shutil.copyfile(SITE / name, live / name)
    shutil.copyfile(PAGE / "panel.wasm.gz", live / "panel.wasm.gz")
    (into / "licences.txt").write_text(licences(), encoding="utf-8", newline="\n")


def manifest(target: int, into: Path) -> Path:
    """The manifest for this Android. From 17 on the home network has a permission of its own,
    which an app made for an older one is not to name."""
    text = (HERE / "AndroidManifest.xml").read_text(encoding="utf-8")
    now = 'android:targetSdkVersion="36"'
    if text.count(now) != 1:
        raise Failed(f"AndroidManifest.xml has not {now} once")
    text = text.replace(now, f'android:targetSdkVersion="{target}"')
    if target >= 37:
        internet = '    <uses-permission android:name="android.permission.INTERNET" />\n'
        local = internet.replace("android.permission.INTERNET", LOCAL_NETWORK)
        text = text.replace(internet, internet + local)
    path = into / "AndroidManifest.xml"
    path.write_text(text, encoding="utf-8")
    return path


def numbers(manifest_file: Path) -> tuple[str, int]:
    """The app's name and the oldest Android it is for."""
    root = ET.parse(manifest_file).getroot()
    oldest = root.find("uses-sdk").get(ANDROID + "minSdkVersion")
    return root.get("package"), int(oldest)


def compiled(sdk: Sdk, generated: Path, out: Path, oldest: int) -> Path:
    """The classes, held to what the oldest Android has, as Android runs them: classes.dex."""
    classes = out / "classes"
    classes.mkdir()
    sources = [*sorted((HERE / "java").rglob("*.java")), *sorted(generated.rglob("*.java"))]
    run("javac", "--release", JAVA, "-Xlint:all,-options,-classfile", "-Werror", "-encoding",
        "UTF-8", "-g:source,lines", "-cp", sdk.jar, "-d", classes, *sources)  # fmt: skip
    wrong = newer(classes, oldest, sdk.platform / "data" / "api-versions.xml")
    if wrong:
        raise Failed(f"not in Android {oldest} (API), which the app is for:\n" + "\n".join(wrong))
    dex = out / "dex"
    dex.mkdir()
    run(sdk.tools / "d8", "--release", "--min-api", oldest, "--lib", sdk.jar, "--output", dex,
        *sorted(classes.rglob("*.class")))  # fmt: skip
    return dex / "classes.dex"


def linked(sdk: Sdk, target: int, debug: bool, bundle: bool, out: Path) -> tuple[Path, Path, int]:
    """The resources and the assets in a package of Android's (for the bundle in bundletool's own
    form), the class of their numbers, and the oldest Android. All of it from inside ``out``: the
    bundle keeps the path of each file it was made of."""
    shutil.copytree(HERE / "res", out / "res")
    # (before Android 8 the icon is a picture)
    icon = out / "res" / "mipmap-xxxhdpi" / "icon.png"
    icon.parent.mkdir()
    shutil.copyfile(ROOT / "data" / "assets" / "libre-panel.png", icon)
    run(sdk.tools / "aapt2", "compile", "--dir", "res", "-o", "res.zip", cwd=out)
    assets(out / "assets")
    _, oldest = numbers(manifest(target, out))
    name, code = version()
    flags = ["--debug-mode"] if debug else []
    flags += ["--proto-format"] if bundle else []
    run(sdk.tools / "aapt2", "link", "--manifest", "AndroidManifest.xml", "-I", sdk.jar, "-A",
        "assets", "--version-name", name, "--version-code", code, "--custom-package", CODE,
        "--java", "java", *flags, "-o", "linked.zip", "res.zip", cwd=out)  # fmt: skip
    return out / "linked.zip", out / "java", oldest


def add(package: Path, name: str, data: bytes) -> None:
    """A file into a package, as it is and without a date: a computer that packs otherwise would
    give another file."""
    info = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
    info.create_system = 0
    with zipfile.ZipFile(package, "a", zipfile.ZIP_STORED) as file:
        file.writestr(info, data)


# -- what is too new for the oldest Android -------------------------------------------------------


def named(data: bytes) -> tuple[str, set[tuple[str, str]]]:
    """A class file's own name, and what it names elsewhere: (class, "") and (class, member with
    its signature)."""
    at, count = 10, struct.unpack(">H", data[8:10])[0]
    pool: dict[int, tuple[int, object]] = {}
    lengths = {3: 4, 4: 4, 5: 8, 6: 8, 7: 2, 8: 2, 9: 4, 10: 4, 11: 4, 12: 4, 15: 3, 16: 2, 17: 4,
               18: 4, 19: 2, 20: 2}  # fmt: skip
    n = 1
    while n < count:
        kind = data[at]
        if kind == 1:
            length = struct.unpack(">H", data[at + 1 : at + 3])[0]
            pool[n] = (kind, data[at + 3 : at + 3 + length].decode("utf-8", "replace"))
            at += 3 + length
        else:
            length = lengths[kind]
            size = {2: ">H", 4: ">HH"}.get(length)
            told = data[at + 1 : at + 1 + length]
            pool[n] = (kind, struct.unpack(size, told) if size else None)
            at += 1 + length
            n += kind in (5, 6)  # (a long one takes two places)
        n += 1

    def text(number: int) -> str:
        return str(pool[number][1])

    def class_name(number: int) -> str:
        return text(pool[number][1][0])

    found = set()
    for kind, told in pool.values():
        if kind == 7:
            found.add((text(told[0]), ""))
        elif kind in (9, 10, 11):
            name, signature = pool[told[1]][1]
            member = text(name) + (text(signature) if kind != 9 else "")
            found.add((class_name(told[0]), member))
    own = class_name(struct.unpack(">H", data[at + 2 : at + 4])[0])
    return own, found


# Members the list does not know, as they come from a class of Java's that is not public
# (AbstractStringBuilder); each there since the first Android.
UNLISTED = {("java/lang/StringBuilder", "setLength(I)V")}


# What d8 takes apart, so that no Android has to have it: texts put together, short functions.
TAKEN_APART = {
    f"java/lang/invoke/{name}"
    for name in (
        "StringConcatFactory",
        "LambdaMetafactory",
        "MethodHandles",
        "MethodHandles$Lookup",
    )
}


class Versions:
    """Since which Android each class and member is there (the SDK's api-versions.xml)."""

    def __init__(self, path: Path):
        self.classes = {each.get("name"): each for each in ET.parse(path).getroot().iter("class")}

    @staticmethod
    def level(text: str | None, otherwise: int) -> int:
        return int(text.split(".")[0]) if text else otherwise

    @functools.cache  # noqa: B019 (one of it, for one build)
    def since(self, name: str, member: str) -> int | None:
        """None: Android does not have it."""
        if (name, member) in UNLISTED:
            return 1
        found = self.classes.get(name)
        if found is None:
            return None
        own = self.level(found.get("since"), 1)
        if not member:
            return own
        for each in found:
            if each.tag in ("method", "field") and each.get("name") == member:
                return max(own, self.level(each.get("since"), own))
        above = [
            max(own, self.level(each.get("since"), 1), level)
            for each in found
            if each.tag in ("extends", "implements")
            and (level := self.since(each.get("name"), member)) is not None
        ]
        return min(above, default=None)


def newer(classes: Path, oldest: int, versions_file: Path) -> list[str]:
    """What the classes use that the oldest Android does not have. Only a class called SinceNN may
    use what came up to NN: the others ask Build.VERSION.SDK_INT and leave it to that one."""
    versions = Versions(versions_file)
    wrong = []
    files = sorted(classes.rglob("*.class"))
    ours = {path.relative_to(classes).with_suffix("").as_posix() for path in files}
    for path in files:
        own, found = named(path.read_bytes())
        level = re.fullmatch(r"Since(\d+)(\$.*)?", own.rpartition("/")[2])
        most = int(level[1]) if level else oldest
        for name, member in sorted(found):
            name = name.lstrip("[")
            if name.startswith("L") and name.endswith(";"):
                name = name[1:-1]
            if len(name) == 1 or name in ours:
                continue
            if name in TAKEN_APART:
                continue
            since = versions.since(name, member)
            if since is None or since > most:
                there = "not in Android" if since is None else f"since API {since}"
                wrong.append(f"  {own}: {name} {member} ({there})")
    return wrong


# -- the commands ---------------------------------------------------------------------------------


def test(out: Path) -> None:
    """The plain classes (librepanel.core) without Android, and their tests."""
    jars = [fetched(name, out) for name in ("junit-4.13.2.jar", "hamcrest-core-1.3.jar")]
    classes = out / "tests"
    shutil.rmtree(classes, ignore_errors=True)
    classes.mkdir(parents=True)
    path = os.pathsep.join(map(str, [classes, *jars]))
    core = sorted((HERE / "java" / "librepanel" / "core").glob("*.java"))
    tests = sorted((HERE / "test").rglob("*.java"))
    run("javac", "--release", JAVA, "-Xlint:all,-options", "-Werror", "-encoding", "UTF-8",
        "-cp", path, "-d", classes, *core, *tests)  # fmt: skip
    names = [
        ".".join(each.relative_to(HERE / "test").with_suffix("").parts)
        for each in tests
        if each.stem.endswith("Test")
    ]
    run("java", "-cp", path, "org.junit.runner.JUnitCore", *names)


def debug_key(out: Path) -> tuple[Path, str]:
    """A key for the builds to try out, made here and good for nothing else."""
    path = out / "debug.keystore"
    if not path.is_file():
        run("keytool", "-genkeypair", "-keystore", path, "-storepass", "android", "-alias", KEY,
            "-dname", "CN=Libre Panel to try out", "-keyalg", "RSA", "-keysize", "2048",
            "-validity", "10000", quiet=True)  # fmt: skip
    return path, "android"


def release_key() -> tuple[Path, str] | None:
    path = os.environ.get("ANDROID_KEYSTORE")
    password = os.environ.get("ANDROID_KEYSTORE_PASSWORD")
    if not path or not password:
        return None
    if not Path(path).is_file():
        raise Failed(f"ANDROID_KEYSTORE names no file: {path}")
    return Path(path), password


def apk(out: Path, target: int, debug: bool) -> Path:
    sdk = Sdk(target)
    work = out / ("debug" if debug else "release")
    shutil.rmtree(work, ignore_errors=True)
    package, generated, oldest = linked(sdk, target, debug, False, work)
    dex = compiled(sdk, generated, work, oldest)
    add(package, "classes.dex", dex.read_bytes())
    key = debug_key(out) if debug else release_key()
    end = "-debug" if debug else "" if key else "-unsigned"
    made = out / f"libre-panel-{version()[0]}{end}.apk"
    made.unlink(missing_ok=True)
    run(sdk.tools / "zipalign", "-f", "4", package, made)
    if key:
        path, password = key
        run(sdk.tools / "apksigner", "sign", "--ks", path, "--ks-key-alias", KEY, "--ks-pass",
            "env:LP_KEY_PASSWORD", "--v4-signing-enabled", "false", made,
            env={"LP_KEY_PASSWORD": password})  # fmt: skip
        run(sdk.tools / "apksigner", "verify", "--min-sdk-version", oldest, made, quiet=True)
    print(f"{made} ({made.stat().st_size} bytes)")
    return made


def bundle(out: Path, target: int) -> Path:
    """The bundle Google Play takes: the same app in the store's own form."""
    sdk = Sdk(target)
    work = out / "bundle"
    shutil.rmtree(work, ignore_errors=True)
    package, generated, oldest = linked(sdk, target, False, True, work)
    dex = compiled(sdk, generated, work, oldest)
    module = work / "base.zip"
    module.touch()
    module.unlink()
    with zipfile.ZipFile(package) as file:
        for name in file.namelist():
            to = "manifest/AndroidManifest.xml" if name == "AndroidManifest.xml" else name
            add(module, to, file.read(name))
    add(module, "dex/classes.dex", dex.read_bytes())
    tool = fetched("bundletool-all-1.18.3.jar", out)
    key = release_key()
    made = out / f"libre-panel-{version()[0]}{'' if key else '-unsigned'}.aab"
    made.unlink(missing_ok=True)
    run("java", "-jar", tool, "build-bundle", f"--modules={module}", f"--output={made}")
    run("java", "-jar", tool, "validate", f"--bundle={made}", quiet=True)
    if key:
        path, password = key
        run("jarsigner", "-keystore", path, "-storepass:env", "LP_KEY_PASSWORD", made, KEY,
            quiet=True, env={"LP_KEY_PASSWORD": password})  # fmt: skip
    print(f"{made} ({made.stat().st_size} bytes)")
    return made


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    parser.add_argument("what", choices=["test", "apk", "release"])
    parser.add_argument("--out", type=Path, default=HERE / "build", help="where to (android/build)")
    parser.add_argument(
        "--target",
        type=int,
        choices=sorted(SDK),
        default=36,
        help="the Android it is made for (36; 37: to try what comes with 17)",
    )
    given = parser.parse_args(argv)
    out = given.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    try:
        if given.what == "test":
            test(out)
        elif given.what == "apk":
            apk(out, given.target, debug=True)
        else:
            if release_key() is None:
                print("no key (ANDROID_KEYSTORE, ANDROID_KEYSTORE_PASSWORD): left unsigned")
            apk(out, given.target, debug=False)
            bundle(out, given.target)
    except Failed as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
