# 本地终端版

本分支的发行构建固定关闭 Warp 云服务。设置文件、旧登录凭据和功能旗标都不能重新开启。

- 直接进入终端，不创建 Firebase 匿名用户，不恢复或刷新 Warp 登录身份。
- 停止 Warp Drive、设置同步、团队数据轮询、共享会话、历史云会话的后台重连与任务状态上传。
- 移除账号、订阅、云环境、Warp Agent、云索引等设置页及 AI / Drive 菜单；保留第三方 CLI agents 设置页。
- 关闭 Warp 内置 AI，包括 BYOK：该实现仍将请求发送到 Warp 服务端，并非直连模型供应商。
- 遥测、崩溃上报、内置自动更新继续关闭。升级通过本仓库 GitHub Releases 的软件包进行。
- 本地终端、PTY、SSH、历史记录、编辑器、汉化、Kitty 图片及终端内运行的 Codex / Claude Code 保持可用。

不删除旧数据库、云对象缓存、密钥或配置；仅停止使用云身份和同步。保存的 Agent / CloudAgent 默认模式在运行时回退至 Terminal，原偏好值保留。

网络层在发送 HTTP、SSE 和 WebSocket 之前拒绝 Warp 官方服务域名与 Firebase 认证端点，HTTP 重定向也受相同限制。HTTP 客户端还拒绝当前配置的 Warp 后端地址及 Warp 的 Google Storage bucket。普通第三方和回环地址可继续使用；终端子进程的网络行为由该进程自己控制。WebAssembly 的浏览器重定向行为不属于此 Linux 发行包的验证范围。

为兼容上游现有模拟云测试，`warp_features/test-util` 允许测试使用云逻辑；本地模式回归测试用线程局部门禁关闭云功能。发行构建不启用此测试 feature。HTTP / WebSocket 测试始终禁止访问真实 Warp 服务。

## GitHub 后台查询

「设置 → 功能 → 终端 → 自动查询 GitHub（gh）」默认关闭，升级后也无需修改配置。关闭时，Warp 不会为提示符、Agent 工具栏或代码审查自动运行 `gh pr view` 和 `gh repo view`，内置补全也不会自动运行 `gh alias list` 等命令。本地 Git 分支、改动统计、静态补全、手动运行 `gh` 和主动创建 PR 不受影响。Shell 插件或其他程序自行运行的命令不由此开关控制。

需要 PR 链接时，在设置中搜索 `gh`，或在本机 `settings.toml` 的 `[terminal]` 下设置 `auto_query_github = true`。启用后，Warp 按需查询 PR 和仓库信息，活跃的仓库订阅每分钟刷新一次。关闭开关会释放本机订阅，不删除自定义布局。垂直标签页里的「PR 链接」只控制显示。

## 子进程内存耗尽（Arch Linux / GNOME）

「设置 → 功能 → 系统 → 终端 OOM 保护（GNOME）」默认关闭，可搜索 `OOM` 或「内存耗尽」。开关只保存在当前用户的 Warp 本机设置（`settings.toml` 的 `[system]` 下的 `terminal_oom_protection`）。开启或关闭后，完全退出 Warp，再从 GNOME 应用图标启动。设置页会显示本次是否生效。

Arch 包不再安装 systemd 覆盖配置。开启时，Warp 只在确认自身位于专属 GNOME scope 后，向当前用户的 systemd 申请一个 `OOMPolicy=continue` 的临时 scope，放入本次运行的终端服务进程。通过该服务启动的本地 shell 和子进程共用此 scope；内核因内存不足杀掉其中一个进程时，systemd 不会因此终止其余进程。GUI 仍在原来的 scope 中。临时 scope 随最后一个进程退出而回收，不写入 systemd 配置文件，不需要管理员权限。

可在分屏中执行 `systemctl --user show 'app-gnome-dev.warp.WarpOss-pty-*.scope' -p Id -p OOMPolicy` 核对。其他启动方式、systemd 不支持或终端服务故障后由 GUI 直接创建的 shell 不享受这项保护。此功能不限制内存，不调整 OOM 分数，也不能阻止内核直接杀掉 Warp。

## 桌面通知声音（Linux）

在设置中开启「接收来自 Warp 的桌面通知」和「播放通知声音」。Codex 和 Claude Code 共用通知设置，当前正在看的分屏保持安静。开启前台提醒后，其他分屏和标签页完成、报错或异常退出时用 Warp 内置提示。提问、审批和报错受「需要处理」开关控制。离开 Warp 后才发桌面通知。「使用可听铃声」单独控制终端 BEL。

