# Spike 1 · Windows 11 原生背景

**本机 Software 可行。** 保留默认 winit + softbuffer 即可让 DWM 在透明客户区绘制材质。FemtoVG 在同一台机器的稳态结果一致，两个后端再显示时都可能短暂缺少前景。若目标是看到后方窗口被实时磨砂，选 Transient Acrylic。Mica / Mica Alt 只取壁纸色，适合更安静的背景。[微软材质映射和最低版本](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwm_systembackdrop_type) · [Mica 行为](https://learn.microsoft.com/en-us/windows/apps/design/style/mica)

**建议**　优先在默认的 Software 渲染器上做可关闭的小范围验证。只考虑 Win11 build 22621+，保留实底细描边。旧版、DWM 调用失败、用户禁用效果或需要高对比度时优先实底。不要为磨砂迁移整批用户到 GL。此示例只处理调用失败，系统策略也可能在 HRESULT 成功时自行降为实色。

## 怎样判定确实合成了

2026-12-20，仓库 `4a569fd`，Win11 26300.10253，系统透明效果开，RTX 5070 Ti，原生缩放 125%。两份 x64 release 各只启用一种渲染器。窗口 840×540 逻辑像素，无边框、置顶、系统圆角。先在隐藏 HWND 上设深浅和圆角，调用 `DwmExtendFrameIntoClientArea`（四边 −1）和 `DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE)`，再显示。窗口后放红蓝硬分界色块，交换左右两色。用屏幕合成后的客户区 RGB 取样，避开文字，未用 Slint 快照或 PrintWindow。

| 同一位置，两个渲染器结果一致 | 浅色前台 | 深色前台 | 深色失焦 |
|---|---|---|---|
| none | #F6F8FC | #202020 | #202020 |
| Mica | #ECF5F9 | #1A2226 | #202020 |
| Mica Alt | #C6E1EC | #000D13 | #202020 |
| Acrylic，左红右蓝时的两侧 | #FF7B7B / #8484FF | #FF0707 / #2828FF | #545454 |

- Acrylic 交换底图后两侧颜色对调，浅色分界附近从 #DE77B2 经 #CF74D2 到 #B17DDF。100% 蓝条保持 #0078D4，50% 蓝条随底图变化。Mica 两种模式不跟随底图交换。保留产品的 `with_transparent(false)` 再测 Acrylic 也得到相同结果，仍须让 Slint 根背景和覆盖层留出透明区。
- T 同步设置 `DWMWA_USE_IMMERSIVE_DARK_MODE` 和 Slint 主题，前台稳态取样同步。失焦后系统材质变为实色。发现 winit 在 show 时恢复系统菜单样式，扩展全框会露出原生标题按钮。示例每次 show 清除菜单和最小化、最大化样式，复查无叠加。
- 两个后端的 Acrylic 均验证浅→深→浅、隐藏 800 ms 后再显示和圆角。系统 125% 实测，另用 `SLINT_SCALE_FACTOR=1` / `1.5` 模拟 840×540 / 1260×810。每组 `SetWindowPos` 移动 20 次，共 120 次取样未见纯黑采样点或不透明蓝块丢失。
- **显隐仍有闪烁风险**。125% 深色，两个后端各测三种材质和模拟降级，各 3 轮，24 次全部恢复。系统报告可见后共采 383 次，未采到纯黑点，但 18 次未见蓝色前景块。追加对照确认，两个后端的 Acrylic 都偶尔先显示 #545454 或略带底色的灰面，再出现 Slint 内容。Software 的 none 也采到过下层原色。采样不等于逐帧录像，不能断言全程无闪或归因于 GDI。上线前优先验证首帧呈现与窗口显示的时序。
- `--simulate-unsupported` 在扩框后注入 `E_INVALIDARG`，两个后端均撤销扩框、请求 NONE 并退回产品底色与 1px Slint 描边，浅深切换正常。该测试不覆盖真实 Win10 的驱动与合成器。

## 进程内存

浅色、前台、125%、同一底图，轮换模式顺序，每格 5 个独立新进程，合计 40 次。显示 2 秒后读取 `K32GetProcessMemoryInfo` 的 EX2.PrivateUsage（Private Bytes，PB）和 PrivateWorkingSetSize（Private Working Set，PWS）。单位 MiB，报中位数，括号为相对各自 none 的差值，先相减再舍入。

| 模式 | Software PB | Software PWS | FemtoVG PB | FemtoVG PWS |
|---|---:|---:|---:|---:|
| none | 5.66 | 5.03 | 115.67 | 46.31 |
| Mica | 5.64 (-0.02) | 5.02 (-0.01) | 118.20 (+2.53) | 46.34 (+0.03) |
| Mica Alt | 5.64 (-0.02) | 5.02 (-0.01) | 118.32 (+2.64) | 46.43 (+0.13) |
| Acrylic | 5.63 (-0.03) | 5.02 (-0.01) | 116.59 (+0.92) | 44.35 (-1.96) |

Software 差值均在 0.03 MiB 以内，和进程间波动相当。Acrylic 下 FemtoVG 比 Software 多 110.96 MiB PB、39.34 MiB PWS，主要差距在渲染器基线。负值不能视为节省。测量含窗口透明配置变化，不含 DWM 进程与独立显存，也不代表完整启动器或长时峰值。

## 工程代价

- **现有路径，改动小**。Slint 1.18.1 的 `i-slint-backend-winit/renderer/sw.rs` 用 `SoftBufferPixel` 存预乘 Alpha，透明背景从零开始。softbuffer 0.4.8 在 `src/backends/win32.rs` 以 32 位 DIB 和 `BitBlt(SRCCOPY)` 复制脏区。此处由 DWM 完成合成。softbuffer 的 `src/lib.rs` 约定高字节为零，不能依赖它跨版本保证 Alpha。日后接入需一起处理 `ui/app.slint` 的 `Theme.bg` 和 `SurfaceBackground`，并复测显隐、DPI 与原生样式。
- **升级 Slint，成本中等**。[上游 #13568](https://github.com/slint-ui/slint/pull/13568) 已合并 Windows 跨 DPI 无效区域重绘修复，可单独评估含修复的版本。它不提供 softbuffer Alpha 保证。无升级内存实测，需重跑基线。
- **FemtoVG** 已有独立构建，维护成本较低，需覆盖不同 GL 驱动。内存见上。
- **自建呈现** 仅在目标机失败时再考虑。每张 32 位画面按宽×高×4 估算，100% / 150% 为 1.73 / 3.89 MiB，不等同进程增量。[Layered Window](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-updatelayeredwindow) 要接管预乘位图和整窗更新，至少一张，维护成本高，且[逐像素分层不支持系统圆角](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/apply-rounded-corners)，也不自动产生磨砂。[DirectComposition](https://learn.microsoft.com/en-us/windows/win32/comp_swapchain/comp-swapchain-examples) 需 DXGI 预乘交换链，双缓冲约 3.46 / 7.79 MiB，另计上传和设备资源，设备重建、同步和 DPI 维护成本最高。两条均未实作。

## 复现与真机待确认

```powershell
. ./scripts/lib/rust-environment.ps1
Initialize-VeloRustEnvironment
cargo run --locked --release --example backdrop_spike -- acrylic light
cargo run --locked --release --no-default-features --features renderer-femtovg --example backdrop_spike -- mica-alt dark --measure
```

参数为 `none|mica|mica-alt|acrylic` 和 `light|dark`。追加 `--opaque-host` 对照产品 winit 配置。内存测试给每种模式追加 `--measure`，确保窗口保持前台，检查 `sample_focused=true` 和 HRESULT。交互模式下拖动顶部移动，T 切换主题，H 隐藏后自动再显示，Esc 退出。

- [ ] 在真实 100% 和 150% 屏幕间拖动顶部，观察四角、细边、文字、残影和丢帧。快速反复按 T、H，切出切回，慢放检查首帧黑闪、标题按钮闪现和主题残留。
- [ ] 真 Win10 / Win11 22000 验证请求材质后仍可显隐、拖动和退出。另测关闭透明、高对比度、节能、集显与远程会话，重点核对失焦可读性。
