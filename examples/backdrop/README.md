# Windows 11 原生背景预研

**换机复测从 [Spike 3](spike3-launcher.md) 开始。** 首台机器上，Software 可以显示真实的 Acrylic。仅等待 Slint 首帧再解除 Cloak，快速呼出仍有 9/90 次可疑底色帧。仅对示例窗口关闭 DWM 原生过渡后，深色 0/90、浅色 0/20，Slint 动画继续运行。需在其他设备复核。

## 启动交互示例

按[开发环境说明](../../docs/development.md#环境)准备 Windows x64 工具链。在仓库根目录打开 PowerShell 7，运行以下命令。

```powershell
. ./scripts/lib/rust-environment.ps1
Initialize-VeloRustEnvironment
cargo build --locked --release --example backdrop_spike
$probe = './target/x86_64-pc-windows-msvc/release/examples/backdrop_spike.exe'
& $probe --launcher acrylic dark --reveal=cloak --no-transitions
```

输入 `note`，用方向键滚到末项再返回。F7 隐藏 350 ms，F8 隐藏 80 ms 后自动恢复。F9 在终端输出内存，F10 切换主题，Esc 清空或退出。示例使用 1 万条内存样本，复用正式 Slint 控件和搜索索引，不加载用户配置或启动应用。

关闭窗口后，用同一份 Software 构建对照默认系统过渡和实底。

```powershell
& $probe --launcher acrylic dark --reveal=cloak
& $probe --launcher none dark
```

## 另一台机器的对照测试

运行脚本时使用可交互桌面，保持窗口前台无遮挡。观察器会显示红色参照窗口，向示例发送按键并读取合成画面的采样点。脚本不保存截图。以下命令把测量表写入已忽略的独立目录。

```powershell
$out = Join-Path .dev-data ('backdrop-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Path $out -Force | Out-Null
./examples/backdrop_launcher.ps1 -Runs 3 -Cycles 10 -Rapid 30 |
    Export-Csv (Join-Path $out 'default.csv') -Encoding utf8
./examples/backdrop_launcher.ps1 -Runs 2 -Cycles 5 -Rapid 45 -NoTransitions |
    Export-Csv (Join-Path $out 'no-transitions.csv') -Encoding utf8
```

记录 Windows build、显卡驱动、刷新率、DPI 和系统透明效果设置。优先检查 60 Hz、集显、100% / 150% 跨屏、中文输入法和连续热键。对照首帧、输入响应和焦点，区分旧窗口淡出与重新显示后的底色帧。高饱和底图下也要看未选中行的文字对比度。

## 代码与实测

| 阶段 | 关注点 | 复现入口 |
|---|---|---|
| [Spike 1](spike-win11-backdrop.md) | Software / FemtoVG、三种材质、内存、降级 | [Rust 示例](../backdrop_spike.rs) |
| [Spike 2](spike2-win11-backdrop.md) | 简单窗口首帧时序与慢帧注入 | [显隐脚本](../backdrop_recall.ps1) · [测量表](spike2-win11-backdrop.csv) |
| [Spike 3](spike3-launcher.md) | 列表、输入、动画和快速显隐 | [启动器脚本](../backdrop_launcher.ps1) · [测量表](spike3-launcher.csv) |

测量表只包含合成工作负载的结构化结果。各轮测量使用当时的示例版本，后续扩充了界面和诊断字段。复测时应在同机同一构建内比较。若已切换到 FemtoVG，先重新构建默认 Software，两个构建使用相同的 EXE 路径。
