"""Offline end-to-end checks of Git delivery, with no credentials or external remotes."""
import argparse
import hashlib
from zipfile import ZipFile
from pathlib import Path
import subprocess
import sys
import tempfile
import shutil
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import distribute as d


def rejected(op):
    try:
        op()
    except ValueError:
        return
    raise AssertionError("bad release accepted")


def exercise(base, args):
    dist = d.ROOT / "dist"
    assert d.check_tag("v" + args.version) == args.version
    rejected(lambda: d.check_tag("v" + args.version + ".1"))
    d.verify_release(dist, args.version)
    assert list(d.CHANNELS) == ["colors", "lite"]
    assert d.archive_name("1.4.1", "lite") == "xhh.codescope-1.4.1-windows-x64.zip"
    assert d.archive_name(args.version, "lite").endswith("-lite-windows-x64.zip")
    default = d.archive_name(args.version, "colors")
    assert default.endswith("-editor-colors-windows-x64.zip")
    for name in ["README.md", "docs/updates.md"]:
        text = (d.ROOT / name).read_text(encoding="utf8")
        assert text.index("https://github.com/1xhh1/CodeScope-colors.git") < text.index("https://github.com/1xhh1/CodeScope-lite.git")
    assert f"/releases/download/v{args.version}/{default}" in (d.ROOT / "README.md").read_text(encoding="utf8")
    notes = (d.ROOT / ".github/workflows/release.yml").read_text(encoding="utf8").split("$notes = ", 1)[1]
    assert notes.index("$env:COLORS.git") < notes.index("$env:LITE.git")
    assert "xhh.codescope-$env:VERSION-editor-colors-windows-x64.zip" in notes
    for channel in d.CHANNELS:
        subprocess.run(["git", "init", "-q", "-b", "main", base / channel], check=True)
    if args.old:
        d.stage(dist, args.old, base)
        for channel in d.CHANNELS:
            d.git(base / channel, "tag", "previous")
    d.stage(dist, args.version, base)
    commits = [d.git(base / c, "rev-parse", "HEAD") for c in d.CHANNELS]
    d.stage(dist, args.version, base)
    assert commits == [d.git(base / c, "rev-parse", "HEAD") for c in d.CHANNELS]
    if args.old:
        rejected(lambda: d.stage(dist, args.old, base))
    for channel in d.CHANNELS:
        clone = base / "fresh" / channel
        subprocess.run(["git", "clone", "-q", "--depth=1", "--single-branch", "--no-tags",
                        "--no-recurse-submodules", (base / channel).as_uri(), clone], check=True)
        plugin = clone / d.PLUGIN
        subprocess.run([args.winc, "plugin", "check", plugin], check=True)
        subprocess.run([sys.executable, d.ROOT / "tests/macro_smoke.py", "--exe", plugin / "codescope.exe",
                        *(["--editor"] if channel == "colors" else [])], check=True)
        wrong = "lite" if channel == "colors" else "colors"
        package = dist / d.archive_name(args.version, channel)
        rejected(lambda: d.unpack(package, args.version, wrong, base / "bad"))
        bad = base / package.name
        shutil.copyfile(package, bad)
        Path(str(bad) + ".sha256").write_text("0" * 64 + "  " + bad.name)
        rejected(lambda: d.verify_zip(bad))
    d.verify_release(dist, args.version, base / "fresh")
    # A valid digest alone must not permit replacing an existing version.
    retry = base / "retry"
    retry.mkdir()
    for channel in d.CHANNELS:
        package = dist / d.archive_name(args.version, channel)
        other = retry / package.name
        with ZipFile(package) as src, ZipFile(other, "w") as dest:
            for name in src.namelist():
                data = src.read(name)
                if channel == "colors" and name == "OVERVIEW.md":
                    data += b"changed"
                dest.writestr(name, data)
        Path(str(other) + ".sha256").write_text(hashlib.sha256(other.read_bytes()).hexdigest() + "  " + other.name)
    rejected(lambda: d.stage(retry, args.version, base))
    assert commits == [d.git(base / c, "rev-parse", "HEAD") for c in d.CHANNELS]
    print("Both Git channels installed and exercised, retries and rejection checks passed")


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("version")
    p.add_argument("--winc", type=Path, required=True)
    p.add_argument("--old")
    p.add_argument("--fixture", type=Path)
    a = p.parse_args()
    if a.fixture:
        a.fixture.mkdir(parents=True)
        exercise(a.fixture.resolve(), a)
    else:
        with tempfile.TemporaryDirectory() as tmp:
            exercise(Path(tmp), a)
