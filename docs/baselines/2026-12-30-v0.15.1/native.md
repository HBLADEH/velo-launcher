# WL08 原生调用计数与最大化回归

[验收矩阵](README.md) · [测试副本差异](native-counts.patch) · [原始计数](counts.csv) · [Windows 10 客机复测](win10.md)

## L01 修复复测（2026-12-30）

在[同一台 Windows 11 双屏机器](README.md)上先应用历史补丁末尾的测试，Software Product 库再次失败（2.36 s，退出码 101）。修复后原测试通过（2.34 s），再把用例扩展为[双屏连续更新回归](../../../src/platform/windows/group_layout/tests/wl04.rs)。所有比较均沿用四边各 ≤2 个物理像素。

### 偏移来源与修复

单独用标准 Win32 受控窗测量，正常态外框为 (200,160,640,420)，DWM 视觉框为 (207,160,626,413)，四边内缩为 (7,0,7,7)。最大化时分别是 (−8,−8,1936,1048) 和 (0,0,1920,1032)，内缩变为 (8,8,8,8)。两次 `GetWindowInfo` 的横纵边框均为 8，DWM 可见描边均为 1。把最大化内缩套到正常态外框，恰好产生下表中的四边误差。

[采集](../../../src/platform/windows/group_layout/snapshot.rs)保留原工作区坐标换算。对标题栏、可调整边框、客户区和实测四边均符合标准窗口特征的最大化窗口，上沿按正常态外框顶端计算，其余三边扣除 DWM 可见描边。描边查询失败时按显示器 DPI 查询系统细边框。非匹配窗口沿用实测边距。[恢复](../../../src/platform/windows/group_layout/placement.rs)优先使用同一任务在相同 DPI 下实测的正常态边距。采集不切换状态、不激活窗口，没有新增持久化字段、常驻线程或钩子。已存入旧记录的偏差须重新摆好窗口并更新布局。

### 受控窗口实测

每屏启动一个初始即最大化的受控实例，先采集，再由系统自行还原获取真值。每轮把记录经内存 JSON 编解码传给新实例，在主屏从不同位置开始，仅恢复、检查前台事件及目标屏、重新采集，再让 Windows 自行取消最大化。下一轮使用上轮重新采集的记录。下列坐标均为左、上、宽、高。

| 目标屏 | 系统原始视觉框 | 保存、更新及系统还原 | Software / FemtoVG | 最大四边偏差 |
| --- | --- | --- | --- | --- |
| 主屏 96 DPI | (207,160,626,413) | (207,160,626,413) | 3/3、3/3 | 0 px |
| 副屏 96 DPI | (2127,202,626,413) | (2127,202,626,413) | 3/3、3/3 | 0 px |

两份 Product 特性 Debug 库专项均通过 47/47，Software 64.11 s，FemtoVG 66.12 s，均无受控窗抢前台。已知正常框再最大化的独立采集也分别读回 (100,70,660,440) 和 (2020,112,660,440)，十轮贴边误差和接缝均为 0 px。模拟用例覆盖负原点、非对称边框、可见描边变化和不匹配的客户区。[Windows 10 系统细边框回退](win10.md)在单屏虚拟机另测通过。物理混合 DPI、自绘标题栏应用、真实提权和从编辑器保存后重启 Velo 的完整链路仍待验。

| Product 特性库测试 | SHA-256 |
| --- | --- |
| Software | `8A9EF4665CB43F6CFE1ADFDF832121C8B257CEC7FA5394A42B012549C3F085C9` |
| FemtoVG | `E9267120828809D7B94B958BF258FE242A52D63522680EEE82438C06317EF361` |

### 修复后的调用计数

另用 Software 非 Product Debug 计数副本跑双屏各三轮，10.55 s 通过。按下文相同口径，采样 60 次，最大化写入 6 次，位置、层序、还原写入和服务布局线程均为 0。拖动钩子安装和成功解除各 14 次，其中 8 次属于测试等待系统还原，6 次属于仅恢复。计数不含测试用的前台监听，也不代表所有 Win32 查询。计数副本 SHA-256 为 `C996F3FDB9743BF72D05E3F0D88BD0388C7014B58588CD9042690C84E185D31C`。原始失败版只跑过单屏一轮，不能直接比较总次数。

## L01 修复前的失败样本

**受控主窗口一开始就最大化时，保存的正常位置已偏移。** 只读采集、序列化再解码同一记录、退出受控程序，再在新受控实例上按相同应用 ID 仅恢复，最后让 Windows 自行取消最大化。分别以两个实例取消最大化后的 DWM 视觉框作为原始值和实测值。这里用内存 JSON 往返隔开读写阶段，没有经过完整编辑器或重启 Velo。

