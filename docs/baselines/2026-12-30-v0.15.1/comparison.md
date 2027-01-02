# L16 无布局组合的同机对照

[返回 WL08](README.md) · [v0.15.0 历史基线](../2026-12-28-v0.15.0/README.md)

历史基线的隐藏进程采样使用另一台机器，未给出相同无布局组合的端到端耗时。本轮以 v0.15.0 功能提交 `1cfa6e5a8353ffb75a2d67bae303f96b6c081268` 和当前 WL08 工作树重新编译。两侧 `Cargo.lock` SHA-256 同为 `360CEA1EA825E88CC81B8772304B3069BE4050C096F5C19A2409C807231E85D3`。

## 测量范围

[同一探针](group_bench.rs)链接相应 renderer 的 Product Release 库，只创建业务 Runtime，未创建 Slint 窗口、托盘、热键或 GPU 上下文。每个独立进程使用新数据目录、两个已运行的受控程序和一组没有布局的应用，关闭 Program Files 扫描和自动更新。每次从调用 `launch_group` 开始计时，到收到对应最终报告并核对全部已运行、历史已保存、应用/目录/网址/代理均无派发为止。计入磁盘历史提交、线程调度和事件交接。每个 helper 只允许出现一条启动标记，并等待退出。

每种渲染器依次运行旧、新、新、旧、新、旧、旧、新。每进程 35 次，前 5 次预热保留在 CSV，统计后 30 次。第 35 次后静置 1 秒，父进程在子进程等待标准输入时采样一次 Private Bytes、工作集、线程和句柄。耗时单位为微秒，资源单位为字节。工作集与私有提交量分别比较。启动未运行应用的行为另用原生派发探针核验。

## 结果

**不能确认零性能或内存回退。** 两轮共 32 个新进程，1,120 次运行中 160 次预热，正式比较 960 次。每个渲染器、每版 240 次计时和 8 次资源采样，按版本合并原始值取中位数，P95 用排序后的第 ⌈0.95n⌉ 个值。下表为 v0.15.0 → WL08。[逐次耗时](timings.csv)保留预热行 0–4 和长尾，[逐进程资源](resources.csv)包含两轮全部进程。第一轮先 Software，第二轮先 FemtoVG。

| 渲染器 / 轮次 | 中位数 ms | P95 ms | 最大 ms |
| --- | ---: | ---: | ---: |
| Software 1 | 66.8595 → 66.8600 | 68.124 → 68.471 | 122.914 → 118.684 |
| Software 2 | 77.9900 → 77.9795 | 89.360 → 95.859 | 138.968 → 148.276 |
| Software 合并 | 70.3695 → 76.1200 | 89.017 → 89.161 | 138.968 → 148.276 |
| FemtoVG 1 | 66.9355 → 67.0060 | 97.854 → 152.891 | 249.169 → 303.766 |
| FemtoVG 2 | 77.2980 → 67.0890 | 89.028 → 88.559 | 103.925 → 198.926 |
| FemtoVG 合并 | 67.1430 → 67.0385 | 96.800 → 113.342 | 249.169 → 303.766 |

| 渲染器 | Private Bytes 中位数（B） | 工作集中位数（B） | 线程 | 句柄中位数 |
| --- | ---: | ---: | ---: | ---: |
| Software | 9,224,192 → 9,117,696 | 32,913,408 → 33,030,144 | 13 → 13 | 370 → 378 |
| FemtoVG | 8,603,648 → 8,941,568 | 32,718,848 → 33,142,784 | 13 → 13 | 370 → 378 |

两版全部进程采样时均为 13 线程。Software 工作集增加 116,736 B，私有提交量减少 106,496 B。FemtoVG 工作集增加 423,936 B，私有提交量增加 337,920 B。两种构建句柄中位数均多 8 个。单个时点无法判定句柄是否持续增长。实际派发、读写原件与线程数按本次样本核对，另见[布局调用计数](native.md)。

合并 P95 分别增加 0.16% 和 17.09%。两轮绝对延迟存在差异，FemtoVG 第一轮 P95 上升、第二轮略降，私有提交量分轮变化方向也不一致。不能将单轮差异直接归因于布局或渲染开销。放行前应固定后台负载与应用库，复测完整进程和重复运行后的句柄趋势。另有一次仅用旧版 Software 在编译期间检查探针读写的试运行，没有配套新版本，未混入两轮比较。

## 路径核对

- [服务入口](../../../src/core/service.rs)的 `run_group` 先对原始组调用 [layout_eligibility](../../../src/core/group_layout.rs)。无记录、自动关闭、没有直接应用、包含子组以及单项重试和强制启动均不进入 `layout::dispatch`，继续调用原有 `group_launch::run`。原组合已有的进程存在性检查和管理员启动仍保留。
- [布局任务](../../../src/core/service/layout.rs)只有显式采集、仅恢复或自动派发后存在等待项时才创建线程。初始化只有空槽，结束按 run_id 释放。拖动监听由[恢复过程](../../../src/platform/windows/group_layout/restore.rs)安装，[Pump::drop](../../../src/platform/windows/group_layout/events.rs)解除。最大化临时线程只在对应写入时创建。没有发现无布局路径新增常驻布局线程、钩子或轮询。
- 这项比较覆盖服务热路径，不能推出完整桌面进程、首次启动、不同目录规模、工作台、真实 UAC 或所有无布局组合都零回退。没有预设允许回退的百分比。

### 采样程序身份

