<p align="center">
  <img src="ui/assets/logo.png" alt="Velo 标志" width="128" height="128" />
</p>

<h1 align="center">Velo</h1>
<p align="center"><strong>按下快捷键，即刻开启所想。</strong><br /><sub>Fast. Light. Ready.</sub></p>
<p align="center"><strong>简体中文</strong> · <a href="README.en.md">English</a></p>
<p align="center">
  <a href="https://github.com/HBLADEH/velo-launcher/actions/workflows/ci.yml?query=branch%3Amain"><img src="https://github.com/HBLADEH/velo-launcher/actions/workflows/ci.yml/badge.svg?branch=main" alt="Rust Windows CI 状态" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT 许可证" /></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078D4" alt="Windows 10 / 11" />
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Slint-dea584" alt="Rust + Slint" />
</p>
<p align="center">
  <a href="https://velo.hbladeh.chatgpt.site/">官网</a> ·
  <a href="https://github.com/HBLADEH/velo-launcher/releases/latest">下载</a> ·
  <a href="#快速上手">快速上手</a> ·
  <a href="#velo-是怎么实现的">实现原理</a> ·
  <a href="docs/user-guide.md">用户指南</a> ·
  <a href="CONTRIBUTING.md">参与贡献</a> ·
  <a href="https://github.com/HBLADEH/velo-launcher/issues">问题反馈</a>
</p>
<p align="center">
  <a href="https://qm.qq.com/q/exjnqf7PuU">加入 QQ 交流群（953682831）</a>
</p>

**Velo** 是一款面向 **Windows 10 / 11 x64** 的轻量原生中文应用启动器，使用 **Rust + Slint** 构建。按下 `Alt+Space`，输入应用名、拼音、首字母或自定义别名，按 `Enter` 即刻启动。

### 为什么用 Velo？

