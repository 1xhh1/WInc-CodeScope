# Winc 原生升级 / Native updates

## 默认安装与更新

在 Winc 0.4.0「设置 → 插件 → 从 Git 地址安装」粘贴推荐的编辑器着色版地址。Winc 将从该仓库的 main 分支更新。

https://github.com/1xhh1/CodeScope-colors.git

已订阅上面地址的用户，插件页显示更新时直接点「更新」。已订阅轻量版的用户继续使用 https://github.com/1xhh1/CodeScope-lite.git，不会自动切换。离线安装请选择文件名带 editor-colors 的 ZIP，1.5.0 起轻量包明确标注 lite。两个版本都使用官方宿主的图片菜单。

从 ZIP 首次接入 Git 或主动更换版本时，确认替换同 ID 插件并重新授权。不要提前卸载。两版共用 `lh.codescope`，切换版本也需确认来源。普通插件设置保留，来源变化会清除旧权限批准和机密设置。ZIP 仍能离线使用，仅安装 ZIP 不会登记更新源。

开启 Winc 的插件更新检查。载入后约一分钟开始检查，正常每 24 小时一次，打开插件页距上次检查满一小时可复查。发现更新后点该插件的「更新」。同源且权限兼容时保留启用状态与授权。需要已安装 Git 且网络能访问对应仓库。插件不会额外驻留或自行下载程序。Winc 0.4.0 会自动发现更新，安装仍需用户点击。若要无人值守安装，建议由宿主增加按来源主动开启的选项，仅在来源和权限不变时启用，保留失败回退和变更确认。

1.12.0 的两个版本都支持预览选中高亮、按行列返回和调用分组。升级后默认不分组，可在「调用 → 显示、过滤与展开」开启。分组方式和自定义前缀随工程保存，预览跳转记录只在当前页面临时保留。无需新增权限。

从 1.11.0 起，两个版本都支持单击 C/C++ 预览中的符号，直接在 Winc 正文定位。沿用原有工程索引和权限。跨文件查找需要工程索引，尚未建立时可在「工程」中建立索引。

从 1.10.0 起，两个版本均提供数据流、阅读现场与本地 AI 上下文。旧工程配置缺少现场列表时会使用空列表，保留已有书签和备注。复制依赖 Windows 本地剪贴板，插件不需要模型账号。

## Existing ZIP users

Choose **Settings → Plugins → Install from Git** and paste https://github.com/1xhh1/CodeScope-colors.git for the recommended editor colors edition. Existing lite subscriptions stay on their own channel. Confirm replacement and review permissions. Both editions use `lh.codescope`. Switching sources keeps ordinary settings and resets grants and secrets. Leave Winc's update checks enabled and click **Update** when offered. Winc checks after about one minute, then daily, or when opening the plugins page after an hour. Git and network access are required. Standalone ZIP installs remain offline.

## 复测大型调用图

将 1.9.1 和 1.10.0 的着色版 ZIP 分别解压。运行 `python tests/large_graph_smoke.py <新版目录>/codescope.exe --benchmark-against <旧版目录>/codescope.exe`。脚本创建临时 C 工程，包含 513 个调用者和 613 个宏调用点，用旧版建立索引并让两版共用。计时从点击「应用」发出到收到中心函数的图数据，各取 5 次中位数，不含 Winc 绘制。对比时请同时看调用者和调用点数量。省略 `--benchmark-against` 会执行完整的功能回归，耗时不作为构建门槛。

## 发布维护

1. 经授权后准备两个独立的公开分发仓库，默认分支均为 main，以 README 初始化。专用于分发，禁止另放同 ID 插件。Winc 浅克隆默认分支，不读取 Release 里的 ZIP。源码仓库缺少 exe，不能用作安装地址。
2. 在源码仓库 Actions variables 配置 `CODESCOPE_LITE_REPO` 与 `CODESCOPE_COLORS_REPO`，值为各自的 owner/repo。在 Actions secrets 配置 `CODESCOPE_CHANNEL_TOKEN`，仅授予这两个分发仓库 Contents 读写权限。保护发布标签，确保仅维护者能创建。源码仓库使用工作流自带的发布权限。
3. 在 `plugins/codescope/CHANGELOG.md` 顶部写 `## 版本号 · 本版主题`。下方用三级标题和列表说明新功能入口、性能变化、修复和必要的升级步骤，按实际变化取舍。性能数据只使用公开可复现的样例，注明版本、起止点和测试条件。下一条版本标题用于生成完整对比链接。推送前可运行 `python tools/release_notes.py v1.12.0 1xhh1/WInc-CodeScope 1xhh1/CodeScope-colors 1xhh1/CodeScope-lite target/release-notes` 预览标题与正文。
4. 手动运行 Release CodeScope 仅构建并验证。正式发布需要另行授权推送经过审核的 vX.Y.Z 标签，必须与清单、Cargo.toml、Cargo.lock 相符。Windows 构建执行 build.ps1 和双渠道浅克隆测试。Release 含两种 xhh.codescope ZIP、一个源码 ZIP 和各自校验文件，说明中自动列出两个 Git 地址。
5. 发布后工作流核对线上标题和正文，重新下载全部六个文件，校验版本、SHA-256、源码及对应 Git 内容，完成后才更新分发仓库。最后无凭据浅克隆两个默认分支，对比 HEAD、完整文件集合和字节，执行 Winc 插件检查。两个分发仓库依次快进，无法跨仓库原子更新。部分失败时修复权限或网络后重跑原标签任务，将复用已发布并校验的资产。相同内容跳过，拒绝版本回退和同版本换包。回滚代码请以更高补丁版本发布。
6. 离线复验用 `python tests/release_smoke.py 1.12.0 --old 1.11.0 --winc ../winc.exe --fixture target/upgrade-check`，再执行 `python tests/winc040_snapshot.py --source <Winc-v0.4.0-source> --exe target/release/codescope.exe --updates target/upgrade-check`。每次用新目录。测试需要 Git for Windows 自带的 OpenSSL、旧版两个 ZIP 和校验文件，以及已缓存依赖的 Winc 0.4.0 源码。使用本机回环 HTTPS Git 服务、临时证书、临时插件目录和测试时钟。宿主的 Git 安装、更新检查、版本读取和替换逻辑保持原样。仅测试子进程信任临时证书，测试结束后释放服务。
