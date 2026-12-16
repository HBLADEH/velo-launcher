# Velo v0.14.0 发行验证

2026-12-16（北京时间），仓库所有者要求将当前主线整理提交、推送并发布版本标签。上一版为 v0.13.11，本次按已合入的 v0.14 功能发布 v0.14.0。

## 程序与许可

版本号调整前，提交 `9c5d29e` 对应程序已通过两轮 `./scripts/verify-rust.ps1 -Product -SmokeTest`。Software、FemtoVG 各通过 221 项 Rust 测试，另有 3 项默认忽略。每个渲染器各通过 97 项输入、79 项业务和 127 项页面断言。核对了 290 个构建输入，见[性能与桌面复验](../2026-12-16-launcher-memory/README.md)和[第二轮回执指纹](../2026-12-16-launcher-memory/recheck-checks.csv)。本次发行只调整包版本、说明和发行策略。上述程序包版本为 0.13.11，发行程序由版本标签对应的托管工作流另行构建和验证。

对第二轮两个 Product 构建执行 `scripts/audit-rust-licenses.ps1 -Product`，复核依赖许可选项、嵌套声明与原生文件范围。较 v0.13.11 未更换 Cargo 依赖。保留 Slint 的 AboutSlint 和第三方许可。

| 渲染器 | 解析包数 | 活跃依赖树包数 | 本地许可复核报告 SHA-256 |
| --- | ---: | ---: | --- |
| Software | 322 | 248 | `63D0D99BB7423461EF91D9F092D0EFE821108775F32A53299432D9B29BC6C981` |
| FemtoVG | 324 | 258 | `410FB7B3848668A2DE8FBCFE46EB2FAE93D1435D0BCC266AAA6FB41C3CAD4565` |

## 安装与适用范围

沿用[已通过的 G4 机器范围](../2026-11-07-slint-rs14/machine-completion-2026-11-14/g4-acceptance.md)。本次机器安装脚本与[安装器优化验证](../2026-12-15-installer-performance/optimized.md)的 SHA-256 一致。隔离回归覆盖两种回滚格式、损坏归档拒绝恢复和完整归档恢复。未重做真实 UAC、系统覆盖安装、卸载和旧版回退。

保留[早期集成记录](../2026-12-15-v0.14.0/README.md)与[当时的复测](../2026-12-15-v0.14.0/recheck/README.md)。按键到可见像素的波动、真实 IME、混合 DPI、Windows 10 和其他显卡驱动未在本轮重新验收。本机应答计时只测到应用回调。发行批准不改变这些测试的覆盖范围。