- **极轻原生单进程**：Rust 业务与 Slint 界面运行在同一进程，不依赖 Electron 或 WebView2；托盘菜单可实时查看当前内存占用（实测条件与数据见[基线索引](docs/baselines/README.md)）。
- **场景化「启动组合」与精准切回**：在搜索结果里跨查询勾选多个应用（如「写代码」「剪辑」「开黑」），一键批量启动；**需要管理员权限的成员共用一次 UAC 确认**；再次启动自动跳过已运行程序、只补开缺项；整组都已运行时可就地直接**切回唯一窗口**。
- **为中文与键盘流打磨**：支持全拼、首字母、常用多音词、单字符拼写容错与右键自定义别名；按住 `Ctrl` 显示 `1–9` 编号直达；可选对接 **Everything** 极速搜文件，或开启侧键 **工作台 / 快捷盘**。
- **本地优先、MIT 开源**：无需账号，应用搜索在本机完成，设置、索引与使用记录全部保存在本地（详见[匿名使用统计](#匿名使用统计)）。

> **最新版本 [v0.14.1](docs/releases/0.14.1.md)**：新增启动列表与最近活动、托盘实时内存查看、搜索结果跨查询建组合、单窗口切回与 `Ctrl+1–9` 编号直达，并修复退出启动器后更新进度中断的问题。

### [v0.15.0 开发预览](docs/releases/0.15.0.md)（尚未发布）

- [启动组合](docs/user-guide.md#混合与嵌套组合)可以一起打开应用、项目文件夹和文档网页，也可以引用其他组合。再次运行时跳过已运行的应用，文件夹和网页每次都会打开。
- 在[应用搜索框](docs/user-guide.md#网址目录与算式)输入完整网址或本地目录路径，按 `Enter` 打开。输入 `=(1280+320)*0.8`，按 `Enter` 复制 `1280`。
- 可以把组合绑定到[工作台](docs/user-guide.md#工作台测试版)的短按槽位或长按方向，也可以开启[双击 Ctrl 或 Alt 呼出](docs/user-guide.md#录制全局快捷键)。

试用前请[备份配置](docs/user-guide.md#备份与恢复配置)。保存混合组合会升级组合文件格式，回到 v0.14.1 时需要恢复旧文件。

---

## 界面预览

以下是 **v0.14.1 Software 免安装版** 的 Windows 实机截图，使用独立演示数据。点击表格中的图片可查看原图，更多截图与说明见[截图目录](docs/images/README.md)。

<!-- 后续录好 15 秒核心演示动图（跨查询建组合 → 补开缺项 → 切回唯一窗口）后，可直接放在此处 -->

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/v0.14.1/home-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/images/v0.14.1/home-light.png" />
    <img src="docs/images/v0.14.1/home-light.png" alt="Velo 首页，展示已固定的应用和启动组合、常用项目与 Windows 系统快捷" width="840" />
  </picture>
</p>
<p align="center"><em>首页集中展示固定项目、启动组合、常用项目与系统快捷，也可在设置中精简为单个搜索框。</em><br /><a href="docs/images/v0.14.1/home-light.png">查看浅色首页</a> · <a href="docs/images/v0.14.1/home-dark.png">查看深色首页</a></p>

<table>
  <tr><th width="50%">启动组合</th><th width="50%">外观设置</th></tr>
  <tr>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/launch-groups.png"><img src="docs/images/v0.14.1/launch-groups.png" alt="启动列表中的专注工作组合包含 Word、Excel 和记事本" width="420" /></a><br />点卡片查看成员，点「启动」仅补开尚未运行的应用，全运行可直接切回窗口。</td>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/appearance.png"><img src="docs/images/v0.14.1/appearance.png" alt="外观设置中的 Windows 蓝主题预览、浅色主题和列表排列" width="420" /></a><br />自由切换浅/深色主题、列表/网格排列，或将首页精简为一个搜索框。</td>
  </tr>
  <tr><th width="50%">列表搜索</th><th width="50%">Everything 文件搜索</th></tr>
  <tr>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/search-list.png"><img src="docs/images/v0.14.1/search-list.png" alt="列表搜索公开演示应用，显示名称、路径和选中状态" width="420" /></a><br />名称、路径与图标一目了然，方向键选择或按住 Ctrl 用 1–9 编号直达。</td>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/everything-search.png"><img src="docs/images/v0.14.1/everything-search.png" alt="会议纪要查询命中一个文件夹和四份文档" width="420" /></a><br />按 Tab 切换文件模式，支持 Everything 语法、打开、定位与复制路径。</td>
  </tr>
  <tr><th width="50%">网格搜索</th><th width="50%">右键菜单</th></tr>
  <tr>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/search-grid.png"><img src="docs/images/v0.14.1/search-grid.png" alt="深色网格中一行展示八个应用" width="420" /></a><br />图标与名称按网格排列，支持四个方向键快速选择。</td>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/context-menu.png"><img src="docs/images/v0.14.1/context-menu.png" alt="7-Zip 的深色菜单包含用此应用建组合和设置搜索别名" width="226" /></a><br />右键或按 Shift+F10，给应用设置搜索别名，或直接用它新建组合。</td>
  </tr>
  <tr><th width="50%">工作台（测试版）</th><th width="50%">快捷盘（测试版）</th></tr>
  <tr>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/workspace-panel.png"><img src="docs/images/v0.14.1/workspace-panel.png" alt="工作台上方是全局动作，下方是当前应用的专属动作" width="320" /></a><br />短按鼠标侧键打开双区矩阵（全局动作 + 当前应用专属动作）。</td>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/workspace-gesture.png"><img src="docs/images/v0.14.1/workspace-gesture.png" alt="快捷盘向上选中启动器，中央显示松开执行" width="278" /></a><br />长按鼠标侧键划向绑定方向，松开即刻执行。</td>
  </tr>
</table>

---

## 主要功能

- **中文应用搜索**：支持中文、英文、全拼、首字母、高频多音词、模糊匹配与单字符拼写容错，结合启动频率、最近使用和查询历史动态排序。
- **[编号直达与窗口切回](docs/user-guide.md#候选项排列与右键菜单)**：右键可为应用设置搜索别名。按住 `Ctrl` 显示编号，用主键盘上排 `1–9` 直接打开对应结果（系统快捷只选中，仍需按 `Enter` 确认）。在「设置 → 常规」开启「优先切回已打开的应用」后，支持直接切回唯一可确认的窗口。
- **[启动组合](docs/user-guide.md#启动组合)**：在搜索结果底栏点「建组合」，可跨多次搜索勾选成员，命名后一键保存并启动。同一组中需要管理员权限的成员共用一次 UAC 确认；再次运行自动跳过已运行成员；「最近活动」保留本次运行中最近 20 次启动与重试记录，最新一条支持单独重试未完成项。
- **[Everything 文件搜索](docs/user-guide.md#everything-文件搜索)**：在「设置 → 搜索」启用并保存（默认关闭，需运行 Everything 默认实例）。按 `Tab` 切换文件模式，支持名称、路径及 Everything 语法，以及打开、定位所在目录和复制完整路径。
- **[工作台与快捷盘（测试版）](docs/user-guide.md#工作台测试版)**：可为不同应用配置文本、快捷键与文件入口，支持鼠标侧键或备用快捷键呼出（默认关闭）。
- **自动索引与自定义项目**：自动发现开始菜单、桌面、Windows Apps、Program Files、Steam 游戏快捷方式及自定义目录中的应用并去重过滤；支持拖入、选择或粘贴文件夹、`.exe`、`.lnk`、`.url` 路径，直接搜索并固定到首页。
- **外观、布局与多屏会话**：支持[自定义首页布局](docs/user-guide.md#自定义首页布局)（含精简仅搜索框）、浅/深色/跟随系统主题、列表/网格排列及 Windows 11 系统圆角。默认在鼠标所在显示器呼出，隐藏后再呼出自动保留当前页面、查询与草稿状态。
- **本地备份与安全更新**：所有配置与记录存于本机，支持一键[备份与恢复](docs/user-guide.md#备份与恢复配置)（设置、工作台、自定义项目、固定项与启动组合）。内置 GitHub Releases 更新检查，下载后校验 SHA-256、安装前自动备份配置，并通过[独立进度窗口](docs/user-guide.md#更新-velo)展示更新阶段。

---

## 下载与安装

前往 [GitHub Releases](https://github.com/HBLADEH/velo-launcher/releases/latest) 获取最新版本（Windows 10 / 11 x64）。**大多数用户直接下载默认安装器即可：**

| 分发形式 | 文件 / 方式 | 渲染器 | 适用人群 |
| --- | --- | --- | --- |
| **默认安装器（推荐）** | `velo-rust-x64-installer.exe` | Software | 绝大多数 Windows 10 / 11 用户，稳定省内存 |
| **免安装便携版** | `velo-rust-x64-portable.zip` | Software | U 盘随身携带或不想写入系统目录的用户（解压到可写目录运行 `Velo.exe`） |
| **GPU 替代安装器** | `velo-rust-femtovg-x64-installer.exe` | FemtoVG / OpenGL | 希望尝试硬件加速渲染的进阶用户 |
| **Scoop 打包** | 仓库内置 [`packaging/scoop/`](packaging/scoop/) 清单 | Software（便携版） | 习惯使用 Scoop 管理软件的开发者 |

> **安装与校验提示**
> - 当前安装包**暂未进行代码签名**，首次运行 Windows SmartScreen 可能出现提醒，属开源未签名程序常见现象；发布页附带 `SHA256SUMS.txt`、依赖许可包和构建清单，可用 `Get-FileHash -Algorithm SHA256` 核对文件完整性。
> - 运行系统安装向导时请确认 Windows UAC。升级或切换渲染器前，请先从系统托盘完全退出 Velo。
> - 系统安装版数据保存在 `%LOCALAPPDATA%\Velo`；免安装版数据保存在程序旁的 `data` 目录，手动更新时请保留该目录。

<details>
<summary>从旧版（v0.10.0 及更早 Go 版本）迁移与卸载说明</summary>

首次初始化前，Velo 会在 `%LOCALAPPDATA%` 同级 `VeloRustMigrationBackups` 目录保留原始数据快照，备份失败时停止初始化；卸载会保留用户数据和原始 Go 回退档案。详见 [v0.10.0 安装与迁移说明](docs/releases/0.10.0.md)。

</details>

---

## 快速上手

1. 安装并启动 Velo，等待首次索引完成（后续启动优先读取本地缓存）。
2. 按 `Alt+Space` 呼出窗口，输入应用名、拼音或首字母（例如 `code`、`wx`）。
3. 方向键选择结果（或按住 `Ctrl` 按 `1–9`），按 `Enter` 启动；点星标固定到首页，长按卡片可拖动排序。
4. 按 `Ctrl+,` 打开设置，按需调整快捷键、主题、首页布局、搜索权重与索引目录，点击「保存设置」生效。

**常用快捷键：**

- **显示 / 隐藏**：`Alt+Space`（可在「设置 → 快捷键」重新录制）
- **选择结果**：`↑` / `↓`（首页与网格也支持 `←` / `→`），按住 `Ctrl` 配合主键盘 `1–9` 直达
- **启动选中项**：`Enter`（默认也支持 `Space`；如需输入 `visual studio` 等含空格查询，可在「设置 → 常规」关闭「按空格打开所选应用」）
- **清空 / 返回 / 隐藏**：`Esc`（按当前页面和输入状态逐级处理）
- **候选项菜单**：鼠标右键或 `Shift+F10`
- **切换 Everything 文件模式**：`Tab`（需先在「设置 → 搜索」启用）
- **打开设置**：`Ctrl+,` 或右上角齿轮按钮
- **完全退出**：系统托盘 Velo 图标 → 右键 → 退出（托盘菜单同时显示当前内存占用）

> 输入法合成期间，确认、空格、方向键和 `Esc` 优先交给输入法；Everything 文件模式下空格始终用于输入。全屏游戏/演示时可在设置中开启「全屏时禁止快捷键呼出」（托盘入口仍可用）。更多操作与常见问题见[用户指南](docs/user-guide.md)。

---

## 匿名使用统计

Velo 默认开启极简匿名活跃统计（包含从旧版升级的用户），仅用于了解版本分布、系统环境与大模块使用情况，帮助确定迭代优先级：

- **随时查看与关闭**　v0.14.1 请打开 **设置 → 关于 → 隐私**，v0.15.0 请打开 **设置 → 关于 → 体验改善**。点击「查看上报内容」可预览完整 JSON，关闭「匿名使用统计」并保存即可停用。也可在启动前设置环境变量 `DO_NOT_TRACK=1`（非空且不为 `0`）或 `VELO_NO_TELEMETRY=1`。关闭统计不影响 GitHub Releases 更新检查。
- **上报频次与内容**：正式版启动至少 60 秒后检查一次，按本机日期去重，每天最多向 `https://velo-telemetry.pjboy.org/v1/pulse` 成功发送一次 POST。内容仅含版本 `v`、系统 `os`（`win10|win11|other`）、渲染器 `renderer`（`software|femtovg|other`）、渠道 `dist`（`installer|portable|scoop|other`）、功能启用开关 `flags`（`everything`、`groups`、`workbench`）及 `period` 的四个 0/1 周期标记（`d`、`w`、`m`、`n`）。
- **隐私边界**：不生成任何设备或用户 ID，不含搜索词、应用列表或文件路径。详见[去重与隐私说明](docs/user-guide.md#匿名使用统计)。

---

## Velo 是怎么实现的？

先在后台把应用整理成目录，输入时直接从内存中查找，确认后交给 Windows 打开。**Slint 负责界面显示，Rust 组织业务与状态，Windows 平台层处理系统交互。**

<p align="center">
  <img src="docs/diagrams/velo-how-it-works.svg" alt="Velo 原生单进程流程图：Slint 界面经 Rust 界面适配查询内存搜索快照；有界后台任务处理索引、Windows 启动及原子存储，可选连接外部 Everything 实例" width="1100" />
</p>

### 各层职责

- **界面层**：[ui/](ui/) 定义页面、控件、主题与动效；[src/ui.rs](src/ui.rs)、[src/business.rs](src/business.rs) 等模块连接 Slint 模型与业务回调。
- **业务与数据层**：[src/core/](src/core/) 管理配置、搜索、历史、应用库、索引、启动组合、文件查询和更新；[service.rs](src/core/service.rs) 组织有界后台任务与状态快照。
- **Windows 平台层**：[src/platform/windows/](src/platform/windows/) 集中管理窗口、IME、热键、托盘、Shell、COM、图标及安装更新所需的系统调用。
- **程序入口**：[src/main.rs](src/main.rs) 解析启动参数、组装组件并运行事件循环；Slint 页面与静态资源在编译时嵌入二进制。

### 一次查询是如何跑起来的？

1. **建目录**：读取配置、应用索引、应用库与历史，在后台扫描应用来源；去重、过滤并预先归一化名称、关键词与拼音，发布内存快照。
2. **找应用**：输入回调进入 [search.rs](src/core/search.rs)，直接匹配内存快照并排序，把必要的显示行送回 Slint。输入时不扫描磁盘或提取图标；图标按可见范围懒加载并受缓存预算约束。
3. **启动并记录**：确认选中项后，后台任务通过 Windows Shell 发起启动。请求被接受后记录使用历史，后续排序据此调整；失败时保留原数据并提示。

扫描、Shell 元数据、图标提取和写盘均在后台处理，通过 generation 等机制拒绝过期任务覆盖新状态；JSON 持久化采用同目录临时文件写入 + flush + 原子替换。Everything 集成通过 Windows IPC 按需连接，关闭时不创建文件查询线程。流程图编辑说明见[图示说明](docs/diagrams/README.md)。

---

## 开发与构建

工程是仓库根目录下的单一 Cargo 应用。开发需要 **Windows x64、PowerShell 7.4+、Rust 1.99.1、MSVC 14.50.35717 和 Windows SDK 10.0.26100.0**；精确工具链由 `rust-toolchain.toml`、`windows-toolchain.json` 与 `Cargo.lock` 锁定，环境配置见[开发说明](docs/development.md)。

```powershell
git clone https://github.com/HBLADEH/velo-launcher.git
cd velo-launcher

# 编译并启动独立预览（默认 Ctrl+Alt+K 呼出，数据隔离在 .dev-data/）
./scripts/run-preview.ps1 -Build

# 两种渲染器的格式、clippy、测试、Release 构建与界面冒烟
./scripts/verify-rust.ps1 -Product -SmokeTest
```

两种渲染器分别输出到 `target/product-artifacts/`；测试使用独立实例、数据目录及独立热键，不会触碰正式数据。清理缓存使用 `./scripts/clean.ps1`；仅预览时使用的 `-SkipChecks` 不作为完整验证证据。

```text
src/                 Rust 入口、界面适配、业务与 Windows 平台层
ui/                  Slint 页面、组件、主题与静态资源
tests/               行为、数据、发现与页面回归测试
examples/            显式运行的原生验证与测量辅助程序
windows/             PE manifest、NSIS 安装器与安装事务
licenses/            第三方许可与来源记录
scripts/             构建、预览、测试、打包与测量入口
docs/                用户文档、工程说明、版本说明与验证证据
```

## 文档索引

- [用户指南](docs/user-guide.md)：自定义项目、文件搜索、启动组合、备份、更新与常见问题。
- [开发说明](docs/development.md)：环境准备、日常预览、验证、清理与打包。
- [Rust 工程说明](docs/rust-engineering.md)：模块职责、线程边界、实例隔离与兼容契约。
- [系统快捷入口](docs/system-shortcuts.md)：支持的系统快捷及 Windows 兼容性。
- [验证入口](docs/verification.md)：自动检查与人工验证范围。
- [完整文档索引](docs/README.md)：当前功能说明、发行记录和历史验收资料。

## 项目状态

Velo 专注于 Windows 本地应用搜索与场景启动，目前暂不提供插件市场或账号云同步。Software 为默认渲染器，FemtoVG 为 OpenGL 替代方案，两种路径分别构建与验证。

现有发行验收覆盖 Windows 11 / Intel UHD 630 宿主机与隔离的 Windows 10 测试虚拟机，其他实体硬件未逐一验证。不同渲染器在内存与帧节奏上存在取舍，实测条件与限制见[验证记录](docs/verification.md)和[基线索引](docs/baselines/README.md)，不承诺所有设备达到同一资源数值。

## 参与贡献

欢迎使用中文提交缺陷报告、功能建议、文档改进或 Pull Request，也接受英文反馈。开始前请阅读[贡献指南](CONTRIBUTING.md)。

提交问题请前往 [Issues](https://github.com/HBLADEH/velo-launcher/issues)，附 Windows 版本、Velo 版本、渲染器、复现步骤与预期/实际结果。分享日志或截图前请移除个人路径及敏感信息。

## 许可证与致谢

Velo 采用 [MIT License](LICENSE)，第三方依赖遵循各自条款。

界面使用 [Slint](https://slint.dev/)（Royalty-free 2.0）和 [Microsoft Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons)（MIT）。「设置 → 关于」保留 `AboutSlint` 与第三方许可入口，完整许可随安装包和许可包分发。静态图标来源见[资源说明](ui/assets/README.md)，完整依赖许可见 [licenses/](licenses/)。
