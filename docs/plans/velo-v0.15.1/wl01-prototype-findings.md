# Velo v0.15.1 · WL01 原型验证记录

[产品设计](window-layout.md) · [开发计划与验收](window-layout-development.md)

- **验证日期**：2026-12-29（分支 `velo-v0.15.1-window-layout`，基于 `96ec380`）
- **实测环境**：Windows 11 x64（构建 `10.0.26300.0`），Rust 1.99.1 / MSVC 14.50.35717 / Windows SDK 10.0.26100.0；宿主机非提权（Medium 完整性 `0x2000`）；当前物理显示器 1 台：`AMZ G25F6B-1`（`2560×1440`，工作区 `2560×1380`，`120 DPI` / 125%，底部任务栏 60 px）
- **原型代码**：受控测试窗口 [wl01_test_window.rs](../../../examples/wl01_test_window.rs)、原型验证与提权管道程序 [wl01_layout_spike.rs](../../../examples/wl01_layout_spike.rs)
- **原始输出**：`target/wl01-prototype/report-automated.json`、`target/wl01-prototype/report-uac.json`（均在临时隔离目录运行，未移动或修改任何真实工作窗口）

## 门禁结论总览

| 门禁 | 实机验证状态 | 剩余硬件复验范围（留待 WL08） | 结论 |
| --- | --- | --- | --- |
| **Gate 1（普通桌面 + 真实三件套）** | **全部通过**（7/7 项 `passed=true`） | 物理双屏混合 DPI（100%/150%）与顶/左任务栏实体机复验（当前仅连接 1 台 125% 显示器；算法已过模拟验证） | **通过** |
| **Gate 2（受限管道 + 自毁 + 真实单次 UAC / UIPI）** | **全部通过**（本地管道、强杀 3 ms 自毁、真实单次 UAC `0x2000↔0x3000` 与 UIPI 双向实测均 `passed=true`） | Windows 10 实机复验（WL08） | **通过** |

> **WL01 正式门禁决策**：Gate 1 与 Gate 2 均已实机通过，**v0.15.1 正式按「完整候选」（WL02–WL08 全部纳入，含 WL05 一次性提权会话与跨权限层序协调）推进**。

## Gate 1 实测数据与关键发现

| 测试项 | 实测结果 | 关键数据 |
| --- | --- | --- |
| `QueryDisplayConfig` 显示器采集 | 通过 | 成功获取 `monitorDevicePath`（`has_device_path: true`），截断 SHA-256 `monitor_key: 2e0106db21d06da9`，物理分辨率 `2560×1440`、`120 DPI` |
| 纯几何映射与二级回退 | 通过 | 100%→150% 无二次 DPI 缩放（`1536×1368`）、负坐标往返零误差、扩展坞换口命中 `secondary_spec_fallback`、拔屏回主屏 |
| DWM 视觉外框与连续 10 次恢复 | 通过 | 120 DPI 下 `frame_inset = {left: 8, top: 0, right: 8, bottom: 8}`；视觉紧贴双窗外框实际重叠 `16 px`；10 轮打乱并恢复后 `max_edge_error_px = 0`、`max_visual_gap_px = 0` |
| 最大化、最小化还原与策略对比 | 通过 | `SetWindowPlacement` 一步最大化/还原：`normal_rect_error_px = 0`、`unmaximized_visual_error_px = 0`、`stole_foreground = false`（约 125 ms）；最小化 `SW_SHOWNOACTIVATE` 还原同样不抢焦点 |
| 分区 Z-Order 与非成员保护 | 通过 | 置顶窗口维持 Z=23 且 `WS_EX_TOPMOST` 不变，非成员旁观窗口维持 Z=45 零写入，成员有序 `46 < 47 < 48`，`stole_foreground = false` |
| 慢启动 Splash / 多窗口 / 固定尺寸 | 通过 | `WS_EX_TOOLWINDOW` 启动画面全程忽略；主窗 3×150 ms 稳定检出耗时 `833 ms`（含 450 ms splash）并 0–2 px 内归位；双窗返回 2 候选零写入；固定尺寸窗移位成功并准确检出尺寸受限（期望 `720×520`，实测 `404×292`） |
| `MsgWait` 钩子与即时取消 | 通过 | 真实 `EVENT_SYSTEM_MOVESIZESTART` 稳定送达工作线程（`drag_event_count = 1`、`132 ms`）；取消事件唤醒耗时 **`15 µs`**（`0.015 ms`） |

### 真实三件套只读探测（零写入）