| 步骤 | 左、上、宽、高（物理 px） | 相对原始四边偏差（左、上、右、下） |
| --- | --- | --- |
| 首个实例，采集后由系统还原 | 207, 160, 626, 413 | 0, 0, 0, 0 |
| 刚采集的最大化记录 | 208, 168, 624, 404 | +1, +8, −1, −1 |
| 新实例恢复后由系统还原 | 208, 168, 624, 404 | +1, +8, −1, −1 |

首次计数版 2.08 s，退出码 101。移除所有计数，仅保留测试用例，新编译两份带 Product 特性的库测试。Software 三次 2.04 / 2.04 / 2.09 s，FemtoVG 三次 2.03 / 2.07 / 2.06 s，**六次均在每边 ≤2 px 断言处失败**，退出码 101。均已读回正确最大化状态，结果为 `Restored`。这说明恢复按已偏移的记录执行成功，不能证明与原窗口一致。对照用例从已知正常矩形写入，实际还原误差为 0 px。

## 修复前的调用范围

使用隔离的 Software Debug 测试副本，逐个过滤用例，串行执行。统计布局模块对 API 的实际调用次数，含测试主动打乱与读回，未全局拦截系统调用。窗口采样为 `probe::sample` 进入次数，不等于枚举出的 HWND 数。前两列写入分别为 `SetWindowPos` 位置与层序，后两列为 `SetWindowPlacement` 还原与最大化。钩子仅计 `Pump` 的成功安装和成功解除，包含测试为等待系统取消最大化而创建的 Pump，排除测试专用前台监听。线程列为实际进入服务布局线程的次数，不含临时最大化线程或旧版启动 STA。

| 测试 | 采样 | 位置 | 层序 | 还原 | 最大化 | 装钩 / 解钩 | 布局线程 | 耗时 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| WL06 子组及关闭自动 | 0 | 0 | 0 | 0 | 0 | 0 / 0 | 0 | 0.06 s |
| WL03 只读采集 | 5 | 0 | 0 | 0 | 0 | 0 / 0 | 0 | 1.23 s |
| WL04 十轮贴边、层序和状态 | 164 | 41 | 38 | 1 | 2 | 26 / 26 | 0 | 25.60 s |
| WL04 慢启动、拖动和尺寸 | 37 | 4 | 0 | 1 | 0 | 4 / 4 | 0 | 5.49 s |
| WL06 服务并发和历史 | 81 | 0 | 0 | 0 | 0 | 4 / 4 | 6 | 12.72 s |
| WL08 冷采集失败样本 | 12 | 0 | 0 | 0 | 1 | 3 / 3 | 0 | 2.08 s |

采样次数随调度变化，不作为固定阈值。子组及关闭自动的零计数只覆盖此用例，不能外推五个交互入口。计数副本测试程序 SHA-256 为 `1AB27CFDD9EEFB8F85BD86764D63E113009F3E9B28AE055280E4B219E1CE205C`。去计数复测程序分别为 Software `49C16AE4E43693B9B56AF40121502A7320912E8BB74BF1075A8077E8DB968112` 和 FemtoVG `DD20CC33496F92D022A2F4FB68B1502D332513F03C73BA46774956C26E3711F6`。

## 复现

在修复后工作树根目录使用锁定环境，先编译 `wl01_test_window`。正式回归已进入测试模块，无需应用补丁。

```powershell
. ./scripts/lib/rust-environment.ps1
$null = Initialize-VeloRustEnvironment
cargo build --locked --example wl01_test_window
if ($LASTEXITCODE) { throw 'helper' }
foreach ($r in 'software','femtovg') {
    cargo test --locked --no-default-features --features "renderer-$r,product" --lib -- group_layout wl05 wl06 --include-ignored --nocapture --test-threads=1
    if ($LASTEXITCODE) { throw $r }
}
```

只测冷采集时，把三个过滤词换成 `wl08_cold`。另测调用次数时，在上述环境继续运行以下命令。只对临时副本应用计数补丁，排除已归档的旧测试。

```powershell
$copy = 'target/tasks/wl08-' + [guid]::NewGuid().ToString('N')
New-Item -ItemType Directory $copy | Out-Null
foreach ($p in 'Cargo.toml','Cargo.lock','src','ui','windows') {
    Copy-Item -LiteralPath $p -Destination $copy -Recurse
}
New-Item -ItemType Directory "$copy/docs/plans/velo-v0.15" -Force | Out-Null
Copy-Item docs/plans/velo-v0.15/direct-open-cases.json "$copy/docs/plans/velo-v0.15/"
Add-Content "$copy/Cargo.toml" '
[lib]
name = "wl08_cold_counts"'
$patch = 'docs/baselines/2026-12-30-v0.15.1/native-counts.patch'
git apply --directory=$copy --exclude='*/tests/wl04.rs' $patch
if ($LASTEXITCODE) { throw 'patch' }
cargo test --locked --manifest-path "$copy/Cargo.toml" --target-dir target --lib wl08_cold -- --ignored --nocapture --test-threads=1
```
