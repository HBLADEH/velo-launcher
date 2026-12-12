# Velo v0.13.9 发行验证

2026-12-12（北京时间）。仓库所有者授权推送 v0.13.9。

## Windows 11 x64 桌面验证

候选提交 `72a093805de3a8fd7604a1b43627c5e5ca9fc1b2` 在 Windows 11 x64 Build 26340 使用锁定的 Rust 1.99.1、MSVC 14.50.35717 和 Windows SDK 10.0.26100.0 执行 `verify-rust.ps1 -Product -SmokeTest`。两种渲染器各通过 173 项 Rust 测试，以及格式、Clippy、数据兼容、原生集成、PE 元数据、窗口、输入、业务和设置页面验证。页面冒烟覆盖匿名统计预览、独立开关和关闭状态重启保留。Everything 真实端点测试按默认设置跳过。

- Software 候选 EXE SHA-256 为 `C71908A8D8199280CB82A28147D6821CCC5AC2CA7AE5F07F57B619FB93409C07`。
- FemtoVG 候选 EXE SHA-256 为 `EBE0EAC013828D3632D4664C0F3D9CF9F9BC3797DB60253DAC9820462B503D16`。

候选哈希对应本机桌面构建。GitHub 托管打包的产物及校验值由发布工作流生成。系统安装器实现和 NSIS 工具链沿用 [v0.13.4 隔离客户机的验收范围](../2026-12-07-v0.13.5/installer-inherited.json)。本轮桌面验证未覆盖真实 IME、混合 DPI 和重新执行系统安装与卸载。

## 依赖许可

`audit-rust-licenses.ps1 -Product` 审核了 Software 的 322 项和 FemtoVG 的 324 项解析依赖、许可文本和嵌套声明。较 v0.13.7 的 Cargo 锁文件仅变更 Velo 自身版本。新增界面图标来自 [Fluent UI System Icons](../../../ui/assets/README.md)，沿用随包分发的 MIT 许可。Cloudflare Worker 独立部署，桌面安装包仅包含客户端。