| 应用 | 磁盘 `FileId` | 运行进程数 | 可见顶层窗 | 完整性级别 | 实测结论 |
| --- | --- | ---: | ---: | --- | --- |
| VS Code（`Code.exe`） | 可用 | 16 | 1 | `0x0000`, `0x1000`, `0x2000` | `FileId` 精确唯一匹配 1 个主窗；最大化时 `frame_inset = {9, 9, 9, 9}` |
| Chrome（`chrome.exe`） | 可用 | 15 | 1 | `0x0000`, `0x1000`, `0x2000` | `FileId` 精确唯一匹配 1 个主窗；最大化时 `frame_inset = {9, 9, 9, 9}` |
| Edge（`msedge.exe`） | 可用 | 10 | 0 | `0x0000`, `0x1000`, `0x2000` | **后台常驻无窗口**（`running_without_window: true`），印证须单独区分为明确状态 |
| Windows Terminal（`wt.exe`） | **不可用** | 0 | 0 | — | 零字节 AppExecLink 重解析点（`is_reparse_point: true`、`canonicalize_ok: false`），且现有启动组合 `supports_entry` 已排除 `shell:AppsFolder` 包应用 |

## Gate 2 实测数据（本地管道与自毁看门狗）

| 测试项 | 实测结果 | 关键数据 |
| --- | --- | --- |
| 受限 DACL 命名管道握手 | 通过 | `D:(A;;GA;;;<USER_SID>)` + `PIPE_REJECT_REMOTE_CLIENTS` + 双向 PID/`born()`/会话/SID 校验，握手 `13 ms`，RPC 往返 `137 µs` |
| 非法凭据与任意 HWND 拦截 | 通过 | 伪造 256-bit token 返回 `auth_rejected`；未入白名单句柄 `0x12345` 返回 `hwnd_not_allowlisted` |
| 父进程强杀（`TerminateProcess`）自毁 | 通过 | 强杀父进程后，子 broker 在 **`3 ms`** 内自行退出，零残留进程 |
| 单次真实 UAC + UIPI 双向实测 | **通过** | 仅弹 1 次 UAC；broker `elevated=true`（`0x3000`），普通窗保持 Medium（`0x2000`）零提权；普通进程移高权限窗报错 `ERROR_ACCESS_DENIED (5)`、普通进程 `SetWindowPos(normal, admin)` 同样报错 `ERROR_ACCESS_DENIED (5)`；提权 broker 移动白名单高权限窗及双向交错层序（`normal_before_admin` 与 `admin_before_normal`）均实测 `verified_z_order=true`；会话结束 `broker_exited_cleanly=true` 零残留 |

## 原型暴露的 5 条关键设计修正（已回写开发计划）

1. **`WINDOWPLACEMENT.rcNormalPosition` 使用外框坐标而非 DWM 视觉框**：实测 120 DPI 下直接把视觉框写进 `rcNormalPosition`，取消最大化后窗口会比期望窄 16 px、矮 8 px。写入 `SetWindowPlacement` 前必须按目标窗口当前 `frame_inset` 外扩，读取 `rcNormalPosition` 时内缩；修正后取消最大化误差降至 **0 px**。同时证实 `SetWindowPlacement` 一步到位无闪烁且不抢前台焦点，定为首选写入方式。
2. **按需提权预探测必须判断 `integrity > own_integrity`（如 `>= 0x3000`），绝不能用 `!=`**：VS Code、Chrome、Edge 的沙箱子进程均带 `0x0000`（Untrusted）和 `0x1000`（Low）完整性级别。若误判 `!= 0x2000` 为高权限，会导致普通 Chromium/Electron 应用全部误弹 UAC。
3. **`frame_inset` 随 DPI 与窗口状态动态变化**：120 DPI 普通窗为 `{8, 0, 8, 8}`，最大化 Electron/Chromium 为 `{9, 9, 9, 9}`，禁止硬编码 `7 px`，每次写入前实时计算 `GetWindowRect - DWMWA_EXTENDED_FRAME_BOUNDS`。
4. **Windows Terminal 商店版 / `wt.exe` 执行别名在一期明确排除**：实测 `wt.exe` AppExecLink 无法 `canonicalize` 或读取 `FileIdInfo`，且现有组合模块 `supports_entry` 本就不支持 `shell:AppsFolder` 包应用；一期保持诚实提示，不为了包应用破坏现有目录身份模型。
5. **混合权限批次的组内 Z-Order 必须由提权侧统一按白名单串联**：真实 UAC 下已证实普通进程调用 `SetWindowPos(normal_hwnd, admin_hwnd, ...)` 直接返回 `ERROR_ACCESS_DENIED (5)`，而提权 broker 经受限 DACL 管道按白名单串联 `normal ↔ admin` 两个方向均 100% 生效且正常退出零残留。

## 复现命令

```powershell
. ./scripts/lib/rust-environment.ps1
$null = Initialize-VeloRustEnvironment
cargo build --locked --example wl01_test_window --example wl01_layout_spike
# 1) 全自动 Gate 1 + Gate 2 本地验证（无 UAC 弹窗）
cargo run --locked --example wl01_layout_spike -- --all --output target/wl01-prototype/report-automated.json
# 2) 交互式 Gate 2 真实单次 UAC + UIPI 验证（会弹出 1 次 Windows UAC 确认框）
cargo run --locked --example wl01_layout_spike -- --gate2-uac --output target/wl01-prototype/report-uac.json
```