支持 OSC 7501 的 Claude Code 可以直接报告完成、错误、提问和审批。可选的 Warp 插件能补充最终回复预览；没有正文时提示打开终端查看，不回显用户提问。两路事件按分屏合并，不重复响铃。取消、空闲提醒和插件报告仍有后台任务的暂停不算完成。

GNOME 的系统横幅约 4 秒后由 Warp 撤回，同时从 GNOME 通知中心移除。可在 Warp 的通知列表里查看尚未被后续任务替换的提醒。声音由 Warp 独立播放，锁屏或有其他横幅时也能响。关闭系统事件声音、开启勿扰或关闭 Warp 的系统横幅或声音权限时不响。需要 gsettings 和 canberra-gtk-play、paplay、pw-play 中的一个。其他桌面环境继续由系统通知服务播放声音。

Codex 和 Claude Code 默认按事件区分铃声，无需修改配置：

| 事件 | 主题音效 | `[notifications]` 配置项 |
| --- | --- | --- |
| 正常完成、普通终端通知 | `message-new-instant` | `sound_file` |
| 任务报错、进程异常退出 | `dialog-error` | `error_sound_file` |
| 提问、审批、等待输入 | `bell` | `question_sound_file` |

如需自定义，在 `~/.config/warp-oss/settings.toml` 的 `[notifications]` 段填写音频文件的绝对路径，例如 `question_sound_file = "/usr/share/sounds/freedesktop/stereo/complete.oga"`。各项独立生效，未设置、留空或文件不存在时回退到该类事件的主题音效。

## 手机通过 SSH 接入（Linux）

在桌面 Warp 设置里搜索 `attach`，开启「允许通过本机 SSH 接入 CLI 会话」。默认关闭。保持 Warp 打开，手机用同一个 Linux 用户登录电脑，执行 `warp-oss attach`。也可以直接运行 `ssh -t 用户名@电脑地址 warp-oss attach`。

- 直接输入关键词搜索标题、目录、编号、状态或窗口位置。点选会话，或用方向键选择后按 Enter。位置按「窗口.标签页.分屏」显示。
- 底栏可点「上一个／列表／下一个」。列表中还可点「上一页／离开／下一页」。触控需要 SSH 客户端支持终端鼠标事件。
- 键盘先按 `Ctrl+B`，再按 `p`、`w`、`n` 分别切到上一个、列表、下一个。`l` 返回上次会话，`d` 断开，连续两次 `Ctrl+B` 向 CLI 发送该按键。
- `warp-oss attach --list` 列出当前会话，`warp-oss attach 3` 直接进入编号 3。编号只在本次桌面运行期间有效。

仅列出由 Warp 识别为本机 Codex 或 Claude Code 的运行中分屏。桌面和一个交互客户端可同时输入。手机显示终端文字网格，不传输图像。选中分屏按手机尺寸排版，切换、返回列表或断开后恢复桌面尺寸。退出 Warp 会结束接入。

开启后，同一 Linux 用户下的本机进程也能接入。服务使用权限为 `0700` 的目录、`0600` 的 Unix socket 并双向校验 UID。Warp 不启动 SSH 服务或新增网络监听。关闭开关即可断开当前接入并停止监听。

## 发行验证

验证统一在 `.github/workflows/build-appimage.yml` 中进行。

1. 原有终端 / 编辑器 / i18n 回归，加上 `local_only_` 凭据、同步、设置导航、HTTP / SSE / WebSocket 回归。
2. 构建实际发行二进制，再由 `script/linux/test_local_only_release.py` 在临时 XDG 目录、Xvfb 和独立 D-Bus 会话下启动，验证交互 shell、跨标签页图片隔离，并用两个模拟 CLI 验证接入、切换、输入和尺寸恢复。
3. 使用 `strace` 观察启动及后续后台任务窗口；拒绝任何外部 IP 连接或 DNS 请求，失败时保留诊断 artifact。在临时 Git 仓库中使用模拟的 `gh`，确认切换分支并等过一个刷新周期后，只有手动输入的命令运行过。
4. 测试 OOM 保护默认关闭、开关持久化、scope 匹配与设置搜索；打包后确认 Arch 包不含 systemd 覆盖配置再发布。

该检查覆盖 Linux x86_64 的冷启动及单元测试中的旧数据路径，不代表穷尽所有用户操作，也未验证 macOS、Windows、WebAssembly 发行构建。
