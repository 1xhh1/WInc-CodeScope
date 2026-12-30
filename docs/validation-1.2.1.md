# CodeScope 1.2.1 验收记录

2026 年 12 月 30 日，Windows x64，Winc 0.4.0。本版用于验证 Git 分发渠道的更新提示，功能与 1.2.0 相同，仅升级清单、Cargo 和说明版本号。

## 本地验证

- `./build.ps1 -Winc ../winc.exe` 通过：76 项 Rust 测试、格式、Clippy、两版打包和全部进程 smoke。
- 生成并校验 `CodeScope-1.2.1-source.zip`、`xhh.codescope-1.2.1-windows-x64.zip` 和 `xhh.codescope-1.2.1-editor-colors-windows-x64.zip` 及各自 SHA-256。

## 发布验证

- 推送 `v1.2.1` 标签触发 Release CodeScope 工作流，完成后两个分发仓库默认分支更新为 1.2.1，Winc 从 Git 安装的 1.2.0 实例可检查到新版本并显示「更新」。
