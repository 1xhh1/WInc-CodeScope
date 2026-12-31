"""Create a source-only archive. Exclude build results, caches and local tools."""
from pathlib import Path
import sys
from zipfile import ZIP_DEFLATED, ZipFile


def pack(target):
    root = Path(__file__).resolve().parents[1]
    patterns = (
        ".gitignore", "Cargo.toml", "Cargo.lock", "README.md", "build.ps1",
        ".github/workflows/*.yml", "tools/*.py", "src/**/*.rs", "tests/*.py", "tests/host/*.rs", "tests/host/*.patch", "docs/*.md", "demo/Cargo.*", "demo/src/*.rs",
        "demo/macros/app/*.c", "demo/macros/include/*.h",
        "plugins/codescope/icons/*.svg", "plugins/codescope/plugin.json", "plugins/codescope/OVERVIEW*.md", "plugins/codescope/CHANGELOG*.md", "plugins/codescope/locales/*.json",
        "plugins/codescope/LICENSES-THIRD-PARTY.txt",
    )
    files = {f"CodeScope/{p.relative_to(root).as_posix()}": p
             for pattern in patterns for p in root.glob(pattern) if p.is_file()}
    with ZipFile(target, "w", compression=ZIP_DEFLATED, compresslevel=9) as archive:
        for name, path in sorted(files.items()):
            archive.write(path, name)
    with ZipFile(target) as archive:
        assert set(archive.namelist()) == set(files)
        for name, path in files.items():
            assert archive.read(name) == path.read_bytes(), name
    print(f"Verified {len(files)} source entries")


if __name__ == "__main__":
    pack(Path(sys.argv[1]))
