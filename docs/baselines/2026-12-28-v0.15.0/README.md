# Velo v0.15.0 候选验证

2026-12-28，Windows 11 专业版 x64，系统构建 26300，Ryzen 9 9900X3D，平衡电源计划。使用仓库锁定的 Rust 1.99.1、MSVC 14.50.35717、Windows SDK 10.0.26100.0 和 Slint 1.18.1。验证对象为 `codex/velo-v0.15` 上 `34815b5` 加本次工作区改动。未打标签，未批准公开发布。

- [版本计划](../../plans/velo-v0.15/README.md)纳入 04、07，覆盖 [51 项 P0 与 5 项 P1](../../plans/velo-v0.15/acceptance.md)。[Mirror酱及 M1–M5](../../plans/velo-v0.16/distribution.md)已移至 v0.16。GitHub 在线更新与系统安装升级回退已由用户确认通过。
- 兼容对照为 v0.14.1 标签 `dd9805d`。性能对照取首个功能提交前的 `d2cb5eb`，相对设计核对点 `dbdcbc1` 仅有文档变化。两者都已包含 v0.14.1 发布后提交的两步建组、跨日活跃和「体验改善」页。
- [兼容样本](../../../tests/fixtures/compat/rs08.json) SHA-256 为 `C9C3DB744C175C8630B8EACC0143B555CE3390F77E4580B9F913F3891B73A0C5`。[直达样本](../../plans/velo-v0.15/direct-open-cases.json) SHA-256 为 `ED2E55B8686C2D3F2227A6F9E83706DCF5CA2C066A0FCC4910D4F688F39AC135`。

[增补验证与原始数据](follow-up.md) · [按步骤执行手测清单](manual.md)

## 桌面和打包结果

`./scripts/verify-rust.ps1 -Product -SmokeTest` 通过。两份桌面回执绑定相同的 307 个构建输入，均为未提交工作区的本机验证。[回执与 SHA-256 摘要](checks.json)记录了程序、Cargo 元数据、许可报告、安装器及免安装包的指纹。正式发布需在最终提交上重新验证。

| Product | EXE 字节 | 常规测试通过 / 失败 / 忽略 | 输入 / 业务 / 页面断言 | 解析依赖 / 活跃依赖 |
| --- | ---: | --- | --- | --- |
| Software | 19,943,936 | 259 / 0 / 3 | 104 / 98 / 131 | 322 / 248 |
| FemtoVG | 19,442,176 | 259 / 0 / 3 | 104 / 98 / 131 | 324 / 258 |

- 格式、Clippy、原生集成、PE 资源、后台启动、业务界面和页面重启检查通过。两种渲染器另跑 `test-search-compat.ps1` 各通过 11 项，范围与常规测试有重叠。数据兼容测试中的 NTFS 拒写按预期触发。
- 三项默认忽略测试均已在两种渲染器分别单跑通过，覆盖托盘溢出菜单、更新进度交接和 Everything 真实 IPC。更新交接使用临时程序副本。
- 两种渲染器的 `audit-rust-licenses.ps1 -Product` 和 NSIS 3.13 内部候选打包均通过，收集后缺失的依赖许可文本为 0。逐一核对两份载荷的 9 个清单条目。按现有免安装布局另外组装 Software 测试包，解压核对 599 个文件和程序版本。未运行安装器，未写入正式安装目录。

## 人工验收进展

2026-12-29，用户确认搜索直达、计算器、混合建组、组合派发、单项重试、中文输入法、双击呼出、工作台、重启持久化九项手测均成功。[验收记录与专项步骤](manual.md)保留分项结果。反馈未区分系统与渲染器，也未提供建组计时和 K2 逐项次数。

## 自动化覆盖与原始缺口

