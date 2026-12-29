# WInc-CodeScope

CodeScope 0.3.6 是 Windows x64 上的 Winc 代码阅读插件，面向嵌入式 C、C++ 和 Rust。运行插件无需安装 Python、Rust 工具链或 clangd。

**把光标放在函数上，点标签栏的图层图标，或按 Ctrl+Alt+G / Ctrl+F9。** 在编辑器内右键也可选 **CodeScope · Toggle Panel**（中文为「CodeScope · 切换面板」），有无选区均可。窗口过窄时 Winc 可能隐藏右侧面板，可尝试拉宽窗口。

0.3.6 的工具栏只显示图标。悬停可查看名称和说明，背景标出选中状态。上方从左到右为上游、双向、下游、列表或图、刷新、跟随光标和锁定。有上层记录时，最左端还会显示返回箭头。点函数名跳定义，点行号看调用处，眼睛只预览，加减号只展开或收起。

索引就绪后，数据库、文件夹、条件分支、宏配置、历史和帮助等图标移到图下。悬停数据库查看详细统计，点问号查看操作说明。切换函数时点刷新箭头，想连续更新可点跟随图标。已锁定时先点图钉解除锁定。

沿用 0.3.4 和 0.3.5 建立的格式 3 索引，无需为本次升级重建。打开、保存、切换工程或重启不会自动扫描。插件根据 Winc 初始化时的语言显示中文或英文。

## 升级与使用

| dist 下的安装包 | 选择方式 |
| --- | --- |
| `lh.codescope-0.3.6-editor-colors-windows-x64.zip` | 需要在源码编辑区灰显无效分支。Winc 会订阅 C/C++ 文档，打开相关文件时可能启动插件进程。 |
| `lh.codescope-0.3.6-windows-x64.zip` | 轻量版只在面板显示条件分支，不订阅文档。其余功能相同。 |

1. 只选一个 ZIP，两者共用 `lh.codescope`。在 Winc 打开 **Settings → Plugins → Add Plugin**，选择 ZIP，确认替换并重新启用。按 Winc 提示授权本地程序和工作区文件。
2. 通过「打开文件夹」打开所有相关源码的**共同根目录**。例如应用代码和驱动分别位于 `app` 和 `drivers`，就打开它们的父目录。仅打开前者会漏掉另一目录里的调用关系。插件不向上搜索父目录。
3. 打开源码，光标放到函数上，打开面板。点文件夹图标「索引范围」可输入工程下的一级目录，用分号分隔。例如填 `app;drivers` 可跳过无关目录。留空会扫描整个工程。点带加号的数据库图标「建立工程索引」。进度消失、图下出现文件数即完成。范围随索引保存。一个根目录只保留一份已完成的索引。授权失败时，授权后点「重试授权」。
4. 英文界面悬停对应图标可看到 **Folders** 和 **Build index**。如面板提示旧索引缺少声明或宏，请点 **Rebuild index** 手动重建一次。索引范围需要覆盖头文件和实现文件。面板会显示索引中不同宏名的数量。
5. 在 C/C++ 中，光标放在函数名或宏名上按 **Ctrl+Alt+D**，也可选右键菜单 **CodeScope · Switch Declaration / Definition or Go to Macro**。面板关闭时也能使用。重名时按路径筛选并选择。Winc 原生跳转键与语言服务设置保持原样。

## 函数声明与定义互跳

在编辑器中将光标放在函数名上或完整选中它，按 **Ctrl+Alt+D**。调用处优先跳实现，只有声明时跳声明。在定义处按键跳到声明，再按同一个快捷键跳回定义。面板锁定和「跟随光标」不影响这个快捷键。宏仍跳到定义。

索引按名称匹配，查找同一文件和工程头文件内的声明。实现文件内的静态函数只匹配同文件的声明。遇到重名、不同编译配置或 C++ 重载时，请按路径与行号选择候选。找不到单独声明的函数会给出提示。代码变更后按需手动重建。

## 查看宏与条件编译

