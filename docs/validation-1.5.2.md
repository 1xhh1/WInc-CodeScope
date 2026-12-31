# CodeScope 1.5.2 验收记录

2026 年 12 月 31 日，Windows x64，Winc 0.4.0。本版补齐插件内更新日志，使 Winc 插件详情与 Git 更新确认能够显示版本迭代内容；阅读、跳转、调用图和索引功能与 1.5.1 相同。

## 本版改动

- 打包 `CHANGELOG.md`，包含 1.2.0 至 1.5.2 的版本改动摘要。Winc 0.4.0 读取该文件后会在已安装插件详情的文档按钮中提供「更新日志」，Git 更新确认也可打开该内容。
- 中英文概览页新增「最近版本更新 / Recent changes」，说明 1.5.2、1.5.1、1.5.0、1.4.1、1.4.0 和 1.3.0 的迭代要点。
- 打包允许列表、解压校验和源归档同步包含 `CHANGELOG.md`。

## 本地验证

- 完整构建与打包通过，两个安装包均包含 `CHANGELOG.md` 和 43 个运行时 SVG。
- Rust 单元测试、格式、Clippy、两版 Winc 插件校验和全部进程 smoke 通过（发布时以构建输出为准）。
- 生成并校验 `CodeScope-1.5.2-source.zip`、`xhh.codescope-1.5.2-editor-colors-windows-x64.zip`、`xhh.codescope-1.5.2-lite-windows-x64.zip` 及各自 SHA-256。
