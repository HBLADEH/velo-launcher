# Velo v0.13.7 发行验证

2026-12-10（北京时间）。发行标签由仓库所有者授权推送。

## Windows 11 x64

候选提交 `b352e1fc63c3916fbc54ef5673c0bd09650b2344` 在 Windows 11 x64（Build 26300）运行 `verify-rust.ps1 -Product -SmokeTest`。Software 和 FemtoVG 各通过 159 项 Rust 测试、格式与 Clippy、旧数据兼容、原生集成、PE 元数据以及窗口、输入、业务和页面冒烟。Everything 实际端点测试按默认设置跳过。 [候选提交的 GitHub CI](https://github.com/HBLADEH/velo-launcher/actions/runs/48382938960)

| 渲染器 | 候选 EXE SHA-256 |
| --- | --- |
| Software | `3DFEBDD73312587D868E9C3FEDCC318171732B856E768DD1A85C28AC80A07E66` |
| FemtoVG | `B99044D2EA55F2CA841DB5DE2B7D673CFC5A793851B048CEE72FAC879CB8B771` |

## Scoop 与安装器

在 Windows 11 上以普通用户权限，用 Scoop `fdd8f6a` 和含中文及空格的自定义根目录验证了首次安装、开始菜单快捷方式、两次换版及普通卸载后重装。三个测试包使用同一 Software 候选 EXE，切换后分别启动，设置、固定项和历史文件的 SHA-256 一致。`checkver` 和 `autoupdate` 使用当时的公开稳定版 v0.13.6 核对版本、下载地址和 SHA-256。Windows 10 的 Scoop 实机验收待补充。

系统安装器源码和 NSIS 工具链沿用 v0.13.4 的隔离客户机验收范围。 [既有安装器继承核对](../2026-12-07-v0.13.5/installer-inherited.json)

## 依赖许可

`audit-rust-licenses.ps1 -Product` 复核了 Software 的 322 项和 FemtoVG 的 324 项解析依赖及对应声明文件。锁文件仅更新 Velo 自身版本。
