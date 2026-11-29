# Velo v0.13.2 发行验证

2026-11-29（北京时间），Windows 11 x64 26300.10075，125% 缩放。在干净候选提交 `e2b7af2bca1d1384ebe7ed325a86562263b857be` 上使用 Rust 1.99.1、MSVC 14.50.35717 和 Windows SDK 10.0.26100.0 运行 `./scripts/verify-rust.ps1 -Product -SmokeTest`。 [Issue #24](https://github.com/HBLADEH/velo-launcher/issues/24)

- Software 与 FemtoVG 各通过 141 项 Rust 测试，按默认配置跳过 1 项 Everything 真实端点测试。两种渲染器均通过 Clippy、数据兼容、原生集成、PE 元数据、窗口、输入、业务和页面重启冒烟。每份回执包含 257 项源码输入。
- 原生启动器在 125% 缩放下宽 1050 物理像素，即 840 逻辑像素。输入冒烟覆盖八列导航、窄视口列数计算、滚动跟随与固定按钮。页面冒烟覆盖搜索网格和设置保存后重启。
- 本机候选 exe 的 SHA-256 为 Software `A5CFAB96C8BD95B1025654326BE3FC2AC583A8EE5A11EA652D1C75C5EC4C60FC`，FemtoVG `37E432BF7C2DB8C1BBC6AB8D79CA996BEB795587A41404551051EC9FCB198238`。公开安装包的构建身份和 SHA-256 以发行清单为准。
- 工作台屏幕取色专项在测试窗口被遮挡时退出，未启动待测程序。Windows 10、真实 IME、实体侧键、混合 DPI 和安装事务的结论以各自的构建记录为准。 [G4 机器验收](../2026-11-07-slint-rs14/machine-completion-2026-11-14/g4-acceptance.md)

![Windows 11 上的八列深色搜索网格](launcher-grid-dark.png)

截图由 Software 正式身份的页面冒烟在隔离配置下采集。

## 许可审查

- `audit-rust-licenses.ps1 -Product` 审核了 Software 322 项及 FemtoVG 324 项已解析依赖，回执对应上述候选 exe。Slint 继续采用 Royalty-free 2.0，设置 → 关于保留原生 Slint 致谢。 [许可选项与嵌套声明](../2026-11-07-slint-rs14/completion-2026-11-13/license-review.md)
- 相比 v0.13.1，锁文件只更新应用版本。第三方依赖、资源、许可证和锁定的 NSIS 版本一致。所有者于 2026-11-29 授权发布该补丁版本。 [版本说明](../../releases/0.13.2.md)
