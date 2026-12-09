# Velo 的 Scoop 清单

`velo-launcher` 面向 Windows 10/11 x64 的当前用户安装，使用 Software 便携 ZIP。Scoop 创建开始菜单快捷方式，并将设置、固定项和历史记录保存在 `<Scoop 根目录>\persist\velo-launcher\data`。普通卸载会保留这些数据。

## 生成清单

在 PowerShell 7.4 或更新版本中运行以下命令。`-Archive` 使用已包含 Scoop 兼容改动的 `velo-rust-x64-portable.zip`，`-Version` 使用不带 `v` 的版本号。输出目录需已存在。

```powershell
./scripts/new-scoop-manifest.ps1 -Version $version -Archive $portableZip -OutputDirectory $manifestDir
```

生成的 `velo-launcher.json` 使用 GitHub Release 的版本化 URL 和本地 ZIP 的 SHA-256。为 Extras 准备清单时，使用已发布的稳定版产物，并对照该版本的 `SHA256SUMS.txt` 核对。Scoop 的 `checkver` 跟踪 GitHub 的稳定版，`autoupdate` 从对应版本的 `SHA256SUMS.txt` 读取校验值。

## 本地验收

加上 `-Local` 可让清单指向本地 ZIP。将生成的清单放入测试 bucket 的 `bucket` 目录，便于在相同包名下切换版本。

1. 安装 `velo-launcher`，从开始菜单启动 Velo，并在「设置 → 关于」查看 Scoop 更新命令。
2. 保存设置并固定项目，再从托盘退出。替换测试 bucket 的清单后运行 `scoop update velo-launcher`，重新启动并确认原有数据可用。
3. 运行 `scoop uninstall velo-launcher`，确认开始菜单快捷方式已移除。重新安装后检查设置和固定项仍可读取。
4. 对独立生成的发布清单运行 Scoop 的 `checkver.ps1`，确认版本、下载地址和 SHA-256 与公开发行版一致。
