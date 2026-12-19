# Spike 2 · Software + Acrylic 再呼出

> 后续的 [Spike 3](spike3-launcher.md) 加入了真实列表和连续显隐。高频呼出仍可能只显示底色，建议一并检查关闭系统窗口过渡的对照结果。

**结论**　建议进入真机验证的是 `--reveal=cloak`，不额外等待 DwmFlush。本机深色对照中，仅有磨砂底色的呼出由 30/30 降到 0/30，首帧延迟和进程内存未见明显增加。结果支持“窗口先暴露、前景后到达”的判断。仅覆盖当前环境的采样点，不能承诺所有设备零闪烁。

## 从隐藏到可见

复用 `examples/backdrop_spike.rs`，只改变 H 触发的 hide/show，不改首次启动。三组都复用同一 HWND，保留全客户区扩框、深浅色、圆角、无边框样式修正。Slint 1.18.1 的 `i-slint-backend-winit/winitwindowadapter.rs` 在 `set_visibility` 里先让窗口可见，再标记整窗重绘。事件过滤器先收到 RedrawRequested，返回 Propagate 后才调用 draw，Software 再将脏区交给 softbuffer。

| 参数 | 处理方式 |
|---|---|
| `--reveal=immediate`（默认） | 沿用 Spike 1，直接 show，DWM 可能先合成材质。 |
| `--reveal=cloak` | show 前置 [DWMWA_CLOAK](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute)，允许窗口绘制但暂不显示。首次重绘事件放行后用零时长 Slint 定时器回到事件循环，在 UI 线程 [GdiFlush](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-gdiflush) 后解除 cloak。 |
| `--reveal=flush` | 在上一组解除 cloak 前额外同步调用 [DwmFlush](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/nf-dwmapi-dwmflush)，观察多等一次的收益。 |

这里的延后回调依赖当前同步 Software 路径。它不能证明 GPU 已呈现，DwmFlush 也不保证 GDI 帧已经上屏。设 cloak 失败则沿用直接显示，未收到重绘时安排 200 ms 定时解锁，解除失败则退出示例。定时器依赖 UI 线程继续运行。

## 实测

2026-12-20，Win11 26300.10253，RTX 5070 Ti，约 144 Hz，125%（1050×675），透明效果开，x64 release，单独启用 Software。和 Spike 1 相同的窗口，不加载启动器业务。

深色主测轮换三种模式的运行顺序，每种 3 个新进程，每进程连续 10 次呼出。下表按呼出统计，时间为毫秒，内存为 MiB。除 P95 外均取中位数。

| 时序 | 仅底色的呼出 | show 流程返回 | 首帧 P50 | 首帧 P95 | Private Bytes | Private Working Set |
|---|---:|---:|---:|---:|---:|---:|
| immediate | 30/30 | 14.74 | 26.87 | 32.37 | 5.629 | 5.016 |
| cloak | 0/30 | 14.75 | 26.65 | 30.27 | 5.629 | 5.016 |
| flush | 0/30 | 13.94 | 33.51 | 43.65 | 5.621 | 5.012 |

- 原时序每次在新前景出现前恰好采到一次 #545454 灰面。90 次均未检出全黑、旧色标、前景不全或出现后再次丢失。没有超时或材质回退，内存采样时均处于前台。
- 采样间隔约 6.95 ms。cloak 的 P50 比原时序少 0.22 ms，差距小于采样间隔，不能据此宣称加速。flush 比 cloak 多 6.86 ms，未观察到额外收益。示例没有新增帧缓存，cloak 和原时序两项内存中位数相同。

**慢帧与浅色复核**　深色下仅对再呼出的第一次重绘注入 32 ms 阻塞，模拟前景迟到。原时序 6/6 次出现底色，每次连续 5–6 个样本。cloak 和 flush 分别为 0/6、0/6，三组首帧中位数依次为 60.17、59.23、69.49 ms。延后显示让用户多看一会儿下层画面，无法缩短实际绘制耗时。

浅色无延迟下原时序 5/5 次出现 #D3D3D3，另两组均为 0/5。关闭追踪后复查 cloak，重新显示后前景和 Acrylic 仍正常，切换主题、模拟属性不支持时实底回退也正常。[123 次逐轮数据](spike2-win11-backdrop.csv) 包含三组实验，主测数据补齐了主题和慢帧开关两列。

## 测量口径

- 独立 PowerShell 进程在后方放纯红窗口，向示例发送 H。800 ms 隐藏结束、准备重新显示时记为起点，包含 DWM 设置和样式修正。两端共用 GetSystemTimePreciseAsFileTime。每次从合成后的屏幕复制一列像素，同时检查标题区、中部材质和底部蓝绿交替的前景块。不会保存截图。
- 三点全红表示窗口尚未出现在屏幕上。排除下层纯红和上一轮色标后，标题与新色标均缺失计为底色样本。每轮只要命中一次即计为一次异常呼出。首次同时读到标题底色和本轮色标的采样结束时刻用于计算首帧延迟。该指标含采样延迟，不包括 800 ms 隐藏等待、实际热键分发或完整业务加载。P95 取 30 个样本升序排列后的第 29 项。
- show 流程返回约 320 ms 后通过 K32GetProcessMemoryInfo / EX2 读取示例进程 Private Bytes 和 Private Working Set。单位 MiB，不含观察器、DWM 或独立显存。重复呼出不是多个独立进程，不据此推断长期峰值或泄漏。

## 复现

```powershell
. ./scripts/lib/rust-environment.ps1
Initialize-VeloRustEnvironment
cargo build --locked --release --example backdrop_spike
./target/x86_64-pc-windows-msvc/release/examples/backdrop_spike.exe acrylic dark --reveal=cloak
# 按 H 再呼出，T 换主题，Esc 退出后再执行以下命令
./examples/backdrop_recall.ps1 -Runs 3 -Cycles 10
./examples/backdrop_recall.ps1 -Cycles 6 -SlowFrame
./examples/backdrop_recall.ps1 -Cycles 5 -Theme light
```

使用 PowerShell 7，在可交互桌面运行。保持示例在前台，避免其他窗口遮挡。脚本逐轮输出对象，可接 `Export-Csv`。Blank、Stale、Partial、Drop 分别统计前景前仅有底色、旧标记、前景不全、首帧后再次缺失的样本数。内存字段 PB、PWS 为字节。

**仍需实机目视**　优先用高速录像检查 60 Hz / 高刷新率、100% / 150% 跨屏、集显和重负载下的首帧、圆角、残影及焦点。观察器只看三个位置，可能漏掉更短或局部异常。小示例未覆盖真实列表、IME、热键抢焦和连按取消，结论不外推到正式产品或 FemtoVG。
