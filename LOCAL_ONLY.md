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

验证统一在 `.github/workflows/build-appimage.yml` 中进行：

1. 原有终端 / 编辑器 / i18n 回归，加上 `local_only_` 凭据、同步、设置导航、HTTP / SSE / WebSocket 回归。
2. 构建实际发行二进制，再由 `script/linux/test_local_only_release.py` 在临时 XDG 目录、Xvfb 和独立 D-Bus 会话下启动，验证交互 shell 与一条终端命令。
3. 使用 `strace` 观察启动及后续后台任务窗口；拒绝任何外部 IP 连接或 DNS 请求，失败时保留诊断 artifact。
4. 验证通过后打包并发布 Arch 软件包。

该检查覆盖 Linux x86_64 的冷启动及单元测试中的旧数据路径，不代表穷尽所有用户操作，也未验证 macOS、Windows、WebAssembly 发行构建。
