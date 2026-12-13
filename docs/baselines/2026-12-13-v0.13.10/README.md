# Velo v0.13.10 发行验证

2026-12-13（北京时间）。仓库所有者授权推送 v0.13.10。

## Windows 11 x64 桌面验证

候选提交 `529234da8acdadac7465a011882e51f9b03494ec` 在 Windows 11 x64 Build 26340 使用锁定的 Rust 1.99.1、MSVC 14.50.35717 和 Windows SDK 10.0.26100.0 运行 `verify-rust.ps1 -Product -SmokeTest`。两种渲染器各通过 177 项 Rust 测试，以及格式、Clippy、数据兼容、原生集成、PE 元数据、窗口、输入、业务和页面冒烟。首轮 FemtoVG 托盘注册返回 `TrayUnavailable`，单测复跑通过，随后以 `RUST_TEST_THREADS=1` 重跑完整验证，两种渲染器均通过。

- Software 候选 EXE SHA-256 为 `6BCC1C0C89886E335DD77A28C09A6AF3E77B90A8D0EBCE0423313871283502ED`。
- FemtoVG 候选 EXE SHA-256 为 `3A0C54D14E22AB5EF49A35B8D7A03EF909B9D2483007EB93C3F0924A1A01D1F0`。

以上哈希对应候选提交。正式产物身份由发行清单和校验文件记录。真实 IME、混合 DPI 和 Everything 真实端点未在本轮重新验证。

## 隔离安装事务

一次性 Windows Server 2025 x64 Build 26100 使用锁定 NSIS 3.13、合成程序载荷和固定摘要的官方 Go v0.9.11 安装器，完成目录预检查、原位接管、两种渲染器切换、回退、卸载与跨目录重装。验证覆盖退出码 31、35、36 和 37、失败恢复、用户数据保留及机器登记清理。安装源码和候选提交一致。本次未复验真实桌面 UAC 交互。 [托管验收](https://github.com/HBLADEH/velo-launcher/actions/runs/49090809656)

## 依赖许可

`audit-rust-licenses.ps1 -Product` 审核了 Software 的 322 项和 FemtoVG 的 324 项解析依赖、许可文本和嵌套声明。较 v0.13.9 的 Cargo 锁文件仅变更 Velo 自身版本。
