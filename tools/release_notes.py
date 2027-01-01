"""Render the current Winc changelog entry for GitHub Releases."""
import argparse
from pathlib import Path
import re

from distribute import PLUGIN, ROOT, archive_name, check_tag, require, version_number


def render(text, version, repo, colors, lite):
    for slug in (repo, colors, lite):
        require(re.fullmatch(r"[\w-]+/[\w.-]+", slug, re.ASCII), "invalid repository")
    require(len({s.lower() for s in (repo, colors, lite)}) == 3, "expected separate channels")

    entries = re.split(r"^## +", text, flags=re.MULTILINE)[1:]
    require(len(entries) >= 2, "expected the current and previous changelog entries")
    heading, _, notes = entries[0].partition("\n")
    current, _, title = heading.partition(" · ")
    require(current == version and title.strip(), "first changelog entry must be ## VERSION · title")
    previous = entries[1].partition("\n")[0].partition(" ")[0]
    require(version_number(previous) < version_number(version), "invalid previous version")
    notes = notes.strip()
    require(re.search(r"^### .+", notes, re.MULTILINE) and re.search(r"^- .+", notes, re.MULTILINE),
            "use a section heading and at least one change in the changelog")
    notes = re.sub(r"^### ", "## ", notes, flags=re.MULTILINE)
    base = f"https://github.com/{repo}"
    download = f"{base}/releases/download/v{version}/{archive_name(version, 'colors')}"
    body = f"""{notes}

## 📦 安装与更新

- **已订阅 Git 源**　在 Winc「设置 → 插件」点击「更新」。已有轻量版订阅会保留。
- **首次安装**　推荐编辑器着色版，可在编辑器里灰显无效的条件分支。在「从 Git 地址安装」粘贴 `https://github.com/{colors}.git`。
- **离线安装**　[下载编辑器着色版 ZIP · Windows x64]({download})。单独安装 ZIP 不会登记 Git 更新源。

[完整变更 v{previous} → v{version}]({base}/compare/v{previous}...v{version}) · [安装指南]({base}/blob/v{version}/docs/updates.md) · [轻量版源](https://github.com/{lite}.git)
"""
    return f"CodeScope {version} · {title.strip()}", body


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("tag")
    parser.add_argument("repo")
    parser.add_argument("colors")
    parser.add_argument("lite")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    version = check_tag(args.tag)
    title, body = render((ROOT / PLUGIN / "CHANGELOG.md").read_text(encoding="utf-8"),
                         version, args.repo, args.colors, args.lite)
    args.output.mkdir(parents=True, exist_ok=True)
    (args.output / "title.txt").write_text(title, encoding="utf-8")
    (args.output / "notes.md").write_text(body, encoding="utf-8", newline="\n")
