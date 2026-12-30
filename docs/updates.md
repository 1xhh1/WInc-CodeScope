# Winc 原生升级 / Native updates

## 已装 ZIP 的用户

首次接入等正式 Release 提供 Git 地址后，在 Winc 0.4.0 设置 → 插件 → 从 Git 地址安装，选择对应版本的 HTTPS 仓库地址（轻量版 lite 或编辑器着色版 editor colors）。确认替换同 ID 插件并重新授权。不要提前卸载。两版共用 `lh.codescope`，切换版本也需确认来源。普通插件设置保留，来源变化会清除旧权限批准和机密设置。ZIP 仍能离线使用，仅安装 ZIP 不会登记更新源。

开启 Winc 的插件更新检查。载入后约一分钟开始检查，正常每 24 小时一次，打开插件页距上次检查满一小时可复查。发现更新后点该插件的「更新」。同源且权限兼容时保留启用状态与授权。需要已安装 Git 且网络能访问对应仓库。插件不会额外驻留或自行下载程序。

## Existing ZIP users

Once the release lists Git sources, choose **Settings → Plugins → Install from Git** and paste the HTTPS address for your edition. Confirm replacement and review permissions. Both editions use `lh.codescope`. Switching sources keeps ordinary settings and resets grants and secrets. Leave Winc's update checks enabled and click **Update** when offered. Winc checks after about one minute, then daily, or when opening the plugins page after an hour. Git and network access are required. Standalone ZIP installs remain offline.

## 发布维护

1. 经授权后准备两个独立的公开分发仓库，默认分支均为 main，以 README 初始化。专用于分发，禁止另放同 ID 插件。Winc 浅克隆默认分支，不读取 Release 里的 ZIP。源码仓库缺少 exe，不能用作安装地址。
2. 在源码仓库 Actions variables 配置 `CODESCOPE_LITE_REPO` 与 `CODESCOPE_COLORS_REPO`，值为各自的 owner/repo。在 Actions secrets 配置 `CODESCOPE_CHANNEL_TOKEN`，仅授予这两个分发仓库 Contents 读写权限。保护发布标签，确保仅维护者能创建。源码仓库使用工作流自带的发布权限。
3. 手动运行 Release CodeScope 仅构建并验证。正式发布需要另行授权推送经过审核的 vX.Y.Z 标签，必须与清单、Cargo.toml、Cargo.lock 相符。Windows 构建执行 build.ps1 和双渠道浅克隆测试。Release 含两种 xhh.codescope ZIP、一个源码 ZIP 和各自校验文件，说明中自动列出两个 Git 地址。
4. 两个分发仓库依次快进，无法跨仓库原子更新。部分失败时修复权限或网络后重跑原标签任务，将复用已发布并校验的资产。相同内容跳过，拒绝版本回退和同版本换包。回滚代码请以更高补丁版本发布。
5. 离线复验用 `python tests/release_smoke.py 0.4.0 --old 0.3.10 --winc ../winc.exe --fixture target/upgrade-check`，再执行 `python tests/winc040_snapshot.py --source <Winc-v0.4.0-source> --exe target/release/codescope.exe --updates target/upgrade-check`。每次用新目录。宿主测试只替换网络传输为本地 Git 和测试时钟，独立配置，不接触用户安装。
