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
CHANNELS = {"colors": "-editor-colors", "lite": "-lite"}
FILES = {"CHANGELOG.md", "LICENSES-THIRD-PARTY.txt", "OVERVIEW.md", "OVERVIEW.zh.md", "codescope.exe",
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
    require(manifest((ROOT / PLUGIN / "plugin.json").read_bytes(), "colors") == version,
            "the default plugin must use editor colors")
    return version


def archive_name(version, channel):
    # Upgrades from older releases still need the original unsuffixed lite ZIP.
    suffix = "" if channel == "lite" and version_number(version) < (1, 5, 0) else CHANNELS[channel]
    return f"xhh.codescope-{version}{suffix}-windows-x64.zip"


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
            and len(spec["permissions"]) == 2
            and {"kind": "file", "scope": "workspace"} in spec["permissions"]
            and [(p["command"], p.get("args", [])) for p in spec["permissions"]
                 if p["kind"] == "process"] == [(command, suffix)], f"wrong channel or ID for {channel}")
    return spec["version"]


def unpack(path, version, channel, dest):
    verify_zip(path)
    with ZipFile(path) as z:
        names = z.namelist()
        icons = {n for n in names if re.fullmatch(r"icons/[a-z0-9_-]+\.svg", n)}
        files = FILES if version_number(version) >= (1, 5, 2) else FILES - {"CHANGELOG.md"}
        require(icons and set(names) == files | icons and len(set(names)) == len(names),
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


def verify_release(dist, version, base=None):
    """Compare release archives with the checkout and optional Git channels."""
    source = dist / f"CodeScope-{version}-source.zip"
    verify_zip(source)
    with ZipFile(source) as z:
        entries = z.namelist()
        require(len(entries) == len(set(entries)) and not any(n.lower().endswith(".exe") for n in entries),
                "duplicate sources or binary in source archive")
        tracked = git(ROOT, "ls-files", "-z").strip("\0").split("\0")
        require(set(entries) == {"CodeScope/" + p for p in tracked}, "source file set mismatch")
        for path in tracked:
            require(z.read("CodeScope/" + path).replace(b"\r\n", b"\n")
                    == (ROOT / path).read_bytes().replace(b"\r\n", b"\n"), f"wrong source: {path}")
        icons = {p.removeprefix("CodeScope/plugins/codescope/") for p in entries
                 if p.startswith("CodeScope/plugins/codescope/icons/")}
    binary = None
    for channel in CHANNELS:
        path = dist / archive_name(version, channel)
        verify_zip(path)
        with ZipFile(path) as z:
            names = z.namelist()
            require(len(names) == len(set(names)) and set(names) == FILES | icons and icons, "asset mismatch")
            require(manifest(z.read("plugin.json"), channel) == version, "mismatched release")
            if channel == "colors":
                require(json.loads(z.read("plugin.json")) == json.loads((ROOT / PLUGIN / "plugin.json").read_bytes()),
                        "recommended ZIP differs from the default manifest")
            data = z.read("codescope.exe")
            require(data.startswith(b"MZ") and (binary is None or data == binary), "binary mismatch")
            binary = data
            if base is None:
                continue
            repo = (base / channel).resolve()
            require(git(repo, "branch", "--show-current") == "main" and not git(repo, "status", "--porcelain"),
                    "expected a clean main checkout")
            tracked = set(git(repo, "ls-tree", "-r", "--name-only", "HEAD", "--", "plugins").splitlines())
            require(tracked == {f"{PLUGIN.as_posix()}/{n}" for n in names}, f"wrong tracked files in {channel}")
            require(not (repo / "plugin.json").exists(), "another plugin at repository root")
            exe = (PLUGIN / "codescope.exe").as_posix()
            require(git(repo, "check-attr", "filter", "--", exe).endswith(": unset"), "unexpected Git filter")
            for name in names:
                require((repo / PLUGIN / name).read_bytes() == z.read(name), f"Git/ZIP mismatch: {channel}/{name}")
            print(channel, "verified", git(repo, "rev-parse", "HEAD"), len(names), "files")
    print("Verified source, both runtime packages and all SHA-256 files for", version)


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
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--checkouts", type=Path)
    action.add_argument("--verify", type=Path, help="Compare Git channels with release assets")
    parser.add_argument("--dist", type=Path, default=ROOT / "dist")
    args = parser.parse_args()
    version = check_tag(args.tag)
    if args.checkouts:
        verify_release(args.dist, version)
        stage(args.dist, version, args.checkouts)
        verify_release(args.dist, version, args.checkouts)
    elif args.verify:
        verify_release(args.dist, version, args.verify)