| 编号 | 本轮自动化覆盖 | 自动验证时待实机核对的范围（手测进展见上） |
| --- | --- | --- |
| B1–B3 | 记录源码起点、工具链和样本。用合成应用目录重建内存对照 | 同机旧版的完整桌面、资源和真实升级基线 |
| A1–A5 | 旧组读写、首次升级与备份恢复、环和深度、共享分支与冲突、容量边界、删除失败回滚及去重 | 真实旧配置跨版本回退、删除时的交互和失效绑定 |
| A6–A9 | 模拟授权与拒绝、并发和取消、真实目录检查、报告过期、单项重试、历史计数 | 真实 UAC、浏览器与目录混合派发、窗口切换和重复触发 |
| E1–E3 | 选择草稿、混合成员、保存和失效回执，双击只提交一次，超时与失焦不补启动 | 实体键鼠完成 60 秒混合建组、真实文件选择器与失焦场景 |
| W1–W2 | 稳定组合 ID、旧配置读取与动作往返、面板、热键冲突、首次保存备份与失败重试 | 短按、长按、取消、改名和同名重建实操，工作台授权焦点 |
| D01–D26、S1–S3 | 26 条固定输入逐项检查分类、模拟探测和派发次数。补充 2,048/2,049 字符边界与探测中途取消 | 真实映射盘、重解析点、默认浏览器、IME、Everything 往返、跨屏以及连续按键 |
| C1–C3 | 运算优先级、15 位有效数字、科学计数法、非零下溢、幂链及词法上限 | 真实剪贴板占用、收起选项两态、长按与失焦 |
| K1–K3 | 边界时间、自动重复、跨侧超时、干扰取消、失效信号、监听回滚与普通热键冲突 | Ctrl、Alt 各 20 次实体双击及 100 次干扰，含 AltGr、菜单、全屏、游戏、真实输入法 |
| R3–R4 | 本机 Windows 11、GitHub 版本及渲染器匹配、备份失败拦截、[使用指南](../../user-guide.md)和[版本说明草稿](../../releases/0.15.0.md) | Windows 10、100%/150% 混合 DPI、隔离客户机上两个系统包从 v0.14.1 升级并回滚、最终发行审批 |

## 组合专项与截图

两种渲染器各以 Product 特性构建 Debug 示例 `launch_groups_editor`、`launch_groups_native` 和 `launch_groups_helper`。编辑器验证 4 个直接成员展开为 5 项，过期选择器回执被忽略。双击提交一次，等待快照 2 秒超时及失焦后均未派发，正常完成派发一次。

原生探针仅启动隔离的测试程序。[两次运行的结果文件](native-groups.json)逐字节相同。两应用组合三轮分别派发 2、1、0 次，嵌套组合应用分别派发 3、1、0 次。目录不存在时未调用 Shell，单项重试派发一次，子组合历史计数为零，辅助进程全部退出。

| 构建 | 浅色 | 深色 |
| --- | --- | --- |
| Software 组件探针 | [选择混合成员](mixed-picker-light.png) | [命名与展开预览](mixed-naming-dark.png) |
| FemtoVG Product Release | [应用搜索与已选成员](femtovg-mixed-light.png) | [双击修饰键选项](femtovg-hotkey-dark.png) |

## R1 内存搜索与建库

[测量程序](catalog_bench.rs)使用固定时钟、空历史、4 个固定项、12 个查询词和 1,000 / 10,000 项合成应用库。两种 Product 渲染器分别链接开工版和候选版的 Release 库。每轮每个规模各首建、保留旧快照重建 30 次，预热后每词查询 100 次。核对每条查询的有序结果 ID。首建与重建只计 `Catalog::new`，搜索只计 `Catalog::search`。磁盘发现和全进程冷启动不在此表内。呼出与按键至可见结果另见[屏幕测量](follow-up.md)。

先测开工版、再测候选版，第二轮顺序相反。合并两轮后每个渲染器、版本和规模各有 2,400 次查询、60 次首建和 60 次重建。[原始记录](measurements.csv.gz)包含两个方向的全部 20,160 条数据。开工版与候选版的有序命中全部一致。单位为 ms，表中每格为开工版 → 候选版。

