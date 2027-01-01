"""Include the runtime SVGs that Winc 0.4.0's manifest-based packer skips."""
import json
from pathlib import Path
import re
import sys
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo


def add_icons(folder, archive):
    icons = folder / "icons"
    if icons.is_symlink() or icons.resolve().parent != folder.resolve():
        raise ValueError("Invalid plugin icon directory")
    files = sorted(icons.glob("*.svg"))
    src = Path(__file__).resolve().parents[1] / "src"
    source = "\n".join(p.read_text(encoding="utf8") for p in [src / "ui.rs", *(src / "ui").rglob("*.rs")])
    required = set(re.findall(r'"(icons/[^"]+\.svg)"', source))
    manifest = json.loads((folder / "plugin.json").read_text(encoding="utf8"))
    for group in ("buttons", "pages", "fileIcons"):
        for item in manifest.get("contributes", {}).get(group, []):
            icon = item.get("icon") if isinstance(item, dict) else None
            if isinstance(icon, str) and not icon.startswith("winc:"):
                required.add(icon)
    if not required or required != {f"icons/{p.name}" for p in files}:
        raise ValueError("Icon set differs from UI sources and plugin.json")
    with ZipFile(archive, "a") as package:
        existing = {name.lower() for name in package.namelist()}
        for path in files:
            if path.is_symlink() or not path.is_file() or not re.fullmatch(r"[a-z0-9-]+\.svg", path.name):
                raise ValueError(path)
            name = f"icons/{path.name}"
            if name in existing:
                if package.read(name) != path.read_bytes():
                    raise ValueError(f"Mismatched icon {name}")
                continue
            entry = ZipInfo(name)
            entry.create_system = 3
            entry.external_attr = 0o100644 << 16
            package.writestr(entry, path.read_bytes(), compress_type=ZIP_DEFLATED)
    print(f"Included {len(files)} runtime SVG icons")


if __name__ == "__main__":
    add_icons(Path(sys.argv[1]), Path(sys.argv[2]))
