# CodeScope 1.8.0 验收记录

2026 年 12 月 31 日，Windows x64，Winc 0.4.0。

## 本版目标（P0 + P1）

- **调用图证据链**：调用点宏展开关系显示 `经 宏名` / `via MACRO`，悬停与调用点提示包含完整展开链；原宏节点仍保留。
- **索引自愈与诊断**：区分损坏、版本不兼容、工作区不匹配、过大、权限与 I/O 错误；诊断卡片给出原因与主操作「重建索引」；跳过文件原因统计持久化到索引缓存；旧版缓存提示重建补齐 AUTOSAR 角色和宏来源。
- **统一 UI 层级**：诊断、书签、报告和空图状态统一为卡片层级；过滤控件、搜索框和主操作按钮保持统一位置与文案。
- **AUTOSAR 语义**：解析并缓存 Task、ISR、Alarm、Runnable 角色，调用图节点标题与列表显示角色；支持隐藏 RTE、*_Cfg 和 generated 生成文件。
- **书签 2.0**：源码编辑后按上下文自动重定位并标记；按文件分组；关键字搜索过滤；JSON 导出/导入（合并去重）。
- **调用图分析与分享**：按文件/目录过滤、最大深度限制（不限/1/2/3/4/6/8 层）、隐藏生成文件；导出 Mermaid、Graphviz DOT、JSON（包含调用点、角色和宏展开来源）。

## 本地验证

- 单元测试覆盖：默认宏关系保留、宏来源字段、AUTOSAR 角色解析、角色缓存、路径/生成文件/深度过滤、三种导出格式、书签重定位/搜索/导出/导入、缓存损坏与错误工作区诊断。
- 完整 `build.ps1` 通过：Rust 格式、Clippy、115+ 单元测试、Winc 0.4.0 双版本插件检查和全部进程 smoke。
- `research_smoke.py` 覆盖：真实工作区中的 `SchM_Enter_Can_CAN_EXCLUSIVE_AREA_1() -> SuspendAllInterrupts()` 跨文件调用者、`via` 提示与 Runnable 角色；书签搜索/导出/导入/重启重定位；图文件过滤、生成文件隐藏、深度限制与 Mermaid 导出。
- `manual_smoke.py` 覆盖：损坏/不兼容缓存不自动覆写、诊断卡片显示、一键 `index-rebuild` 恢复；原手工重建与范围校验保持通过。
- 离屏 Winc 0.4.0 测试与截图：见 `target/winc-040-offscreen/screens/graph-tools-*.png`、`bookmarks-*.png`、`bookmark-saved-*.png` 及新增过滤/导出截图。
