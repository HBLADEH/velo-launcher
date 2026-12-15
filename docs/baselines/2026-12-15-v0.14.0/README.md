# Velo v0.14.0 本地集成验收

2026 年 12 月 15 日，任务 11。**暂不放行。** [修复后复测](recheck/README.md)中，双渲染器托盘专项、预览与 Product 完整脚本均通过。词组查询、满别名建库和重建回到预算内。按键到可见结果有两组超标，补测未复现，实机项仍有缺口。[33 项验收矩阵](acceptance.md)目前 11 项在表列范围通过，22 项部分覆盖。

下文的执行明细和本目录顶层 CSV 记录首轮候选。首轮有 11 项通过、20 项部分覆盖、2 项失败。FemtoVG 托盘溢出连续两次失败，词组查询和满别名建库、重建[重复超预算](performance.md)。修改后的构建身份、失败尝试、性能和桌面数据单列在 [recheck](recheck/README.md)。

这里的 v0.14.0 是计划目录名。实际包版本为 0.13.10，接手时位于 `main` 的 `f7ca50b73b0436b89feb4afc7a4b64faf2094745`，落后本地 `origin/main` 引用 4 个提交。工作区已有 42 个跟踪文件变更及 7 个未跟踪条目，暂存区空。未拉取、切分支、调整发行策略或创建发行资产。

## 范围和身份

- 00 是对照组。02、03、04 涵盖跨查询建组、一次性保存并启动、补开、全运行报告、空态三步指引。05–07 含五条词组、应用与组合名混拼、按应用 ID 保存搜索别名及编辑。08、09 涵盖单窗口切回、按原方式启动和组合内手动切回。10 是 Ctrl 编号。
- 任务 01 升级观察、任务 12 网址及本地目录直达试验（O1–O5）不在本轮范围。预设模板和推荐软件胶囊已由 v3.2 空态引导替代。未将试验写成已发布功能。
- Windows 11 专业版 Insider Preview 26H2 x64，Build 26340.10147，Session 1，1920 × 1080，96 DPI，Intel Core i7-10700，16 个逻辑处理器，32 GiB 内存，Intel UHD 630，驱动 30.0.100.9805，系统同时列有虚拟显示适配器。电源计划为卓越性能。
- PowerShell 7.7.0，Rust/Cargo 1.99.1，目标 x86_64-pc-windows-msvc，MSVC 14.50.35717，编译器 19.50.35719.0，链接器 14.50.35719.0，SDK 10.0.26100.0，Slint 1.18.1 和 winit。每份程序仅启用一条渲染路径。测试串行，Cargo 构建并发上限 4。
- 四份候选回执均为桌面范围、`WorkspaceDirty=true`，已通过 `Read-VeloVerifiedBuild` 核对源码、exe、元数据和回执。[构建清单](builds.csv)包含完整 SHA-256、UTC 回执时间及任务 00 的两个干净对照。源码列表指纹按回执顺序将每个相对路径、空格、文件 SHA-256、换行拼接后按 UTF-8 计算。四套候选均为同一组 285 个输入。正式发行仍需干净提交的独立回执。
- 桌面副本使用独立实例、数据和热键。保留既有任务 09 预览，未接管或停止。未使用 Velo 正式数据目录。资源脚本按 PID、HWND、程序路径、数据目录和状态校验。旧版应用库补测有一次意外启动，见下文。

## 本次执行

[命令、起止时间、退出码与日志指纹](commands.csv) · [分项计数](checks.csv) · [冻结文件清单](frozen.csv) · [专项结果与指纹](probes.csv)

| 检查 | Software | FemtoVG |
| --- | --- | --- |
| 搜索兼容 | 11 通过 | 11 通过 |
| 预览完整桌面验证 | 211 通过，2 默认忽略 | 211 通过，2 默认忽略 |
| Product 完整桌面验证 | 212 通过，2 默认忽略 | 212 通过，2 默认忽略 |
| 单独运行托盘溢出 | 1 通过 | 首次和空闲复跑各 1 失败，退出 101 |
| 真实 Everything 端点与文件界面 | 通过 | 通过 |
| 组合编辑器和原生探针 | 均通过 | 均通过 |
| Product 跨查询勾选、放弃和设置往返 | 20/20 | 20/20 |
| 旧版与候选共用的应用库入口，受控首页，50 ms 字符间隔 | 各 20/20 | 各 20/20 |

```powershell
$env:RUST_TEST_THREADS = '1'
$env:CARGO_BUILD_JOBS = '4'
. ./scripts/lib/rust-environment.ps1
$environment = Initialize-VeloRustEnvironment
./scripts/test-search-compat.ps1 -Renderer Software
./scripts/test-search-compat.ps1 -Renderer FemtoVG
cargo test --locked --no-default-features --features renderer-software --bin velo-slint tray_overflow_menu_preserves -- --ignored
cargo test --locked --no-default-features --features renderer-femtovg --bin velo-slint tray_overflow_menu_preserves -- --ignored
./scripts/verify-rust.ps1 -SmokeTest
./scripts/verify-rust.ps1 -Product -SmokeTest
```

