# Spike 3 · 启动器列表与连续呼出

**建议保留 Software，优先验证 Acrylic + Cloak 并仅对启动器窗口关闭 DWM 原生过渡。** 常规显隐能稳定显示。加入真实控件和快速交替输入后，单靠 Cloak 仍可能先露材质。主测内存与输入差异很小，主要代价是重新呼出时首帧约晚一个刷新周期。此结论限于本机，不建议据此直接全量切换。

## 工作负载

- 仓库 `4a569fd`，2026-12-20，Windows 11 26300.10253，RTX 5070 Ti，约 144 Hz，系统 125%，840 × 540 逻辑像素。各轮两组共用同一 Software release 二进制，实底用 `none + immediate`，实验组用 `acrylic + cloak`。比较整套方案，不能单独归因给某个 API。
- `examples/backdrop_spike.rs --launcher` 直接导入产品的 LauncherHeader（含 TextInput）、LauncherHome、ContentScroll、ResultRow、LauncherFooter、Theme 和图标。保留顶部和页脚实底。实底组用 SurfaceBackground，Acrylic 组让中部透明，等 Software 重绘返回并 GdiFlush 后解除 cloak。首页及列表沿用 240 ms 入场动画，结果行保留 140 ms 选中动画。
- 用正式 `Index::for_applications` 预建 10,000 条中英文合成数据，模糊搜索取前 8 项。首页有 8 个固定、16 个常用、12 个系统项目。使用仓库图标，不访问用户记录，不调用程序。未覆盖业务控制器、Shell 图标提取、真实历史权重、IME、托盘、全局热键和失焦策略。

## 深色主测

两组交替先后顺序，各 3 个新进程。每进程先输入两轮 `note` 逐字退格，再键入 `n`，用方向键滚到末行再返回。保留查询，常规呼出 10 次（隐藏 350 ms）。随后快速呼出 30 次（隐藏 80 ms，约每 200 ms 一轮），每轮触发后约 135 ms 交替送入退格和 N，让首页与结果入场动画在完成前再次被隐藏。

| 指标 | 实底 | Acrylic + Cloak |
|---|---:|---:|
| 常规首帧，30 次，P50 / P95 | 23.01 / 28.51 | 28.90 / 30.46 |
| 快速首帧，90 次，P50 / P95 | 21.64 / 28.43 | 27.99 / 29.67 |
| 连续输入至新画面，51 次，P50 / P95 | 14.17 / 14.83 | 14.12 / 15.08 |
| 快速显隐中输入，90 次，P50 / P95 | 13.59 / 14.39 | 13.63 / 14.37 |
| 非空搜索回调至模型更新，常规输入，P50 / P95 | 2.99 / 3.34 | 2.93 / 3.23 |
| 首页 PB / PWS（MiB） | 20.70 / 19.51 | 20.72 / 19.53 |
| 搜索并返回首行后 PB / PWS | 20.82 / 19.64 | 20.84 / 19.65 |
| 常规显隐后 PB / PWS | 20.82 / 19.64 | 20.84 / 19.65 |
| 快速显隐后 PB / PWS | 20.85 / 19.67 | 20.88 / 19.69 |

两种方案的输入响应差异小于采样间隔（约 6.95 ms）。Acrylic 组常规、快速首帧中位数分别多 5.89、6.35 ms，约一个刷新周期。快速首帧最慢为 55.56 ms，实底最慢 28.87 ms。快速显隐后 PB / PWS 中位数差距约 0.02 MiB（按未舍入数据相减）。

- **输入与列表**　282 条编辑事件均符合预期的查询长度和结果数，屏幕文字区域均有变化。方向键使滚动偏移在 −20 与 −6 逻辑像素之间往返。每次进程的 5 个检查点均有输入焦点，当前页不透明度已回到 1。未见崩溃、解锁超时、旧标记或首次可见后前景再次消失。
- **动画**　快速组每次从首页切到列表，在随后约 65 ms 可采到首行 8–10 种过渡颜色。保留原查询后常规再显示的首行则直接进入选中色，不能把每次 show 都算成播放了完整入场动画。高饱和红色底图下，未选中行的副标题对比度较差，实际界面需要再验证文字可读性。
- **闪烁**　常规组两边均为 0/30。快速组实底 0/90，Acrylic 9/90 次出现缺少前景的可疑样本，每次一个。另做颜色复测，Acrylic 2/32 次先从窗口淡出露出纯红 #FF0000，再出现三个位置全为 #FF0707 的 Acrylic 画面，最后才出现本轮输入框与页脚。这是可复现的材质先行，不能用旧窗口淡出完全解释。
- **浅色误判**　初版观察器只比较输入框与中部颜色，两者在浅色退出过渡时可能相等。补录页脚后发现这些画面仍有明显的淡出色差。脚本已改用三点区分，并记录新前景前的颜色序列（BeforeFirst，BGR，依次为输入框、中部、页脚）。初测的浅色告警不作为材质闪烁证据。

