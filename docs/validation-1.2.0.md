# CodeScope 1.2.0 验收记录

2026 年 12 月 30 日，Windows x64，Winc 0.4.0。本版在 1.1.0 基础上补充多候选跳转的面板内交互，保持插件 ID `lh.codescope` 和索引格式 4。

## 本版改动

- Ctrl+Alt+D 遇到多个定义/声明候选时，如果 CodeScope 面板已打开，不再调用窗口顶部的 `winc/showPick`，改为在面板内显示带强调边框的候选卡片。
- 候选卡片列出名称、行号列号、相对路径和完整位置提示，点击树行直接跳转，点叉号关闭；最多显示前 100 项并给出数量提示。
- 面板未打开时保留 Winc 原生选择器作为回退；切换工作区、关闭页面或重新发起跳转会清理候选状态。
- Winc 0.4.0 插件接口没有鼠标锚定的悬浮候选层，本版实现的是面板内候选列表，不伪装为鼠标处浮层。

## 本地验证

- 76 项 Rust 测试通过，新增 `ambiguous_definition_uses_panel_candidates_instead_of_top_picker`，验证不发送 `winc/showPick`、渲染 `candidate-tree`、点击候选后清理卡片并跳到目标文件。
- `./build.ps1 -Winc ../winc.exe` 通过：格式、Clippy、Rust 测试、两版 Winc 校验与打包、解压核对，以及全部进程 smoke。
- 更新 `declaration_smoke.py` 和 `macro_smoke.py`：多候选场景改由面板候选卡片选择/关闭，`reader_smoke.py`、`declaration_smoke.py` 等验证旧缓存迁移、全局变量/结构体/成员跳转继续通过。
- 生成并校验 `CodeScope-1.2.0-source.zip`、`xhh.codescope-1.2.0-windows-x64.zip` 和 `xhh.codescope-1.2.0-editor-colors-windows-x64.zip` 及各自 SHA-256；每个安装包包含 43 个运行时 SVG。

## 仍待授权与线上验证

- 公开分发仓库、专用渠道变量与令牌、正式推送标签和 Release 发布尚未执行。
- GitHub 托管运行器、跨仓库写入、正式 Release 下载、线上 Git 源、Winc 对正式渠道的识别及实际在线升级仍需在获得发布授权后验证。
