# Velo v0.14.1 发行验证

2026-12-19（北京时间），仓库所有者要求在合并主线后发布下一版标签。上一版为 v0.14.0。

## 桌面和许可

版本调整前，干净主线 `1d8eaa4` 通过 Windows CI 和本机 `./scripts/verify-rust.ps1 -Product -SmokeTest`，两种渲染器均通过 Rust 测试、兼容检查、原生集成、Release 构建以及输入、业务和页面冒烟。默认忽略的专项不计为通过。下表记录的是包版本仍为 0.14.0 的本机 Product 构建。v0.14.1 发行包由标签对应的托管工作流另行构建。

两种构建均通过 `scripts/audit-rust-licenses.ps1 -Product`。相较 v0.14.0，新增 windows-sys 的 Win32_System_ProcessStatus 功能，依赖版本未变。保留 AboutSlint 和第三方声明。[新增图标](../../../ui/assets/README.md)随项目使用 MIT 许可。

| 渲染器 | 解析依赖 | 活跃依赖 | 许可报告 SHA-256 | 本机程序 SHA-256 |
| --- | ---: | ---: | --- | --- |
| software | 322 | 248 | 6CC5696CCD396108784F6B75E2937524FF40319BB387B92159DA9DE20613112C | 913646C43D7F963930E7245F416AFD5E177462E6C811D0C11A05DD3653C442EA |
| femtovg | 324 | 258 | D5FB4B59C2D4ECB43B2322D81763A546A60374485A134F76A3F4BA02CF86B6E9 | 6A8BD50971B62147F50EA03A2E8C754997B04E9C16F81397EEAFFE4348E13C49 |

## 适用范围

沿用[已通过的 G4 机器范围](../2026-11-07-slint-rs14/machine-completion-2026-11-14/g4-acceptance.md)。在版本调整前的预览构建上另行检查了 Windows 11 深浅主题菜单、模拟隐藏图标面板输入、工作台拖动和手势展开。工作台测试使用调整了前台窗口和截图等待的本地脚本副本。未重新验收 Windows 10、混合 DPI、真实 IME、UAC 和覆盖安装。