## 追查快速显隐

| Acrylic 变体 | 深色快速组有底色告警的呼出 | 首帧 P50 / P95（ms） |
|---|---:|---:|
| Cloak，默认系统过渡 | 9/90 | 27.99 / 29.67 |
| Cloak，仅本 HWND 禁用 DWM 过渡 | 0/90 | 28.18 / 29.38 |
| Cloak，保留原生过渡，额外 DwmFlush | 0/45 | 35.08 / 36.02 |

关闭 [DWM 窗口过渡](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute) 后，深色复测中也未检出淡出尾帧。快速组每次进入结果列表仍在采样区间内出现 9–10 种选中行颜色，Slint 动画仍运行。输入 P50 / P95 为 13.45 / 14.57 ms。该对照支持系统过渡与首帧提交存在竞争的推测，未证实 DWM 内部机制。额外等待 DwmFlush 的首帧约多 7 ms，不作为首选。

修正观察器后再做浅色对照，实底 0/12，Acrylic + Cloak 1/12（纯红之后的三个位置均为 #FF7B7B），另行禁用 DWM 过渡后两组各 0/20。当前样本无法证明任意刷新率或驱动都不闪烁。

## 如何读这些数字

- 时间单位为 ms，P95 按升序第 ⌈0.95 × N⌉ 项。首帧从重新显示请求开始，到首次同时看到搜索框和本轮蓝绿色标，排除预设的隐藏等待。输入从向本示例 HWND 投递按键，到查询模型更新后首次看到新的橙紫色标。另比对搜索框文字区域的像素变化。两者均包含采样开销，不代表物理按键或动画全部完成的时刻。
- 独立 PowerShell 观察器在窗口后放红底，读取合成后的画面，不保存截图。原色代表下层窗口。已隐藏的 HWND 仍可能有系统淡出过渡。重新显示后、下层尚未完全露出时，三个位置颜色不全相同且无新前景的样本单列为 Fade，无法仅凭这些点排除短暂残影。Blank 记录其余缺少新旧色标和搜索框的异常样本。Stale、Partial、Drop 分别表示旧色标、前景不完整、出现后再次缺失。
- PB / PWS 为 K32GetProcessMemoryInfo 的 Private Bytes / Private Working Set。按阶段取 3 个进程的中位数，不含 DWM、观察器和独立显存。短时间增长可能来自缓存，不能据此判断长期泄漏。[逐轮数据](spike3-launcher.csv) 的内存行按首页、列表末行、返回首行、常规呼出后、快速呼出后排列，原始单位为字节。

CSV 按 Experiment 区分各轮，不能把不同判据的 Blank 直接相加。dark3 为主测，light3 为浅色初测。traceDark3 / traceLight3 为补录颜色的诊断轮。三点颜色记录从诊断轮开始，早期数据留空。cleanLight3 为三点判据的浅色复测，offDark3 / offLight3 为禁用原生过渡的对照，flushDark3 为额外等待的对照。旧轮次未开启的开关补记为 False。

## 复现

```powershell
. ./scripts/lib/rust-environment.ps1
Initialize-VeloRustEnvironment
cargo build --locked --release --example backdrop_spike
$probe = './target/x86_64-pc-windows-msvc/release/examples/backdrop_spike.exe'
& $probe --launcher none dark
& $probe --launcher acrylic dark --reveal=cloak
& $probe --launcher acrylic dark --reveal=cloak --no-transitions
./examples/backdrop_launcher.ps1 -Runs 3 -Cycles 10 -Rapid 30
./examples/backdrop_launcher.ps1 -Runs 2 -Cycles 5 -Rapid 45 -NoTransitions
./examples/backdrop_launcher.ps1 -Runs 1 -Cycles 3 -Rapid 45 -Flush
./examples/backdrop_launcher.ps1 -Runs 1 -Cycles 2 -Rapid 12 -Theme light
./examples/backdrop_launcher.ps1 -Runs 1 -Cycles 2 -Rapid 20 -Theme light -NoTransitions
```

手动模式下输入文字搜索，↑↓ 选行，F7 / F8 分别触发常规和快速显隐，F9 采样，F10 切换主题，Esc 先清空再退出。自动测量使用 PowerShell 7，保持窗口前台无遮挡。建议再在 60 Hz、集显、跨 DPI、中文输入法候选窗和真实热键连击下目视检查焦点、淡出与局部残影。