| 渲染器与规模 | 查询 P50 | 查询 P95 | 首建中位数 | 重建中位数 |
| --- | --- | --- | --- | --- |
| Software 1k | 0.1057 → 0.1064 | 0.1401 → 0.1429 | 1.4204 → 1.4263 | 1.4051 → 1.3851 |
| Software 10k | 1.1549 → 1.1603 | 1.4576 → 1.4871 | 14.8736 → 14.7378 | 15.3049 → 15.1351 |
| FemtoVG 1k | 0.1036 → 0.1068 | 0.1369 → 0.1408 | 1.4215 → 1.4281 | 1.3678 → 1.3901 |
| FemtoVG 10k | 1.1519 → 1.1604 | 1.4598 → 1.4945 | 14.5530 → 14.8156 | 15.0462 → 15.3191 |

查询 P95 最大增幅 2.8%，首建与重建中位数最大增幅均为 1.8%，在 10% / 15% 的预算内。首个样本生成后，汇总脚本因默认 GBK 编码读取中文失败，改用 UTF-8 重新读取同一文件并继续采集，没有丢弃计时记录。

复测时在两个源码目录分别初始化锁定环境。将本目录的测量程序放在两个构建均可读取的位置，使用不同的输出目录。以下为单次 Software 的命令，替换渲染器并交换版本顺序可重跑另一组。

```powershell
. ./scripts/lib/rust-environment.ps1
$environment = Initialize-VeloRustEnvironment
$bench = 'docs/baselines/2026-12-28-v0.15.0/catalog_bench.rs'
$artifacts = cargo build --release --locked --lib --no-default-features --features renderer-software,product --message-format=json
$library = ($artifacts | ConvertFrom-Json | Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'velo_slint' }).filenames | Where-Object { $_ -like '*.rlib' }
rustc --edition 2024 --target x86_64-pc-windows-msvc -C opt-level=3 -C codegen-units=1 -C panic=abort -C target-feature=+crt-static -C lto=thin -L dependency=target/x86_64-pc-windows-msvc/release/deps -L dependency=target/release/deps --extern "velo_slint=$library" $bench -o target/catalog-bench.exe
./target/catalog-bench.exe target/catalog-first.csv
```

## R2 后台隐藏抽样

以独立实例、临时数据目录和独立热键运行 Product Release，关闭自动检查、匿名统计、双击呼出和 Program Files 扫描。传入 `--background --measurement-business --measurement-stdio` 及独立测量日志。启动缓存有 1,000 条合成应用，后台随后发布 215 项，索引状态带有警告。窗口保持隐藏，测量接口的数量仍为 1,000。启动 5 秒后确认扫描结束，按 1 秒间隔采集 60 秒，共 61 个观测点。测量结束后均正常退出并移除托盘图标。

| 原始记录 | Private Bytes 中位数 | 工作集中位数 | 句柄 / 线程中位数 | 进程 CPU 时间增量 |
| --- | ---: | ---: | ---: | ---: |
| [Software](software-idle.csv) | 7.48 MiB | 40.40 MiB | 388 / 16 | 0.000 s |
| [FemtoVG](femtovg-idle.csv) | 61.12 MiB | 80.86 MiB | 510 / 18 | 0.031 s |

这是同机冒烟期间的后台抽样。另见[四阶段的开工版对照、同名复测与 GPU 记录](follow-up.md)。完整可选功能组合和 FemtoVG 内存波动仍待复核。

## 发布前专项与后续工作

2026-12-29，用户确认系统安装升级与回退、真实 UAC 提权、Windows 10 与混合 DPI、GitHub 在线更新四项专项手测均通过。 加上日常功能九项，共 13 类手测通过。

2026-12-29 补跑了两种渲染器的更新、故障恢复和文件回退，核对免安装及 Scoop 数据目录。详见[专项结果](preflight.md)与[专项手测记录](preflight-manual.md)。

1. 建组用时、双击命中与误触次数未提供，保留为未记录。实际 Scoop 包管理器升级未单独确认。
2. 最终提交确定后重新执行双渲染器构建和验证，核对发行资产与校验清单。
3. 固定桌面索引内容，复核 FemtoVG 多实例波动和完整可选功能负载，正式发行单独审批。出现数据丢失、误派发、凭据泄漏或跨包安装时停止放行。