- 在宏的使用处打开面板或点 **Refresh graph**。需要随光标更新时打开 **Follow cursor**。点击宏名旁的文件位置跳定义。同名时点 **View** 对比候选。**Expansion preview** 会显示实参代入和嵌套展开。支持常见的多行宏、字符串化、标识符拼接和可变参数。例如定义 `#define JOIN(a,b) a ## b` 后，`JOIN(read_, input)` 会展开为 `read_input`。
- 点 **Defines** 输入 `DEBUG=1; BOARD=2; -USIMULATOR` 等条件，**#if branches** 显示有效、无效和未知代码。用箭头翻页或切换条件，点击行号跳转。宏未配置时可能来自头文件，保留为未知。用 `-UNAME` 指定它未定义。配置只用于当前工作区会话内的分支判断。
- 灰显版点 **Dim code** 将明确无效的行标为主题的注释颜色，点 **Clear tint** 恢复。编辑后点 **Refresh graph** 重新应用。色调随主题变化。插件不会改动源码。轻量版没有这两个按钮。
- 这是有界的本地预览，不执行预处理器，不导入编译数据库或追踪完整包含链。分支配置不会过滤调用关系或自动选择宏定义。复杂条件重定义、宏展开和目标平台整数语义请与实际构建核对。

## 看图和跳转

在 Winc 0.4.0 中，点函数名、调用行、阅读路径、同名候选以及使用 Ctrl+Alt+D 都通过当前 Winc 的本地单实例通道定位。仅在工作区已授权、目标是根目录内的有效源码文件且通道属于当前宿主时转交。不会启动新的 Winc 进程。Winc 自行决定显示文件的窗口。通道不可用时会提示文件和行列，面板打开时尽量显示预览。便携模式的独立通道名目前不支持。其他版本使用标准插件接口。

- 默认显示「谁调用它 → 当前函数 → 它调用谁」。例如 `poll_input → sample_input → read_channel`。每条边代表一次直接的函数调用关系。左侧按发起调用的函数分组，一个函数内的多次调用合并在同一节点。
- 点名称跳定义，点节点下方的调用行号跳到调用语句。多个定义或多处调用时会列出选择。缺少定义时「调用点」仍能定位使用位置。悬停可看路径和完整标识符。
- 加减号只展开和收起，眼睛只预览。「锁定」固定中心，便于在原图连续展开不同文件。点「刷新图」读取当前函数一次。点「跟随光标」可主动开启连续跟随，收起面板前点「停止跟随」。停在可唯一解析的调用名称上时，默认以它为中心。在「操作说明」中可切换为跟随所在函数。
- 可以只显示一个方向。空间充足时每层一列，双向宽度小于 568 逻辑像素时纵向排列。结果多时用标题旁的小箭头翻页。「列表」提供独立的链接和按钮。
- 「回上层」与「阅读路径」用于分支回访。详见[中文说明](plugins/codescope/OVERVIEW.zh.md)和[英文说明](plugins/codescope/OVERVIEW.md)。

## 分析范围

轻量版没有文档订阅。灰显版只记录 C/C++ 文档编号和版本以管理着色。按「刷新图」或跳转时按需读取当前缓冲区，未保存内容仅用于当前视图。两个安装包均使用本地索引，不启用插件内语言服务查询和 Ctrl+Alt+M。原生语言服务设置保持不变。

点击「建立工程索引」或「重建索引」才会使用一个工作线程读取源码。可随时点「停止索引」。Winc 收起面板不等于关闭页面，已手动发起的任务会继续。取消、切换工程、写入失败均保留上次完整索引。改了源码、切了分支或调整了范围，需要手动重建才会更新跨文件结果。旧索引可能指向过时的行号。面板的「刷新图」不会扫描工程。

每个工程的索引保存在 %LOCALAPPDATA%\CodeScope\indexes 下，含目录、相对路径、符号、调用关系和位置，不含源文件正文。不写入工程目录。清理缓存可在退出插件后删除对应 JSON，重新打开不会触发建索引。缓存格式不兼容、损坏或越界时请手动重建。

只扫描本地主工作区。跳过常见的构建、缓存、版本控制、备份目录和链接。单个源码文件限 2 MiB、UTF-8，可带 BOM。部分旧编码头文件仅注释含非 ASCII 字节时可读取，原始注释的特殊字符会用问号占位。面板提示跳过的数量。单个工程索引文件上限为 64 MiB。

离线分析用 Tree-sitter 提取显式调用，按函数名匹配。C/C++ 与 Rust 分开，C/C++ 实现文件中的 `static` 与 `STATIC` 按文件隔离。支持 `FUNC`、`P2VAR`、`P2CONST`、`TASK` 等声明包装。编译条件、复杂宏、同名重载、函数指针、泛型及中断或异步调度可能导致遗漏或多余的候选。

## 开发与验证

