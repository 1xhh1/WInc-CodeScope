"""Stage and verify Winc Git sources. Never push or modify an installed plugin."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tomllib
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
PLUGIN = Path("plugins/codescope")
CHANNELS = {"lite": "", "colors": "-editor-colors"}
FILES = {"LICENSES-THIRD-PARTY.txt", "OVERVIEW.md", "OVERVIEW.zh.md", "codescope.exe",
         "locales/en-US.json", "locales/zh-CN.json", "plugin.json"}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def version_number(version):
    require(re.fullmatch(r"(?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*)){2}", version, re.ASCII), version)
    return tuple(map(int, version.split(".")))


def check_tag(tag):
    version = json.loads((ROOT / PLUGIN / "plugin.json").read_bytes())["version"]
    version_number(version)
    cargo = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
    require(tag == "v" + version == "v" + cargo["version"] and
            [p["version"] for p in lock if p["name"] == "codescope"] == [version], "version mismatch")
    return version


def archive_name(version, channel):
    return f"xhh.codescope-{version}{CHANNELS[channel]}-windows-x64.zip"


def verify_zip(path):
    want = hashlib.sha256(path.read_bytes()).hexdigest() + "  " + path.name
    require(Path(str(path) + ".sha256").read_text("ascii").strip() == want, f"bad checksum {path}")


def manifest(data, channel):
    spec = json.loads(data)
    suffix = ["--editor-colors"] if channel == "colors" else []
    command = "${plugin:dir}/codescope.exe"
    require(spec["id"] == "lh.codescope" and spec["platforms"] == ["windows"]
            and spec["main"]["command"]["windows"] == " ".join([command] + suffix)
            and spec["main"].get("documents", []) == (["c", "cpp"] if suffix else [])
            and [(p["command"], p.get("args", [])) for p in spec["permissions"]
                 if p["kind"] == "process"] == [(command, suffix)], f"wrong channel or ID for {channel}")
    return spec["version"]


def unpack(path, version, channel, dest):
    verify_zip(path)
    with ZipFile(path) as z:
        names = z.namelist()
        icons = {n for n in names if re.fullmatch(r"icons/[a-z0-9_-]+\.svg", n)}
        require(icons and set(names) == FILES | icons and len(set(names)) == len(names),
                "unexpected or missing files")
        require(manifest(z.read("plugin.json"), channel) == version, "wrong version")
        for locale in ("en-US", "zh-CN"):
            require(json.loads(z.read(f"locales/{locale}.json")), "missing translations")
        exe = z.read("codescope.exe")
        require(exe[:2] == b"MZ" and len(exe) > 1024, "missing Windows binary")
        offset = struct.unpack_from("<I", exe, 60)[0]
        require(exe[offset:offset+6] == b"PE\x00\x00\x64\x86", "expected x64 PE")
        for name in names:
            target = dest / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(z.read(name))


def git(repo, *args):
    return subprocess.check_output(["git", "-C", repo, *args], text=True).strip()


def stage(dist, version, base):
    """Validate BOTH dedicated main checkouts before staging either upgrade."""
    import tempfile
    target = version_number(version)
    with tempfile.TemporaryDirectory() as tmp:
        pending = []
        for channel in CHANNELS:
            repo = (base / channel).resolve()
            require(Path(git(repo, "rev-parse", "--show-toplevel")).resolve() == repo
                    and git(repo, "branch", "--show-current") == "main"
                    and not git(repo, "status", "--porcelain"), f"need clean main checkout {repo}")
            src, folder = Path(tmp) / channel, repo / PLUGIN
            unpack(dist / archive_name(version, channel), version, channel, src)
            require(not (repo / "plugins").is_symlink() and not folder.is_symlink(), "unsafe target")
            if folder.exists():
                current = version_number(manifest((folder / "plugin.json").read_bytes(), channel))
                require(target >= current, "downgrade refused")
                if target == current:
                    def files(root):
                        return {p.relative_to(root): p.read_bytes() for p in root.rglob("*") if p.is_file()}
                    require(files(src) == files(folder), "changed content requires new version")
                    continue
            pending.append((repo, src, folder))
        for repo, src, folder in pending:
            if folder.exists():
                shutil.rmtree(folder)
            shutil.copytree(src, folder)
            (repo / ".gitattributes").write_text("plugins/** -text -filter\n", encoding="ascii")
            git(repo, "add", "-f", "--", ".gitattributes", PLUGIN.as_posix())
            git(repo, "-c", "user.name=github-actions[bot]", "-c",
                "user.email=41898282+github-actions[bot]@users.noreply.github.com",
                "-c", "commit.gpgsign=false", "commit", "-m", f"CodeScope {version} ({repo.name})")
            print(repo.name, git(repo, "rev-parse", "HEAD"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("tag")
    parser.add_argument("--checkouts", type=Path)
    parser.add_argument("--dist", type=Path, default=ROOT / "dist")
    args = parser.parse_args()
    version = check_tag(args.tag)
    if args.checkouts:
        verify_zip(args.dist / f"CodeScope-{version}-source.zip")
        stage(args.dist, version, args.checkouts)
