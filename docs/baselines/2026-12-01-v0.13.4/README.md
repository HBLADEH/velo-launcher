# Velo v0.13.4 发行验证

2026-12-01（北京时间）。所有者选择以新补丁版 v0.13.4 发布，保留已公开的 v0.13.3。

已实现安装目录预检查、按目录独立登记与快捷方式、缺失程序目录的重装恢复，以及正在运行副本的更新定位。旧版本结果保持各自构建身份。

## 桌面与免安装候选

Windows 11 x64、系统构建 26340，使用 Rust 1.99.1、Slint 1.18.1、MSVC 14.50.35717 和 Windows SDK 10.0.26100.0。在干净提交 `4f559ec3222766028ecf142d154cc31ef82cc7da` 运行 `verify-rust.ps1 -Product -SmokeTest`，限制 Cargo 同时编译两个任务。Software 与 FemtoVG 各绑定 257 项输入，各通过 145 项 Rust 测试，1 项 Everything 实际端点测试默认跳过。格式、Clippy、固化数据契约、NTFS 拒绝写入、原生集成、Release、PE 元数据、窗口、输入、业务、页面与重启检查均通过。 [候选回执](desktop-candidates.json) · [代码提交的双渲染器托管 CI](https://github.com/HBLADEH/velo-launcher/actions/runs/46662480912)

- Software EXE SHA-256：`DB0E958CE0A29C38448463C5E8DA9892B69C4AD7D7CAF19D21314CBC0DEB1EC3`。
- FemtoVG EXE SHA-256：`E8F16AA9ED26F5B279B97A277C5C72341CF917FAE1373AC2108FD789202775E6`。

首次在准备提交上运行时，FemtoVG 的功能检查通过，但写入验收文档改变了工作区状态，完整入口因此拒绝生成成功回执。随后在上述干净提交上完整重跑通过，保留[首次尝试的身份与失败原因](desktop-first-attempt.json)，不将其记为完整通过。

Software 免安装候选在含中文和空格的目录通过首次创建 `data`、第二次启动转交、移动整个目录后保留配置原文，以及隔离 AppData 和登录启动登记不变的检查。此回执绑定候选 ZIP 与 EXE，正式 ZIP 的身份以发行清单为准。 [免安装候选回执](portable-candidate.json)

正式发包要求在批准提交上重新运行完整验证并核对当前源码输入，实际安装包、免安装 ZIP、EXE 和构建提交由 `release-manifest.json` 与 `SHA256SUMS.txt` 绑定。

## 正式发行

正式来源为 `59ae72f3d54b4acbaa8b8baff97b9f6e27ce3a1c`。在该干净提交上重新运行双渲染器完整桌面验证并使用锁定 NSIS 生成发行包，[正式桌面回执](desktop-release.json)独立记录本轮 EXE 与源码身份。正式免安装 ZIP 通过启动、重复启动转交及目录搬移检查，见[正式免安装回执](portable-release.json)。

[main CI](https://github.com/HBLADEH/velo-launcher/actions/runs/46670755769)与[标签发布工作流](https://github.com/HBLADEH/velo-launcher/actions/runs/46675664652)通过。带注释的 `v0.13.4` 绑定预上传校验清单，发布任务核验同一批本机验收产物后公开。[GitHub Release](https://github.com/HBLADEH/velo-launcher/releases/tag/v0.13.4)的七项公开附件已实际下载，与本地发行包和 GitHub 返回的 SHA-256 逐项一致，最新版入口指向本版。 [正式发行与附件回执](published-release.json)

## 许可

`audit-rust-licenses.ps1 -Product` 复核 Software 322 项、FemtoVG 324 项已解析依赖，未知许可拒绝检查、嵌套许可和原生源码范围检查通过。Cargo 锁文件仅改变 Velo 自身版本，未新增依赖。Slint 保留 Royalty-free 2.0 与设置页原生致谢，正式发行继续附带完整许可文本。 [许可摘要](license-review.json)

## 隔离安装事务

[GitHub 托管验收](https://github.com/HBLADEH/velo-launcher/actions/runs/46666369155)在一次性 Windows Server 2025 x64、系统构建 26100、独立 NTFS 卷上运行 NSIS 3.13 和未经替换的正式安装源码。使用合成程序载荷和 SHA-256 固定的官方 Go v0.9.11 安装器，覆盖并发拒绝、被占用程序、Go 原位接管与回退、两个渲染器切换、中文和空格目录、两份安装独立更新与卸载、手动删除目录后的重装，以及替换程序与登记后的故障恢复。测试没有运行真实 Velo 产品会话，不能据此声明 UAC、IME 或桌面输入验收。

目录预检查通过尚不存在的中文路径与受保护的已有目录；拒绝普通用户可写、普通用户所有、目录链接和网络路径，检查本身不创建目标目录。登记、程序、快捷方式和用户数据的断言见[总回执](installer-acceptance.json)及各阶段回执。

验收提交 `375ae5fdeb7ae298940d4f2e198638efb373e183` 的 `windows/machine-install.ps1`、`windows/product-installer.nsi` 和 `src/` 与准备提交 `3c5822a22d0570ec8921d4d17256cb4e1c0f8fdd` 完全一致。验收封装曾因前置拒绝无事务回执、两组样例共用原始 Go 档案、清理断言及 SID 类型错误而中断；另一次下载遇到 CDN 过期重定向。修正封装后完整复验通过，保留[原始运行历史与原因](installer-run-history.json)。前置拒绝的直接卸载退出码检查同步回维护中的客户机脚本。

本机仅检查目录的 NSIS 测试副本编译通过；computer-use 在重新选择窗口后仍返回 `failed to activate captured window`，未完成安装向导截图检查，已关闭测试副本。物理 IME、混合 DPI、真实 UAC 和其他机器不扩展本轮结论。
