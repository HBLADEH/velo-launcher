# Velo v0.13.5 发行验证

2026-12-07（北京时间）。所有者明确要求发布 v0.13.5，保留已公开的 v0.13.4。

本版重设计设置页并拆分工作台编辑，停用工作台后释放运行线程、热键和窗口资源；启动组合支持单次管理员授权，并修复重复触发和窗口闪屏。

## 桌面与免安装候选

Windows 11 x64、系统构建 26300，使用 Rust 1.99.1、Slint 1.18.1、MSVC 14.50.35717 和 Windows SDK 10.0.26100.0。在干净提交 `0f67b0bf6fecd7b99a7823ae52fd2b20091a8cd3` 运行 `verify-rust.ps1 -Product -SmokeTest`。Software 与 FemtoVG 各绑定 259 项输入，各通过 155 项 Rust 测试，1 项 Everything 实际端点测试默认跳过。格式、Clippy、固化数据契约、NTFS 拒绝写入、原生集成、Release、PE 元数据、启动、窗口、输入、业务、页面与重启检查均通过。 [桌面回执](desktop-candidates.json) · [代码提交的双渲染器托管 CI](https://github.com/HBLADEH/velo-launcher/actions/runs/47830488779)

- Software EXE SHA-256：`F6219FC209561FA178A4AE8E28FBAC370F668395294EC2A42D8AF3F15BB997E8`。
- FemtoVG EXE SHA-256：`6F9965354C3D38FC16009168D976572BC45D07B0BA93502D1AC8EF49936044BF`。

Software 免安装候选在含中文和空格的目录通过首次创建程序旁 `data`、第二次启动转交、移动整个目录后保留配置原文，以及登录启动登记和正式 AppData 状态不变的检查。 [免安装候选回执](portable-candidate.json)

工作台关闭专项验证确认不存在工作台窗口、工作台热键、鼠标监听或应用上下文线程；两枚侧键均直接透传。此次检查没有测量帧率或长期内存曲线。 [工作台停用回执](workspace-disabled.json)

## 许可

`audit-rust-licenses.ps1 -Product` 复核 Software 322 项、FemtoVG 324 项已解析依赖，未知许可拒绝检查、嵌套许可和原生源码范围检查通过。Cargo 锁文件仅改变 Velo 自身版本，未新增依赖。Slint 保留 Royalty-free 2.0 与设置页原生致谢，正式发行继续附带完整许可文本。 [许可摘要](license-review.json)

## 安装器继承范围

当前 `windows/machine-install.ps1` 与 `windows/product-installer.nsi` 的 SHA-256 分别为 `818D5F24F5A80CEA7AF37A404F30268936BDF43AF91A9960577278005FA3EC80` 和 `8C639352CA73CF99572D3E2C5B863F3A5C06CCDAD1F60BA68478ABD5CF9517A4`，与 v0.13.4 隔离客户机验收记录完全相同；NSIS 均为 3.13。本轮没有重新运行真实客户机安装事务，因此安装器事务结论只继承到这些相同源码，不扩展物理 UAC、IME、混合 DPI 或其他机器。发布工作流会从本版 tag 重新构建两个安装器并核验资产。 [继承核对](installer-inherited.json)

## 正式发行

正式 tag 为 `v0.13.5`。GitHub 标签工作流会重新执行双渲染器测试、Release 构建、PE 检查、NSIS 打包、SHA-256 校验和公开 Release 创建。发布后的附件与提交身份会另存回执。