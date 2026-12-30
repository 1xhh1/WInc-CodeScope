"""Offline end-to-end checks of Git delivery, with no credentials or external remotes."""
import argparse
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
        clone = base / ("clone-" + channel)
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