| 受控探针 | SHA-256 |
| --- | --- |
| Software 旧 | `48A3F9C40AE3B6B54CA2F55AADFE02C9D4876BA9A82580B3D7E94E371D6380CF` |
| Software 新 | `68940E83963C49139D399187233CAFD870284C0BEA33D2E68F8EE7B050F0612F` |
| FemtoVG 旧 | `7851EC66F62FAEA1AFF54D2B86AC282C242701C028687E8D5B5933FD0EF7B30F` |
| FemtoVG 新 | `5D4C218A48546222E136023BB409F4D6F3E5DC03866BCBBFD9CD1D50E479DE19` |
| 两轮共用 helper | `0D4DBC402746767A0EAD14FD43EEC1A012E59414EC2C9A7296E7E67A820D8643` |

## 同机复现

在仓库根目录准备一个全新的 `target/tasks/` 子目录。以下命令中的 `$task` 指该目录。旧版源码单独解压，不切换工作分支。两份库沿用同一 Cargo 缓存，按 Cargo 返回的实际产物链接。

```powershell
. ./scripts/lib/rust-environment.ps1
$null = Initialize-VeloRustEnvironment
$env:CARGO_INCREMENTAL = '0'
$env:CARGO_BUILD_JOBS = '3'
$task = (New-Item -ItemType Directory -Path ("target/tasks/wl08-" + [guid]::NewGuid().ToString('N'))).FullName
git archive --format=zip -o "$task/base.zip" 1cfa6e5 Cargo.toml Cargo.lock src ui windows licenses build.rs rust-toolchain.toml .cargo
if ($LASTEXITCODE) { throw 'archive' }
Expand-Archive -LiteralPath "$task/base.zip" -DestinationPath "$task/old"
cargo build --locked --example launch_groups_helper
if ($LASTEXITCODE) { throw 'helper' }
$bench='docs/baselines/2026-12-30-v0.15.1/group_bench.rs'
foreach($build in 'old','new'){
    $manifest=if($build -eq 'old'){"$task/old/Cargo.toml"}else{'Cargo.toml'}
    foreach($renderer in 'software','femtovg'){
        $name="$renderer-$build"
        $log="$task/$name-build.log"
        $json = cargo build --release --locked --lib --no-default-features --features "renderer-$renderer,product" --manifest-path $manifest --target-dir target --message-format=json 2> $log
        if($LASTEXITCODE){$json |Select-Object -Last 3; throw 'build'}
        $library = @($json | ConvertFrom-Json | Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'velo_slint' }|ForEach-Object filenames | Where-Object { $_ -like '*.rlib' })
        if($library.Count -ne 1){throw 'library count'}
        "$name $((Get-FileHash $library[0]).Hash)" | Tee-Object -FilePath "$task/libhash.log" -Append
        rustc --edition 2024 --target x86_64-pc-windows-msvc -C opt-level=3 -C codegen-units=1 -C panic=abort -C target-feature=+crt-static -C lto=thin -L dependency=target/x86_64-pc-windows-msvc/release/deps -L dependency=target/release/deps --extern "velo_slint=$($library[0])" $bench -o "$task/$name.exe" 2>> $log
        if($LASTEXITCODE){Get-Content $log -Tail 20; throw 'link'}
        (Get-FileHash "$task/$name.exe").Hash
    }
}
```

将下段保存为任务目录内的 `sample.ps1`，在同一会话执行 `& "$task/sample.ps1" -ProbeDirectory $task -OutputDirectory "$task/samples"`。第二轮交换外层渲染器顺序，改用 `"$task/reverse"`，两轮 CSV 合并时首列加 `batch` 1 或 2。采样时不与其他编译或桌面验证并行。

```powershell
# Run from the repository root after building both pairs of probes.
param(
    [Parameter(Mandatory)][string]$ProbeDirectory,
    [Parameter(Mandatory)][string]$OutputDirectory
)
$ErrorActionPreference = 'Stop'
$helper = (Resolve-Path 'target/x86_64-pc-windows-msvc/debug/examples/launch_groups_helper.exe').Path
$out = (New-Item -ItemType Directory -Path $OutputDirectory).FullName
$times = Join-Path $out 'timings.csv'
$memory = Join-Path $out 'resources.csv'
'renderer,run,build,round,elapsed_us' | Set-Content $times
'renderer,run,build,private_bytes,working_set_bytes,threads,handles' | Set-Content $memory
foreach ($renderer in 'software','femtovg') {
    $run = 0
    foreach ($build in 'old','new','new','old','new','old','old','new') {
        $run++
        $probe = Join-Path $ProbeDirectory "$renderer-$build.exe"
        $start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path $probe).Path)
        $start.ArgumentList.Add($helper)
        $start.ArgumentList.Add((Join-Path $out "$renderer-$run"))
        $start.UseShellExecute = $false
        $start.CreateNoWindow = $true
        $start.RedirectStandardInput = $true
        $start.RedirectStandardOutput = $true
        $process = [Diagnostics.Process]::Start($start)
        try {
            $rows = @(while ($null -ne ($line = $process.StandardOutput.ReadLine())) {
                if ($line -eq 'sample') { break }
                if ($line -notmatch '^\d+,\d+$') { throw 'Unexpected output' }
                "$renderer,$run,$build,$line"
            })
            if ($rows.Count -ne 35 -or $line -ne 'sample') { throw 'Incomplete sample' }
            $process.Refresh()
            $sample = "$renderer,$run,$build,$($process.PrivateMemorySize64),$($process.WorkingSet64),$($process.Threads.Count),$($process.HandleCount)"
            $process.StandardInput.WriteLine()
            if (!$process.WaitForExit(60000) -or $process.ExitCode -ne 0) { throw 'Probe failed' }
            $rows | Add-Content $times
            $sample | Add-Content $memory
            $sample
        } finally {
            $process.StandardInput.Dispose()
            $process.Dispose()
        }
    }
}
```