以文件夹方式打开 [demo](demo/)，只打开 [motor.rs](demo/src/motor.rs)，光标停在第 3 行。手动建立索引后，应看到上游 `on_timer_tick` 和下游 `proportional`、`clamp_duty`。展开上游可追到 `main`，点击 `on_timer_tick` 定位到 [main.rs](demo/src/main.rs) 第 10 行第 4 列。

构建需要 Rust stable、MSVC C/C++ 工具、rustfmt、Clippy、Python 3 和 Winc。首次构建需获取 Cargo.lock 固定的依赖。在 PowerShell 运行以下任一命令。

```powershell
.\build.ps1
.\build.ps1 -Winc '..\winc.exe' -Analyzer (rustup which rust-analyzer)
```

构建脚本检查格式、静态分析和单元测试，用 Winc 校验、打包、解压核对两个版本。协议测试直接启动解压后的可执行程序，模拟宿主收发消息。传入 `-Analyzer` 会额外运行真实的 rust-analyzer 验证订阅模式的兼容逻辑。通过后生成两个安装包、源码包及各自的 SHA-256 校验文件。协议测试未操作桌面窗口。

可选的 Winc 离屏测试需要本机 Winc 0.4.0 源码（提交 4b1a55e）和已缓存的宿主构建依赖。在下面的命令中传入本机源码路径。测试用 Git 归档建立独立副本，在内存中绘制 Winc 右侧面板，点击上下游和调用行，核对文件、标签数与光标。测试通道和临时工程独立于桌面 Winc。另覆盖中英文工具栏、明暗主题、五种宽度、标签栏及图中悬停提示、两组面板快捷键、编辑区和选区右键菜单、索引按钮、方向、列表、历史、锁定及展开收起。可选环境变量 CODESCOPE_PANEL_THEME 指向 Winc 深色主题 JSON，CODESCOPE_PANEL_FONT 指定界面字体。

    python tests/winc040_snapshot.py --source ..\Winc-0.4.0 --exe plugins\codescope\codescope.exe

验证发行包时，将 --exe 指向解压后的轻量版 codescope.exe，用 --editor-exe 指定解压后的灰显版 codescope.exe。同时传入 --zip 和 --editor-zip 指向对应的两个 ZIP，可增加一项 Winc 原生安装器测试。测试在独立临时目录里安装轻量版、用灰显版覆盖并核对所有图标。

Winc 0.4.0 的 plugin pack 只收集清单直接引用的资源。构建脚本调用 tests/package_icons.py 补齐面板运行时使用的 SVG，再解压核对每个文件。发布时请使用 build.ps1。

| 文件 | 职责 |
| --- | --- |
| [src/winc040.rs](src/winc040.rs) | Winc 0.4.0 兼容跳转、宿主身份核对和超时处理 |
| [src/index.rs](src/index.rs) | 手动扫描、范围、取消、定义与反向调用查询 |
| [src/index/cache.rs](src/index/cache.rs) | 分工程保存与加载索引 |
| [src/preproc](src/preproc/) 与 [src/preproc.rs](src/preproc.rs) | 宏解析、展开、三态条件和无效行着色 |
| [src/locale.rs](src/locale.rs) 与 [locales](plugins/codescope/locales/) | 运行时和清单本地化 |
| [tests/macro_smoke.py](tests/macro_smoke.py) | 两种清单、语言、宏、条件配置和灰显协议 |
| [tests/declaration_smoke.py](tests/declaration_smoke.py) | 声明与定义往返、重名选择、重启及旧索引兼容 |
| [tests/manual_smoke.py](tests/manual_smoke.py) | 重启、手动更新、异常恢复和空闲读写测试 |
| [src/app.rs](src/app.rs) | Winc 消息、分析模式、快捷键和异步跳转 |
| [src/source.rs](src/source.rs) 与 [src/c_macros.rs](src/c_macros.rs) | 解析、声明包装及坐标换算 |
| [src/diagram.rs](src/diagram.rs) 与 [src/ui.rs](src/ui.rs) | 图形布局、可点击区域和面板控件 |
| [tests/smoke.py](tests/smoke.py) 与 [tests/index_smoke.py](tests/index_smoke.py) | 离线和语言服务的进程协议回归 |
| [docs/design.md](docs/design.md) | 索引边界与交互设计 |

第三方依赖声明见 [LICENSES-THIRD-PARTY.txt](plugins/codescope/LICENSES-THIRD-PARTY.txt)。