每次完整验证还包括工具检查、fmt、全目标 Clippy、拒写与数据契约、Windows 原生集成、Release 构建、PE 检查、后台启动、窗口、输入、业务、页面和重启。每套输入、业务、页面断言记录分别为 95、79、118 条，含重复场景，不累加到 Rust 测试数。空文档测试不计数。增量缓存收尾有访问拒绝提示，前述四套验证正常结束。数据契约中的临时文件拒写是预期故障注入。

### 专项依据

- 在空闲默认端点上运行 `scripts/test-everything-ui.ps1`，分别指向两份预览候选、Everything 1.4.1.1015 和新的输出目录。工具 SHA-256 为 `8F853443C0B0E8C144315A27D1E8BF1595BD09CB364393226ACCFE105C0A2C85`。125 个合成文件，覆盖真实查询、分页、模式切换、恢复第 80 行及停用。复用该隔离夹具，核对端点 PID 后对两份 Product 库测试二进制单独执行 `--exact platform::windows::everything::live_query2_exchange_is_opt_in_for_a_machine_with_everything --ignored`，每份 1 项通过，分页 50/50/25。独立测试进程已退出，原有系统服务保持不变。
- [受控窗口逐次记录](windows.csv)包含本轮 168 条。两种 Product 各 80 次正向、4 次边界检查，额外目标启动标记均为零。另测默认开关关闭与组内手动操作，详见[窗口验收](acceptance.md#窗口切回)。
- 分别以 `renderer-software,product` 及 `renderer-femtovg,product` 执行 `cargo build --locked --no-default-features --features <特性> --example launch_groups_editor --example launch_groups_native --example launch_groups_helper`。每种渲染器各运行一次编辑器探针和一次原生探针，参数为新的输出目录，原生探针另传本轮辅助程序路径作为首参。示例是 Debug 组件及受控进程验证，资源对照使用 Product Release。
- 两种渲染器各生成 8 张编辑器截图。复核[空成员](empty.png)、[添加首项](first-member.png)和[暗色结果页](report.png)。图中数据为合成样例。Product 别名弹层两张截图均为 840 × 250，输入框和操作区可见。
- 本地原始日志、隔离文件、辅助程序及未脱敏截图保留在忽略目录 `.dev-data/v0.14-task11/`，任务 00 原件保留在 `.dev-data/v0.14-baseline-f7ca50b/`。本目录只收录脱敏统计、可复查指纹及合成界面。命令时间采用 UTC+8。

### 失败样本与处理

- **旧版补测的意外启动**　使用任务 00 Software 程序从应用库建组，第 6 轮点击成员区后出现 `lifecycle_hidden reason=launch` 和一次成功启动。旧版隔离历史增加一条。已按父 PID 确认意外打开的本机应用属于该探针的子进程，正常关闭窗口并确认退出。此现象与之前记录的旧版点击穿透相符。未将前 5 轮或中断轮计入成功对照。关闭常用与系统模块后，旧版 FemtoVG 无固定项导致首页收缩，坐标保护在发出操作前中止，运行数 0。两次都留在[专项清单](probes.csv)。
- **候选复核**　原首页下两种候选应用库循环分别 20 次，无历史写入或启动事件。另用只含两个受控固定项的首页开展两代对照。连续快速发送合成按键的旧版 Software 两次分别完成 1、2 轮，FemtoVG 两次分别完成 1、5 轮，均因未确认第二成员而中止。另一次旧版 Software 诊断在第 2 轮捕获到筛选文本与发送文本不同，结果只有一行。此证据不足以判断首轮意外启动时的具体原因。候选快速输入各 20 轮完成。正式对照两代均将字符间隔设为 50 ms，点击前额外核对第二行。失败批次没有拼接进完整循环。
- **测量工具**　工作台辅助程序首批未编译通过，第二批对线程描述的成功返回值判断有误，两批均无有效采样。调整辅助程序后要求看到实际工作台显示、关闭和连续隐藏。别名跨版本补测首次链接未使用 Release 库匹配的 thin LTO，按锁定参数重新链接后通过。均未改动候选源码。

## 仍需维护者处理

依据[发行准备](../../rust-slint-release-readiness.md)和项目交接约定，以下事项留到后续授权阶段。

1. 复验真实托盘、按键到显示延迟和[未覆盖的桌面项](acceptance.md)。若决定移出可选功能，应整项撤回后重新执行双渲染器回归。出现误切、抢回前台、数据丢失、重复启动或误提权时先隔离并修复。
2. 对齐主线已有变动，在计划发行时同步 Cargo.toml、Cargo.lock、发行策略与版本说明，核对干净 main、托管 CI、当前发布工作流、环境和实际 runner 条件。重新执行锁定工具链的 Product 桌面验证并检查两份回执。
3. 核查 Slint Royalty-free 2.0、真实 AboutSlint、第三方许可、资源来源与校验值。用锁定 NSIS 在全新目录打包，隔离客户机分别验收安装、升级、恢复、失败回退、卸载和清理。核对旧数据原文、备份失败中止及更新校验。
4. 核对安装器、Software 兼容文件逐字节一致、便携程序身份、许可和 SHA256SUMS。公开批准、带注释版本标签、草稿、上传顺序和远端哈希复核均由维护者另行处理。本次未执行提交、推送、打标签或发布。
