# Velo v0.13.6 发行验证

2026-12-09（北京时间）。仓库所有者已确认公开发布 v0.13.6。

## 桌面回归

在 Windows 11 x64（Build 26300）上，对干净的候选提交 `01c9a5536b96eb00526678d86701772e3627992a` 运行 `verify-rust.ps1 -Product -SmokeTest`。Software 和 FemtoVG 各通过 157 项 Rust 测试、格式与 Clippy、旧数据兼容、原生集成、PE 元数据以及窗口、输入、业务和页面冒烟。Everything 实际端点测试维持默认跳过。 [候选提交的 GitHub CI](https://github.com/HBLADEH/velo-launcher/actions/runs/48324472182)

| 渲染器 | 候选 EXE SHA-256 |
| --- | --- |
| Software | `1D41DC016C0A6BA646C315987FAFB78C62A3BE0DFD5CFFDE9EDE04128D60E863` |
| FemtoVG | `10A1AD4435F8A8A9D765E2586569258A581F0B6953797DA222EAC1ABC7592620` |

两个渲染器均以实际 Windows 鼠标和焦点事件验证了跨行拖动、滚动区域边缘自动滚动、旧配置失焦隐藏及开启开关后的失焦保留。在首页按 `Esc` 仍可隐藏窗口。重启后顺序和开关状态均能读回，关闭开关后恢复失焦隐藏。写入失败时保留原有固定顺序的测试也已通过。

## 依赖与安装器

`audit-rust-licenses.ps1 -Product` 分别复核 Software 的 322 项和 FemtoVG 的 324 项已解析依赖，选用的许可、第三方声明文本和生效的依赖树均与 v0.13.5 审查一致。锁文件只更新 Velo 自身版本。 [v0.13.5 许可审查](../2026-12-07-v0.13.5/README.md#许可)

`windows/machine-install.ps1`、`windows/product-installer.nsi` 和 NSIS 3.13 工具链锁定保持原样。安装、升级和恢复事务沿用相同安装器源码的 v0.13.4 隔离客户机验收，本轮桌面实测范围为上面的启动器交互。 [既有安装器继承核对](../2026-12-07-v0.13.5/installer-inherited.json)
