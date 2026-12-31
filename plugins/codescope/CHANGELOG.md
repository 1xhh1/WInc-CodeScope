# CodeScope 更新日志 / Changelog

## 1.8.0

- 调用图证据链：宏展开边显示 `via 宏名`，悬停和列表显示完整展开链；保留原宏节点，区分直接调用、宏展开调用和未解析调用点。
- 调用图分析：支持按文件/目录过滤、最大深度限制、隐藏 RTE/*_Cfg 等生成文件；支持将当前图导出为 Mermaid、Graphviz DOT 或 JSON（包含调用点与宏展开来源）。
- AUTOSAR 语义：识别并缓存 Task、ISR、Alarm、Runnable 角色并显示在调用图；新增跳过文件原因统计并持久化到索引缓存。
- 索引诊断：区分缓存损坏、版本不兼容、工作区不匹配、权限、过大和 I/O 错误；提供一键重建卡片、明确原因和结果提示，旧索引会提示重建补齐角色与宏来源。
- 书签 2.0：源码编辑后按上下文自动重定位并标记“已重定位/行已变化”；支持按文件分组、关键字搜索过滤、JSON 导出和导入（合并去重）。
- UI 统一：诊断卡片、书签卡片、报告卡片、空状态和过滤控件保持一致的信息层级、间距和主操作按钮。
- 修复：调用点宏展开保留原宏节点，避免 `#define assert(v) Check(v)` 等宏在调用图中被误当成未解析函数。

## 1.7.2

- 函数调用图新增调用点宏展开：例如 `# define SchM_Enter_Can_CAN_EXCLUSIVE_AREA_1() SuspendAllInterrupts()` 在函数中被调用时，会把 `SuspendAllInterrupts()` 作为真实调用边加入调用图，同时保留宏节点；跨文件的调用者也能在「谁调用它」中看到。
- 支持从工作区头文件读取无参/带参宏、嵌套宏和 `#if` 条件宏；索引构建时完成展开并写入缓存，编辑器未保存内容也会即时展开。
- 修复宏展开后调用图无法识别 AUTOSAR `SchM_Enter_*` 等操作系统临界区包装宏的问题；更新文件或头文件后重建索引即可生效。

## 1.7.1

- 重做书签与备注：按当前编辑器光标的源码文件、行和列精确保存，不再使用调用图中心函数；打开书签卡片会读取最新光标并显示符号、位置和源码行。
- 书签卡片支持备注输入、行内编辑、精确定位打开、单条删除和清空；新增 **Ctrl+Alt+B** 在光标处收藏或移除书签。旧版按函数保存的书签和笔记会自动合并保留。
- 改进 AUTOSAR 宏包装函数识别：支持自定义大写返回类型包装宏、`TASK`/`RUNNABLE`/`ISR` 等函数名包装宏及宏包装声明，C 与 C++ 跨文件调用图可识别真实函数。

## 1.7.0

- Added Ctrl+Alt+L to toggle the locked call graph.
- Added workspace notes with editable text attached to functions, persisted per workspace, with open, edit and delete actions.

## 1.6.1

- Fixed C/C++ struct variable, pointer member, array member, nested member and cross-file `.c/.h` navigation. Field keys now use tree-sitter syntax and lexical/global type bindings, including typedef and anonymous struct forms.
- Same-named fields remain isolated by their owning type. Expressions that cannot be statically resolved are left unresolved instead of jumping to a wrong declaration.
- Added Rust unit coverage, C++ field coverage and a real-process cross-file interaction regression covering variables, pointers, arrays, nested fields and same-name fields.

## 1.6.0

- 变量读写报告显示所属函数，并支持打开函数调用图或追踪入口链。
- 新增回调候选扫描，识别函数指针赋值、回调注册和接口表写法，静态推测结果会标注依据。
- 变量路径结果保留调用位置，便于复核跨文件调用链。

## 1.5.2

- 新增插件内更新日志：Winc「设置 → 插件」的 CodeScope 详情中会显示「更新日志」按钮，通过 Git 更新时也可在确认提示中查看历次版本改动。
- 概览页加入近几个版本的更新摘要，首次安装后即可看到各版本的功能与修复内容。
- 阅读、跳转、调用图和索引功能与 1.5.1 相同。

## 1.5.1

- 修复调用图条件过滤刷新时丢失正在读取或已显示预览的问题；即使文件读取晚于条件检查完成，也会保留预览。
- 锁定图切换条件联动时保留仍然存在的展开路径和预览。

## 1.5.0

- 调用图节点预览：当前预览分支用实心眼睛标记，再点一次收起预览；点击另一个眼睛直接切换。
- 预览支持在多个调用点之间循环对照，并可一键「回到定义」，编辑器光标保持原位。
- 自动预览使用独立开关，开启时四角框显示勾号；手动预览和自动预览互不干扰。
- 默认下载与推荐安装改为编辑器着色版，轻量版作为可选渠道继续保留。

## 1.4.1

- 锁定后跨文件跳转和条件过滤刷新时保留手动展开的分支与分页位置。
- 「全部折叠」回到中心函数和直接调用关系；「全部展开」递归展开当前可解析的调用分支。
- 修复初始层数显示和调用图过滤后的展开状态。

## 1.4.0

- 工程符号搜索和文件大纲默认「精确」匹配，可切换前缀、包含和正则。
- 调用图顶部显示中心函数的定义文件和行号，新增整图折叠、按层展开和调用明细。
- 自动预览支持在预览区原地切换同名候选定义。
- 原版 Winc 0.4.0 的图片右键菜单由宿主管理，图上的「全部折叠/全部展开」在标题旁按钮和漏斗面板中提供。

## 1.3.0

- 重新设计工程符号和变量读写界面：变量名、类型和操作键固定在预览顶部，大纲与源码可独立滚动。
- 类型名可点击跳转定义；变量读写按文件分组显示所在函数、行列和高亮源码。
- 调用图和列表中默认隐藏未解析的 C 标准库函数；新增静态回调候选入口。

## 1.2.1

- 验证 Git 分发渠道的更新提示，功能与 1.2.0 相同。

## 1.2.0

- 多个同名定义/声明候选改为在 CodeScope 面板内显示候选卡片，点击直接跳转或关闭；面板未打开时回退 Winc 原生选择器。
- 新增全局变量、结构体/类型和成员跳转；源码预览改为高亮卡片；暗色主题按钮增加已开启标记。
- 索引保存在打开工程同级的 `<工程名>.codescope/index.json`，并自动迁移旧版 `%LOCALAPPDATA%\CodeScope\indexes` 缓存。
- 使用专属 CodeScope 图标。

## 1.0.0 - 1.1.0

- 1.0.0：增量索引复用、条件分析复用、最短调用路径、入口追踪、变量读写分析和书签历史。
- 1.0.1：工程符号页默认先列当前文件符号，增加「变量读写」入口和分类筛选，改善暗色主题状态显示。
- 1.1.0：预览卡片、行号高亮、变量/类型/成员跳转、工程同级索引缓存和专属图标。

更早版本（0.1.0 - 0.9.0）的改动见仓库根目录的 [README.md](../../README.md)。
