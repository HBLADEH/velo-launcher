# Go/Wails 历史版本

Go/Wails/Vue 旧版只保存在 [go 分支](https://github.com/HBLADEH/velo-launcher/tree/go)，分支指向 `ac2f51ad1317f4abffab2c548af251e48ce16d2b`，包含 v0.9.11 源码、前端与构建入口。旧标签、Release 和 Git 历史继续保留。

2026-11-17 主线改为根目录下的标准 Rust + Slint 工程，移除 Go 源码、Vue/Wails、旧构建、旧 CI 和迁移期比较脚本。完整构建与测试不再安装 Go/Node。迁移期新增 oracle 的最后状态保存在整理前提交 `cc65619`；如要重跑当年的 Go/Rust 差分，请在独立目录检出该提交。

当前测试保留已生成的合成 JSON 预期、静态拼音/Unicode 数据及来源许可，继续覆盖数据与排序兼容。`docs/baselines/` 记录原构建身份和当时路径，不改写成新构建的证据。

Rust 安装器按 Windows 的 Velo 卸载登记定位旧版，通过可执行文件的 SHA-256 核验官方 Go v0.8.0-beta.1 至 v0.9.11 系统安装。手动安装可保留原目录，也可将程序迁移到默认的 `%ProgramFiles%\Velo` 或其他合适的本地目录。迁移成功后清理已确认的旧程序资源，保留原目录的其他文件。

设置、历史、固定项和自定义应用继续使用 `%LOCALAPPDATA%\Velo`。安装器保留原 Go 程序快照，有快照时可通过 `uninstall.exe /ROLLBACK` 将 Go 恢复到当初的安装路径。免安装版和无法通过核验的旧版需要手动处理。 [历史上的 v0.10.0 迁移说明](releases/0.10.0.md) · [开发说明](development.md)
