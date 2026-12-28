# Velo v0.15.1 · 启动组合窗口布局分阶段 Codex 提示词与手测清单

<a id="top-guide"></a>

[产品设计](window-layout.md) · [开发计划与验收](window-layout-development.md) · [WL01 原型验证记录](wl01-prototype-findings.md) · [反馈与返修模板](#feedback)

**WL01 双门禁原型已在当前分支（`velo-v0.15.1-window-layout`）通过实机验证**（含真实单次 UAC 与 UIPI 双向层序），v0.15.1 正式按**完整候选（WL02–WL08）**推进。

**在另一台电脑开工**：拉取并切到分支 `velo-v0.15.1-window-layout`，**第一次直接复制 [WL02](#wl02) 的整段提示词发给 Codex 即可**。每次只发一段，等 Codex 完成代码、自动检查、隔离入口与验证回报，再按下方清单核对；每段都可在新对话中独立发送，无需重贴原计划。

| 发送顺序 | 阶段与提示词 | 目标交付 | 对应验收矩阵 |
| --- | --- | --- | --- |
| 已完成 | WL01 · 双门禁原型（见[验证记录](wl01-prototype-findings.md)） | Gate 1（DWM/DPI/最大化/钩子/三件套）+ Gate 2（受限管道/自毁/真实 UAC+UIPI） | 原型门禁 |
| 1 | [WL02 · 原组资格、v3 模型与草稿迁移](#wl02) | `layout_eligibility`、`group_layout.rs` 模型、草稿代次、v3 迁移与按源版本备份 | L02–L04、L15 |
| 2 | [WL03 · 原生窗口探测、显示器采集与记录](#wl03) | `QueryDisplayConfig` 哈希键、`running_program` 识别、`RunningWithoutWindow`、采集 | L01（采集）、L06、L07、L16 |
| 3 | [WL04 · DWM 几何映射、恢复、层序与用户干预](#wl04) | 视觉外框 + 动态 `frame_inset`、`SetWindowPlacement`、DPI 补偿、分区 Z-Order、`MsgWait` 钩子 | L01、L06、L08–L11 |
| 4 | [WL05 · 一次性提权命名管道会话与跨权限层序](#wl05) | 受限 DACL 命名管道、按需预探测（`integrity > own`）、父进程句柄自毁、UIPI 白名单层序 | L12–L13 |
| 5 | [WL06 · 服务并发解耦、报告、历史与隐藏策略](#wl06) | `group_busy` / `action_busy` 解耦、独立布局 worker、分阶段历史落盘、全运行隐藏分支 | L02、L05、L11（并发）、L14、L16 |
| 6 | [WL07 · 统一操作菜单、Slint 编辑区与矢量缩略图](#wl07) | 卡片菜单收口至 `context_menu.rs`、编辑折叠区、纯声明式矢量缩略图、直达滚动、结果列 | L04、L17–L18 |
| 7 | [WL08 · 双渲染器总验收、双屏/Win10-11 复验与文档](#wl08) | L01–L18 全矩阵、两渲染器 Product 校验、指南/发行说明与基线归档 | L01–L18 全部 |

<a id="common"></a>

## 每段提示词共用的交付要求

**Codex 负责**先读仓库约定（`docs/rust-engineering.md`、`docs/development.md`）与 `docs/plans/velo-v0.15.1/` 下的三份设计/原型文档，核对 `.dev-data/v0.15.1-worklog.md`、实际源码和当前未提交改动。每段**只做指定任务，不自动推进到下一段**。

- **WL01 已验证的 5 条硬约束（全阶段必须遵守，不得回退）**：
  1. 可见普通窗统一以 `DWMWA_EXTENDED_FRAME_BOUNDS` 视觉框存储与夹紧，写入前实时计算 `frame_inset = GetWindowRect - ExtendedFrameBounds`（随 DPI 变化，禁止硬编码 `7 px`）。
  2. `WINDOWPLACEMENT.rcNormalPosition` 为外框工作区坐标，存取须同步做主屏工作区偏移 `rcWork - rcMonitor` 与 `frame_inset` 双向换算；最大化/最小化还原优先用 `SetWindowPlacement` 一步到位（无闪烁、不抢焦点）。
  3. 布局线程监听 `SetWinEventHook(WINEVENT_OUTOFCONTEXT)` 必须用 `MsgWaitForMultipleObjectsEx` + `PeekMessageW` / `DispatchMessageW` 泵消息，禁止 `thread::sleep` 阻塞。
  4. 按需提权预探测必须判断 **`integrity > own_integrity`（如 `>= 0x3000`）**，严禁用 `!=`（VS Code / Chrome / Edge 沙箱子进程带 `0x0000` / `0x1000`）；`wt.exe` AppExecLink / `shell:AppsFolder` 包应用一期保持诚实排除提示。
  5. 混合权限批次的组内 Z-Order 由提权侧严格按本次白名单统一串联（普通进程调用 `SetWindowPos(normal, admin)` 必报 `ERROR_ACCESS_DENIED (5)`）；提权子进程主循环必须把父进程句柄（核验 `born()`）放入 `WaitForMultipleObjects` 实现毫秒级自毁。
- **构建与验证**：使用锁定工具链（先 `. ./scripts/lib/rust-environment.ps1; $null = Initialize-VeloRustEnvironment`）。每段至少通过 `cargo fmt --all -- --check`、`cargo clippy --locked --all-targets -- -D warnings` 与 `cargo test --locked`；涉及界面、焦点、菜单、输入或窗口改动时运行 `./scripts/verify-rust.ps1 -SmokeTest`；WL08 运行 `./scripts/verify-rust.ps1 -Product -SmokeTest`。保持 `Cargo.lock` 锁定不引入未经评审的新 crate。
- **测试隔离与桌面安全**：严禁操作用户真实工作窗口、正式 `%LOCALAPPDATA%\Velo` 或其子目录。预览与原生测试必须使用独立 `--instance-id`、`--data-dir`、不冲突热键及受控测试程序（可复用 `examples/wl01_test_window.rs`）。自动检查结束须清理自建测试进程与句柄。
- **本地工作记录**：先确认 `.dev-data/v0.15.1-worklog.md` 被 Git 忽略，按阶段追加记录（不覆盖旧条目）：任务编号、基线提交、变更文件、执行命令、自动/模拟/实机分类结果、未测项与下步建议。严禁把「模拟通过」写成「实机通过」，不记录个人路径、窗口标题、命令行敏感参数或显示器原始硬件路径。
- **权限边界**：未经另行指令，不提交、不推送、不打标签、不改发布批准状态。

**你负责**按本轮回报做对应的实机/交互核对，并把精简反馈发回给 Codex 登记后再进入下一段。如出现**错移窗口、含子组触发布局、非预期提权、重复启动、数据损坏、遗留管理员进程或无法取消**，立即停用构建并使用[返修模板](#feedback)。

---

<a id="wl02"></a>

## 1. WL02 · 原组资格、v3 模型与草稿迁移

**任务 WL02　对应矩阵 L02–L04、L15**　纯核心模型、资格裁决、草稿生命周期与持久化兼容，不碰 Win32 写入与 Slint 页面。

### 发给 Codex

```text
在 HBLADEH/velo-launcher（分支 velo-v0.15.1-window-layout）执行 Velo v0.15.1 任务 WL02，对应验收 L02–L04、L15。
先读 docs/rust-engineering.md、docs/plans/velo-v0.15.1/ 下的 window-layout.md、window-layout-development.md、wl01-prototype-findings.md 和 CODEX-PROMPTS.md 的共用要求与 WL02 小节，检查 .dev-data/v0.15.1-worklog.md。只执行 WL02，不推进 WL03。

本段实现范围：
1. 新增 src/core/group_layout.rs，定义窗口布局数据模型（WindowLayout / WindowPlacementRecord / ShowState / LayoutMode / LayoutEligibility / EligibilityReason / 坐标与万分比纯结构体与校验），实现纯函数 layout_eligibility(raw_group, mode)，确保：
   - 原始成员含 Target::SubGroup 时优先级最高，直接返回 ContainsSubGroup（不得从展开结果推断）；
   - 无直接应用返回 NoApplications；
   - 仅恢复忽略 enabled 开关，完整启动要求有有效记录且 enabled=true，重试或强制启动永不附带布局任务。
2. 在 src/core/launch_groups.rs 与 src/core/launch_groups/wire.rs 的 Group<M> 上增加可选 layout 字段，补齐 map_members 字段传递、Group::validate（app_id 唯一且属直接应用、z_rank 连续无重复、非零尺寸、宽整数溢出检查、空清单移除 layout、反序列化拒绝显式 null、保留未知字段）。
3. 升级 launch-groups.json 到版本 3（v3 沿用 v2 的 Action 编码）：
   - 仅首次实际保存有效 layout 时才升级到 v3；仅阅读/取消/编辑无布局组不升级；
   - 修正 Collection::with_group，确保 v3 后续编辑混合组绝不降级回 v2；
   - 扩展 before_commit 备份，覆盖 v1→v3（前缀 launch-groups-v1）和 v2→v3（前缀 launch-groups-v2），保留原 v1→v2；备份失败或文件外部变更时中止提交；
   - 核对未来版本/损坏文件保留原件策略及「设置 → 备份与恢复配置」对 v3 的导入导出兼容；旧版本同名未知字段不得直接作为有效布局执行。
4. 在 Draft 补齐布局草稿操作（应用采集、开关切换、清除、添加子组合时立即停用并递增代次使迟到采集回执失效、未保存撤销添加恢复原开关、保存含子组合时停用并裁掉非直接应用记录、移除最后一个子组合后自动恢复保持关闭、删除直接应用同步移除其记录并在最后一条移除后清空布局）。
5. 在 src/core/launch_groups/graph.rs 增加嵌套回归测试，证明展开与管理员合并行为零回归。

补齐覆盖 L02–L04、L15 规则与边界的单元测试，在锁定工具链下运行 cargo fmt --all -- --check、cargo clippy --locked --all-targets -- -D warnings 与 cargo test --locked。追加 .dev-data/v0.15.1-worklog.md 后汇报结果、变更文件与待验项并停下，不提交不推送。
```

### 你来验收

- [ ] **1. 核对版本与兼容测试**（L15）　看 Codex 汇报的 v1→v3、v2→v3 备份前缀（`launch-groups-v1` / `launch-groups-v2`）、v3 编辑不降回 v2、未知字段保留与损坏/未来版本原件保护测试。
- [ ] **2. 核对子组合禁用规则**（L02–L04）　确认含子组合快照即使强行带 `enabled=true` 也会被 `layout_eligibility` 拦截，添加/撤销/移除子组合的草稿状态机全部有测试覆盖。

**反馈填空**　WL02，自动测试 __，兼容与子组合边界 __。 异常或未测 __。

[回到发送顺序](#top-guide) · [反馈与返修](#feedback)

---

<a id="wl03"></a>

## 2. WL03 · 原生窗口探测、显示器采集与记录

**任务 WL03　对应矩阵 L01（采集）、L06（探测）、L07、L16**　只读原生采集与窗口身份裁决，尚不移动任何窗口。

### 发给 Codex

```text
在 HBLADEH/velo-launcher（分支 velo-v0.15.1-window-layout）执行 Velo v0.15.1 任务 WL03，对应 L01（采集部分）、L06（探测部分）、L07、L16。
先读 docs/rust-engineering.md、docs/plans/velo-v0.15.1/ 下的 window-layout.md、window-layout-development.md、wl01-prototype-findings.md 和 CODEX-PROMPTS.md 的共用要求与 WL03 小节，检查 .dev-data/v0.15.1-worklog.md。只执行 WL03，不推进 WL04。

本段实现范围：
1. 新增 src/platform/windows/group_layout/（按职责拆出显示器采集、窗口枚举/身份核验、采集快照），并从 window_switch.rs、geometry.rs、processes.rs 抽取复用的进程身份、顶层窗口筛选、工作区与 DPI 查询，严禁破坏原有 window_switch 的保守切回语义。
2. 显示器采集：复用 WL01 验证过的 QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS) + DisplayConfigGetDeviceInfo 方案，对 monitorDevicePath 做本地截断 SHA-256 生成 monitor_key（同型号碰撞按拓扑坐标排序消歧），采集 primary、monitor_px、work_px、dpi；禁止持久化原始设备路径、HMONITOR、HWND、PID、标题或截图。
3. 窗口识别与采集（严格遵守 WL01 实测结论）：
   - 目标可执行文件解析复用 Member::running_program（支持已配置 Detection::Executable 的带参数快捷方式或引导器成员）；对未配置主程序的带参数入口、通用宿主进程、以及 wt.exe AppExecLink / shell:AppsFolder 包应用返回清晰不可用原因；
   - 按进程 FileIdentity、创建时间 born()、会话、完整性级别核验，排除 Velo 自身、不可见、cloaked、工具、附属与不可操作窗；单独区分 Minimized、RunningWithoutWindow（后台常驻无可见窗，如 Edge）、MultipleCandidates、ElevationRequired（仅当存在严格高于自身完整性级别 integrity > own_integrity 或因权限受限无法完整核验的匹配进程时标记，绝不用 != 误判 Electron/Chrome 沙箱子进程 0x0000/0x1000）；
   - 可见普通窗记录 DWMWA_EXTENDED_FRAME_BOUNDS 视觉外框；最大化窗通过 GetWindowPlacement 读取 rcNormalPosition 并结合主屏工作区偏移与当前 frame_inset 换算为视觉正常框；计算 relative_bp 万分比与连续 z_rank（排除 Velo 自身后保留其余窗口相对前后序）；
   - 实现跨成员统一认领分配（单窗口仅允许一个条目认领，冲突与多候选全部跳过）。
4. 编写模拟桌面单测 + 隔离环境实机测试（只使用 examples/wl01_test_window.rs 副本，绝不触碰真实工作窗口），同时跑通原 window_switch 全量回归测试。

按共用要求完成验证并追加 .dev-data/v0.15.1-worklog.md，汇报结果与待验项后停下，不提交不推送。
```

### 你来验收

- [ ] **1. 核对采集与冲突裁决**（L01、L07）　查看隔离测试结果：单窗唯一命中、双窗跳过、两条目同指一程序冲突跳过、最小化与后台无窗口区分清晰。
- [ ] **2. 核对真实应用识别与旧切回回归**（L06、L16）　确认 `window_switch` 回归全绿；若 Codex 在只读模式下核对了本机 VS Code/Chrome/Edge，确认未误报 `ElevationRequired`。

**反馈填空**　WL03，采集与冲突测试 __，`window_switch` 回归 __。 异常或未测 __。

[回到发送顺序](#top-guide) · [反馈与返修](#feedback)

---

<a id="wl04"></a>

## 3. WL04 · DWM 几何映射、恢复、层序与用户干预

**任务 WL04　对应矩阵 L01、L06、L08–L11**　普通权限窗口完整恢复闭环（坐标映射、稳定性采样、移动/最大化/还原、分区层序、用户拖动拦截与即时取消）。

### 发给 Codex

```text
在 HBLADEH/velo-launcher（分支 velo-v0.15.1-window-layout）执行 Velo v0.15.1 任务 WL04，对应 L01、L06、L08–L11。
先读 docs/rust-engineering.md、docs/plans/velo-v0.15.1/ 下的 window-layout.md、window-layout-development.md、wl01-prototype-findings.md 和 CODEX-PROMPTS.md 的共用要求与 WL04 小节，检查 .dev-data/v0.15.1-worklog.md。只执行 WL04，不推进 WL05。

本段实现范围：
1. 在 src/core/group_layout.rs 实现纯几何映射与恢复决策（可通过模拟桌面与虚拟时钟全覆盖测试）：
   - 显示器匹配：优先 monitor_key 精确匹配 → 二级回退按未占用显示器 (primary, work_px 宽高, dpi) 唯一匹配 → 回退主屏并标记 MonitorFallback（降级永不回写配置）；
   - 同尺寸同 DPI 保留工作区本地偏移；尺寸或 DPI 变化按 relative_bp 换算（不乘二次 DPI）；原拓扑不变保留跨屏，环境变化按视觉外框 clamp 进目标工作区，最小尺寸超限时优先保标题栏可见；
   - 完整启动候选分配优先级：启动前基线差集（本次进程线索唯一新主窗 → 身份一致唯一新增窗）→ 允许 move_existing 时复用唯一旧窗；无基线时不把旧窗认作新增窗；等待中锁定认领关系；移动前与层序前均二次核对 HWND+PID+born()+FileIdentity。
2. 在 src/platform/windows/group_layout/ 实现原生等待、写入、复核与用户干预（严格落实 WL01 结论）：
   - 共用采样循环（150 ms 节拍、连续 3 次稳定、单项上限 10 s、提交结束后最多再等 10 s）；
   - 布局线程以 MsgWaitForMultipleObjectsEx 等待取消 Win32 Event 与 150 ms 节拍，配合 PeekMessageW/DispatchMessageW 泵消息驱动 SetWinEventHook(EVENT_SYSTEM_MOVESIZESTART/END)，严禁 thread::sleep；用户拖动立刻放弃该窗余下操作，取消毫秒级退出；
   - 普通可见窗按实时 frame_inset = GetWindowRect - DWMWA_EXTENDED_FRAME_BOUNDS 换算外框后调用 SetWindowPos(..., SWP_NOACTIVATE | SWP_NOZORDER)；移动后检查 GetDpiForWindow 变化并在跨 DPI 触发缩放时补写一次（记入自身写入白名单，不误判用户拖动，不消耗一次复核额度）；
   - 最大化与最小化还原优先使用 SetWindowPlacement 一步到位（按主屏工作区偏移与 frame_inset 双向换算 rcNormalPosition，已最大化跨屏先还原至目标屏正常框再最大化）；
   - 层级阶段分普通/置顶两分区，仅对组内成功匹配窗从 z_rank=0（HWND_TOP + SWP_NOACTIVATE）依次 hWndInsertAfter 串联，不改置顶属性、不碰非成员窗、不强抢前台焦点；
   - 读回复核：视觉外框误差 ≤2 px 判定恢复成功，应用自调/尺寸受限/跨分区标记 PartialRestore；退出时释放全部钩子、事件与句柄。
3. 编写模拟桌面单测（含混合 DPI 100%/150%、负坐标、顶/左任务栏、热插拔、取消、拖动、固定尺寸、句柄复用）+ 隔离受控窗实机测试（含连续 10 次紧贴恢复 0 漂移验证）。

按共用要求完成验证并追加 .dev-data/v0.15.1-worklog.md，汇报结果与待验项后停下，不提交不推送。
```

### 你来验收

- [ ] **1. 核对 10 次恢复与几何误差**（L01、L08、L09）　确认隔离受控窗实机 10 轮恢复偏差 ≤2 px、紧贴双窗无阴影缝隙、最大化/取消最大化视觉位置准确；如当前设备有双屏，核对实机跨屏结果，单屏则明确记入 WL08 待双屏复验。
- [ ] **2. 核对拖动中止、层序与取消**（L10、L11）　确认 `MsgWait` 拖动拦截、分区层序不抢焦点、固定尺寸报部分恢复、取消唤醒时间均达标且零残留进程。

**反馈填空**　WL04，10 轮误差 __ px，拖动与取消 __，双屏实机（有/待 WL08）__。 异常或未测 __。

[回到发送顺序](#top-guide) · [反馈与返修](#feedback)

---

<a id="wl05"></a>

## 4. WL05 · 一次性提权命名管道会话与跨权限层序

**任务 WL05　对应矩阵 L12–L13**　将 WL01 Gate 2 验证通过的受限管道提权会话产品化，接入 `main.rs` 专用子入口与 `group_elevation.rs`。

### 发给 Codex

```text
在 HBLADEH/velo-launcher（分支 velo-v0.15.1-window-layout）执行 Velo v0.15.1 任务 WL05，对应 L12–L13。
先读 docs/rust-engineering.md、docs/plans/velo-v0.15.1/ 下的 window-layout.md、window-layout-development.md、wl01-prototype-findings.md 和 CODEX-PROMPTS.md 的共用要求与 WL05 小节，检查 .dev-data/v0.15.1-worklog.md。只执行 WL05，不推进 WL06。

本段实现范围：
1. 保留无布局组合原有的 group_elevation::run 快速路径不变；新增面向跨权限布局的分阶段一次性提权会话（基于 WL01 Gate 2 已验证方案）：
   - 在 src/main.rs 极早期拦截新私有提权会话入口（不初始化托盘、热键、实例锁或 Slint 主窗口），校验 TokenIsElevated、登录会话、用户 SID；
   - 受限 DACL 本机命名管道（仅当前用户 SID + PIPE_REJECT_REMOTE_CLIENTS + FILE_FLAG_FIRST_PIPE_INSTANCE），绑定版本号、run_id、256-bit 随机 session token、双向 PID + born() 核验；
   - 提权子进程打开父进程句柄（PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION）并核验 born()，将父进程句柄与异步管道 OVERLAPPED 事件同时放入 WaitForMultipleObjects 主循环，确保父进程异常退出后毫秒级自毁；
   - 提权侧独立执行文件身份、目标路径、操作类型白名单校验（采集模式只读、仅恢复模式禁止启动、拒绝任意外部句柄/临时追加程序/重复提交/跨会话请求）。
2. 实现按需只读预探测：采集或仅恢复前，常驻普通 Velo 先扫一遍，仅当存在 launch_as_admin=true 成员，或探测到匹配目标的严格高完整性进程（integrity > own_integrity，绝不用 !=）或受限不可完整核验进程时，才汇总列出需授权成员申请一次 Velo UAC；纯普通窗口零 UAC；Velo 自身已提权时走进程内路径不重复 runas。
3. 混合批次协同（落实 WL01 Gate 2 UIPI 结论）：
   - 提权子进程在完成管理员应用启动提交后立即回报逐项提交结果并保持会话，让常驻 Velo 立即并发启动普通应用（绝不阻塞普通派发，普通应用保持 Medium 权限零升权）；
   - 混合权限批次且开启 restore_z_order 时，由提权侧严格按本次白名单内已重新核验的成员句柄统一串联组内相对层序（避免普通进程 SetWindowPos(normal, admin) 报 ERROR_ACCESS_DENIED）；
   - 覆盖 UAC 拒绝/取消（普通项继续、管理员项标跳过不降权补开）、断线/不完整回执（提交状态不明标 NeedsReview 不重发）、UAC 等待不计入 10 s 找窗超时、取消时保住 STA/owner 生命周期直到在途 Shell 返回。
4. 编写完整自动测试（含伪造凭据、越权句柄、断线、拒绝、父进程 TerminateProcess 强杀自毁）并提供可控的单次真实 UAC 实机复验入口。

按共用要求完成验证并追加 .dev-data/v0.15.1-worklog.md，汇报结果、单次 UAC 实测步骤与待验项后停下，不提交不推送。
```

### 你来验收

- [ ] **1. 跑一次真实 UAC 混合批次**（L12）　按 Codex 提供的隔离入口测 2 个管理员受控窗 + 1 个普通受控窗（含新启动、已运行、采集、仅恢复）。
  - **预期**　每次需授权操作只弹 1 次 Velo UAC；普通窗维持 Medium 权限；采集零移动；仅恢复零补开；交错层序正确。
- [ ] **2. 试拒绝 UAC 与中途取消**（L13）　在 UAC 框点「否」看普通项照常继续、管理员项标跳过；取消运行与结束后核对任务管理器无残留提权 Velo 进程。

**反馈填空**　WL05，单次 UAC 次数 __，普通窗权限 __，拒绝/取消与残留进程 __。 异常或未测 __。

[回到发送顺序](#top-guide) · [反馈与返修](#feedback)

---

<a id="wl06"></a>

## 5. WL06 · 服务并发解耦、报告、历史与隐藏策略

**任务 WL06　对应矩阵 L02、L05、L11（并发）、L14、L16**　把 WL02–WL05 正式接入 `service.rs`、`group_run.rs`、`group_launch.rs` 与 `business.rs`，此时尚不做新 Slint 编辑区 UI（可先用原有报告/日志或探针验证）。

### 发给 Codex

```text
在 HBLADEH/velo-launcher（分支 velo-v0.15.1-window-layout）执行 Velo v0.15.1 任务 WL06，对应 L02、L05、L11（并发不阻塞）、L14、L16。
先读 docs/rust-engineering.md、docs/plans/velo-v0.15.1/ 下的 window-layout.md、window-layout-development.md、wl01-prototype-findings.md 和 CODEX-PROMPTS.md 的共用要求与 WL06 小节，检查 .dev-data/v0.15.1-worklog.md。只执行 WL06，不推进 WL07。

本段实现范围：
1. 在 src/core/service.rs 展开成员之前先对原始 Group 执行 layout_eligibility：含子组合或禁用布局时走原有路径（零基线采集、零递归读取子组布局、零额外授权）；显式 Capture / RestoreOnly 被禁用时直接返回原因，绝不回退成启动。
2. 解耦组合互斥（group_busy）与全局单次动作锁（action_busy），参照现有 workspace_user_worker 引入独立单槽 group_layout_worker：
   - 完整启动派发阶段结束后即释放 action_busy，将 10–20 s 布局等待移交布局 worker，确保布局等待期间用户可正常 Alt+Space 搜索启动其他普通应用、打开文件、直达网址/目录或保存设置；
   - 完整启动、Capture、RestoreOnly 共用 group_busy 严格互斥，连续点击不并发；Capture 不覆盖上一次启动重试凭据，RestoreOnly 生成独立报告不构造虚假启动成功项。
3. 扩展 src/core/group_run.rs 与 src/platform/windows/group_launch.rs：
   - Entry 增加可选布局状态（等待/已恢复/部分恢复/跳过/失败/取消）与稳定原因码（含 RunningWithoutWindow、ElevationSkipped、MultipleCandidates、MonitorFallback 等），无布局记录不计入布局分母；
   - 启动阶段收尾即落盘 history_ids（避免布局中途取消或退出丢失已提交应用的启动历史；Capture/RestoreOnly/清除不写历史）；整轮仅在两阶段都收尾后发出一次 done=true 最终报告；布局失败不进入启动 retry_ids；
   - group_launch 保持最多 3 个临时 STA 线程与待启动去重，额外返回本轮进程线索，且仅 Submitted 与允许移动的 AlreadyRunning 进入自动布局匹配。
4. 更新 src/business.rs 隐藏与全运行分支：
   - 有新提交项（submitted）的完整启动在启动阶段提交完即按现行策略隐藏主窗口，布局后台静默收尾不抢焦点；
   - 全部已运行且启用自动布局、允许移动已开窗口时：布局全部恢复成功同样自动隐藏主窗口，仅在布局关闭、禁止移动已开窗口或存在失败/跳过/需确认项时才展示「最近活动」报告页；
   - 核对遥测与诊断日志，确保不写入标题、截图、敏感参数或显示器原始设备路径。

补齐覆盖并发不阻塞、全运行隐藏、分阶段历史、过期回执、取消与含子组拦截的自动测试及集成探针，按共用要求验证并追加 .dev-data/v0.15.1-worklog.md 后停下，不提交不推送。
```

### 你来验收

- [ ] **1. 核对并发不阻塞与分阶段历史**（L11、L14）　查看自动测试与集成结果：布局等待 10 s 期间普通 `Work::Launch` / `FileOpen` / `DirectOpen` 立即执行不排队；布局中途取消不丢失已提交应用历史；最终 `done=true` 只发一次。
- [ ] **2. 核对全运行隐藏与嵌套拦截**（L02、L05、L16）　确认「全运行 + 自动布局全成功」触发隐藏、「部分失败」留报告页；含子组和无布局组合零新增轮询/线程/钩子。

**反馈填空**　WL06，并发与隐藏逻辑 __，嵌套与旧路径回归 __。 异常或未测 __。

[回到发送顺序](#top-guide) · [反馈与返修](#feedback)

---

<a id="wl07"></a>

## 6. WL07 · 统一操作菜单、Slint 编辑区与矢量缩略图

**任务 WL07　对应矩阵 L04、L17–L18**　完整用户界面、交互细节、键盘可达性与深浅主题双渲染器适配。

### 发给 Codex

```text
在 HBLADEH/velo-launcher（分支 velo-v0.15.1-window-layout）执行 Velo v0.15.1 任务 WL07，对应 L04、L17–L18。
先读 docs/rust-engineering.md、docs/plans/velo-v0.15.1/ 下的 window-layout.md、window-layout-development.md、wl01-prototype-findings.md 和 CODEX-PROMPTS.md 的共用要求与 WL07 小节，检查 .dev-data/v0.15.1-worklog.md。只执行 WL07，不推进 WL08。

本段实现范围：
1. 统一三处组合操作菜单：将 ui/group-overview.slint 中组合列表卡片内嵌的固定两项浮层菜单收口到 src/context_menu.rs（ContextMenuWindow），使首页、搜索结果、组合列表共用同一套菜单模型、禁用原因和键盘导航，新增「仅恢复布局」「编辑窗口布局」（未记录或含子组合时禁用并明示原因，快捷键不可绕过触发）。
2. 在 ui/launch-groups.slint 编辑页第 2 步成员列表下方新增可折叠的「窗口布局」区域：
   - 同步更新 form.content-height 与 selected-visible 滚动懒加载计算；从菜单点击「编辑窗口布局」进入时自动展开该区域并 ensure-visible 滚动定位；
   - 实现无应用提示、含子组合禁用提示、首次记录/更新差异预览（新增/替换/保留/移除、勾选、逐项移除未命中旧项、最小化引导文案「窗口已最小化，请先还原到期望位置再重新记录」）、自动恢复开关与两子开关、编辑区草稿手动恢复说明、二次确认清除布局、首次升级 v3 提示；
   - 纯 Slint 声明式矢量缩略图：由 src/core/group_layout.rs 将虚拟桌面矩形投影为归一化逻辑坐标（支持左侧/上方/竖屏/负坐标），Slint 用 Rectangle + LauncherIcon + 层序编号绘制，选中详情行双向高亮对应矩形，过小矩形仅画编号，不做位图离屏渲染；详情列表提供键盘可达等价文字。
3. 组合卡片与结果页：
   - 符合条件且有布局记录的组合卡片显示小型布局标识及「已记录 X/Y 个应用 · Z 台显示器」；
   - 扩展 ui/group-overview.slint「最近活动」结果行，分开展示「启动」与「布局」两列（仅恢复模式隐藏启动列），展开失败原因后可直接点击「仅恢复布局」重试而不重开应用；
   - 完善 src/group_editor.rs 草稿代次与取消、切组/加子组合丢弃迟到采集回执、保存并启动防重复派发联动。
4. 在 Software 与 FemtoVG 两种渲染器上运行 ./scripts/verify-rust.ps1 -SmokeTest，并补页面/业务自动化测试（覆盖深浅主题、缩放、长名称、键盘全程操作、L04/L17/L18）与脱敏界面截图。提供隔离预览启动命令与测试组合，方便我手测。

按共用要求完成验证并追加 .dev-data/v0.15.1-worklog.md，汇报结果、预览入口与手测步骤后停下，不提交不推送。
```

### 你来验收

- [ ] **1. 体验完整建组、记录与预览**（L01、L17）　在隔离预览摆好 2–3 个受控窗，进编辑页展开「窗口布局」点「记录当前布局」，检查矢量缩略图比例、层序高亮、详情文字，取消编辑确认未落盘，再保存。
- [ ] **2. 核对三处统一菜单与直达滚动**（L18）　分别在首页、搜索结果、组合列表打开同一组合的操作菜单（右键与 `Shift+F10`），试「编辑窗口布局」（应展开并自动滚到布局区）和「仅恢复布局」。
- [ ] **3. 试子组合与异常草稿**（L04、L17）　给有布局的组添加子组合看提示与禁用状态，撤销添加看恢复；再试最小化窗口提示、清除布局二次确认、关掉自动恢复后手动恢复。
- [ ] **4. 深浅主题与纯键盘操作**（L18）　切换浅/深色主题并用纯键盘走完编辑区、详情行与结果页重试，确认无截断、重叠或禁用项被快捷键误触。

**反馈填空**　WL07，构建 __，Software/FemtoVG 视觉与缩略图 __，三处菜单与直达滚动 __，键盘与主题 __。 异常或未测 __。

[回到发送顺序](#top-guide) · [反馈与返修](#feedback)

---

<a id="wl08"></a>

## 7. WL08 · 双渲染器总验收、双屏/Win10-11 复验与文档收口

**任务 WL08　对应矩阵 L01–L18 全部**　全矩阵回归、双渲染器 Product 校验、跨屏与双系统实机补验、用户指南与发行说明收口。本段不授权打 tag 或对外发布。

### 发给 Codex

```text
在 HBLADEH/velo-launcher（分支 velo-v0.15.1-window-layout）执行 Velo v0.15.1 任务 WL08，对应验收矩阵 L01–L18 全部。
先读 docs/rust-engineering.md、docs/plans/velo-v0.15.1/ 下的 window-layout.md、window-layout-development.md、wl01-prototype-findings.md 和 CODEX-PROMPTS.md 的共用要求与 WL08 小节，核对 .dev-data/v0.15.1-worklog.md 中 WL02–WL07 的全部记录与手测反馈。只执行 WL08。

本段实现范围：
1. 在锁定工具链下执行完整检查：
   - cargo fmt --all -- --check
   - cargo test --locked
   - cargo test --locked --no-default-features --features renderer-femtovg
   - cargo check --locked --features product
   - ./scripts/verify-rust.ps1 -Product -SmokeTest
2. 逐项核对 L01–L18：列出每项的「自动通过 / 模拟通过 / 实机通过 / 待验」状态，严禁把未实测的物理双屏混合 DPI、Windows 10 或真实 UAC 记成通过；核对无布局组合相对 v0.15.0 基线零性能/内存回退与零新增常驻线程/钩子。
3. 在 docs/baselines/<实际日期>-v0.15.1/ 新增验收记录目录（附脱敏测试环境、逐项证据、原生调用计数、恢复前后坐标偏差、耗时与资源回收记录）。
4. 同步更新文档：
   - docs/user-guide.md（窗口布局使用、仅恢复、子组合边界、v3 升级备份与回退操作、已知限制如商店版终端/多窗口）；
   - docs/releases/0.15.1.md（或 unreleased.md）与 docs/README.md 索引；
   - 核对 examples/wl01_* 原型文件是否保留为显式测试辅助程序或清理归档，并确保不破坏 verify-rust.ps1 与许可审计。
5. 给我最终候选构建信息、我在双屏与 Win10/Win11 上需要亲手补跑的最短实机清单，以及清晰的发布阻断项评估。不改发布批准标志、不打 tag、不提交、不推送、不发布。
```

### 你来验收

- [ ] **1. 真实桌面完整闭环（Win11 + Win10）**（L01、L05、L06、L10、L11）　用真实高频应用（编辑器、浏览器、本地目录、文档网页）完整体验「摆窗 → 记录 → 关闭 → 完整启动自动归位 → 打乱后仅恢复 → 拖动中止 → 布局等待中 Alt+Space 搜其他应用」。
- [ ] **2. 物理双屏混合 DPI 与拔插**（L08、L09）　在 100% + 150% 双屏（含左侧负坐标/竖屏/上方任务栏与贴靠双窗）连续恢复 10 次无漂移；拔副屏降级回主屏且原记录不变，接回可复原。
- [ ] **3. 真实混合 UAC 与升级回退**（L12、L13、L15、L16）　混合管理员与普通应用测单次 UAC、拒绝 UAC、取消与进程回收；在隔离数据目录演练 v1/v2 → v3 升级、备份导出导入，以及退回旧版恢复升级前原件。
- [ ] **4. 核对最终阻断项**　确认无错移窗口、含子组触发布局、非预期提权、重复启动、数据损坏、遗留管理员进程或无法取消等阻断问题。

**反馈填空**　WL08，构建 __，Software/FemtoVG __ / __，Win11/Win10 __ / __，双屏混合 DPI __，真实 UAC __，升级回退 __，阻塞项 __。

[回到发送顺序](#top-guide) · [反馈与返修](#feedback)

---

<a id="feedback"></a>

## 反馈与返修模板

### 本轮验收完成或部分完成

```text
Velo v0.15.1 手测反馈
阶段 __，构建 __，系统及渲染器 __，显示器配置 __。
已测项与结果 __。未测项及原因 __。发现的问题 __。
请对照 docs/plans/velo-v0.15.1/window-layout-development.md 的验收矩阵（L01–L18），追加记录到 .dev-data/v0.15.1-worklog.md，严格区分自动通过、模拟通过、实机通过与待验证，告诉我缺口与下一段编号。仅记录与核对，不启动下一任务，不提交不推送。
```

### 发现问题，仅在本阶段返修

```text
Velo v0.15.1 返修，限定阶段 __，构建 __，系统及渲染器 __。
复现步骤 __。预期 __。实际 __。复现次数 __ / __。
请先读本目录设计与 .dev-data/v0.15.1-worklog.md，复现并保留证据，定位根因，修复后补自动化回归测试，核对同功能的其他入口（首页/搜索/组合列表/工作台/保存并启动）。给新构建编号、自动检查结果和我最少需要重测的步骤。不扩大范围，不提交不推送。
```

### 补齐硬件环境（如双屏 / Win10）后补验

```text
继续 Velo v0.15.1 阶段 __，补验编号 __。当前新增环境 __（如双屏 100%/150%、Windows 10 等）。
先核对现有构建、证据与未测清单，仅补充对应实机验证与证据记录，未测项继续标为待验。完成后追加 .dev-data/v0.15.1-worklog.md 并汇报，不扩大范围，不提交不推送。
```
