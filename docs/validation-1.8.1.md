# CodeScope 1.8.1 验收记录

2026 年 12 月 31 日，Windows x64，Winc 0.4.0。

## 本版目标

- **函数预览完整展示**：调用图小眼睛预览按函数定义起止行显示完整源码（上限 400 行），不再固定截取定义行前后 16 行；已打开的编辑器缓冲和未打开的工作区文件都适用。
- **换行归一化映射**：索引记录函数结束字节偏移，宿主 `winc/readFile` 可能返回 LF 或 CRLF 归一化文本；按索引文件长度映射行号，无法映射时解析收到的文本兜底。
- **宏预览适配与条件编译边界**：宏预览只显示对应 `#define` 定义及 `\` 续行；识别 `#if`、`#ifdef`、`#ifndef`、`#elif`、`#elifdef`、`#elifndef`、`#else`、`#endif`，续行扫描遇到条件指令即停止；仅当守卫/分支指令紧邻宏定义时附带该指令行，不展示其他分支或相邻宏。

## 本地验证

- 单元测试：`preview_fill_extends_through_function_end_and_caps_length`、`indexed_offsets_map_across_crlf_and_lf_text`、`eye_preview_shows_the_whole_long_function_from_the_editor_buffer`、`eye_preview_shows_the_whole_long_function_from_an_indexed_workspace_file`、`macro_preview_stays_within_its_definition_and_conditions`、`macro_preview_ignores_nearby_blocks_and_stops_before_conditionals`、`macro_preview_after_auto_preview_keeps_the_adjacent_condition_guard`。`cargo test --release --locked` 共 122 项通过。
- 真实进程协议测试：`tests/preview_smoke.py` 启动构建后的 `codescope.exe`，通过真实 JSON-RPC 帧协议模拟宿主，覆盖编辑器长函数预览、宏 `#if` 守卫预览、未打开文件长函数预览（LF 与 CRLF 两种 `readFile` 响应），均已通过并接入 `build.ps1`。
- 其余真实进程冒烟测试：`macro_smoke.py`、`reader_smoke.py`、`smoke.py`、`index_smoke.py`、`manual_smoke.py`、`compat_smoke.py`、`declaration_smoke.py`、`incremental_smoke.py`、`locked_graph_smoke.py`、`research_smoke.py`、`struct_navigation_smoke.py` 全部通过。
- 格式与静态检查：`cargo fmt --check`、`cargo clippy --release --locked --all-targets -- -D warnings` 通过。
