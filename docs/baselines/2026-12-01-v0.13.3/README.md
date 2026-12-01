# Velo v0.13.3 发行验证

2026-12-01（北京时间），Windows 11 x64 26340，Rust 1.99.1、Slint 1.18.1、MSVC 14.50.35717、Windows SDK 10.0.26100.0。

## 桌面候选

在提交 `745073a0c6c1ad7e1e21d18e25c6f33c4cde3f68` 分别验证 Software 和 FemtoVG。每份候选绑定 257 项输入，各通过 143 项 Rust 测试，1 项 Everything 实际端点测试默认跳过。Clippy、固定数据契约、Windows 原生集成、PE 元数据、窗口、输入和业务冒烟均通过，两份候选各通过 58 项页面断言及重启验证。首次运行的 FemtoVG 页面检查在焦点切换后失败，Software 业务检查失焦隐藏后超时。使用同一份候选程序顺序重跑两项失败检查，均通过。 [双渲染器托管 CI](https://github.com/HBLADEH/velo-launcher/actions/runs/46597320587)

- Software EXE SHA-256 `030FD743FCF2BDE54E10769542228FF974E5ECDB892D118FB7D4D33138FD9947`。
- FemtoVG EXE SHA-256 `BF8A07EABD7694D76B853612F594D6BB40F7C0673C1B3786D15567651E463B6D`。

Software 启动候选 ZIP 解压至含中文和空格的目录。以独立进程环境启动，确认在 EXE 旁创建 `data/config.json`，重复启动转交给同一实例。更名并移动目录后重启，原配置文件 SHA-256 保持一致。Velo 登录启动登记和隔离 AppData 中的 Velo 目录状态一致。正式包的哈希及构建提交见发布清单。 [配置与更新说明](../../user-guide.md#使用免安装版)

## 安装器事务

GitHub 托管 Windows x64 26100 的一次性环境使用 NSIS 3.13、合成程序载荷、正式安装脚本以及官方 Go v0.9.11 安装器。独立 NTFS 卷上的中文路径通过新装与卸载、快捷方式 Unicode 字段检查、Go 跨盘接管、两个渲染器切换及原路径回退。替换程序与登记后的故障注入恢复了原程序、登记和快捷方式，原目录未知文件得到保留。旧快捷方式实现曾在该环境拒绝中文路径，改用 Unicode Shell Link 后复验通过。 [安装器事务与构建记录](https://github.com/HBLADEH/velo-launcher/actions/runs/46599197869)

本机 Windows 10 虚拟机的 VMware Tools 未能启动，安装事务验证改用上述隔离托管环境。真实 UAC、物理输入和混合 DPI 的结果以各自构建记录为准。

## 许可

`audit-rust-licenses.ps1 -Product` 复核了 Software 322 项、FemtoVG 324 项已解析依赖。相较 v0.13.2，Cargo 锁文件仅更新 Velo 版本。免安装 ZIP 随同 Software 程序分发项目许可、依赖清单和第三方许可文本。Slint 保留 Royalty-free 2.0 与设置页原生致谢。
