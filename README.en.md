<p align="center">
  <img src="ui/assets/logo.png" alt="Velo logo" width="128" height="128" />
</p>

<h1 align="center">Velo</h1>
<p align="center"><strong>Fast. Light. Ready.</strong><br />Press a shortcut. Find your app. Launch.</p>
<p align="center"><a href="README.md">简体中文</a> · <strong>English</strong></p>
<p align="center">
  <a href="https://github.com/HBLADEH/velo-launcher/actions/workflows/ci.yml?query=branch%3Amain"><img src="https://github.com/HBLADEH/velo-launcher/actions/workflows/ci.yml/badge.svg?branch=main" alt="Rust Windows CI status" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT License" /></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078D4" alt="Windows 10 / 11" />
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Slint-dea584" alt="Rust + Slint" />
</p>
<p align="center">
  <a href="https://github.com/HBLADEH/velo-launcher/releases/latest">Download</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#how-velo-works">How it works</a> ·
  <a href="docs/user-guide.md">User guide (中文)</a> ·
  <a href="CONTRIBUTING.md">Contribute</a> ·
  <a href="https://github.com/HBLADEH/velo-launcher/issues">Report an issue</a>
</p>

Velo is a Simplified Chinese app launcher for **Windows 10 / 11 x64**. Press `Alt+Space`, type an app name, pinyin, initials or an alias, then press `Enter`.

If you open Word, Excel and Notepad together every morning, save them as a launch group. Search for the group by name to open all three. Run it again and Velo skips apps that are already running.

Built with **Rust + Slint**, Velo runs its native interface and app logic in one process. Search works locally without an account. Settings, the index and usage history stay on your computer. [Anonymous usage statistics](#anonymous-usage-statistics) are on by default and can be disabled.

> **[v0.14.1](docs/releases/0.14.1.md)** adds a launch list and recent group activity, shows memory usage in the tray menu and fixes an interruption in update progress when the launcher exits. Installers are currently unsigned.

### [v0.15.0 development preview](docs/releases/0.15.0.md) (unreleased)

- Open apps, project folders and documentation pages together in a [launch group](docs/user-guide.md#混合与嵌套组合). You can include other groups. Running a group again skips running apps and reopens folders and web pages.
- In the [app search box](docs/user-guide.md#网址目录与算式), enter a full web address or a local folder path and press `Enter` to open it. Type `=(1280+320)*0.8` and press `Enter` to copy `1280`.
- Bind a group to a [Workspace](docs/user-guide.md#工作台测试版) slot or gesture direction. Optionally [double-tap Ctrl or Alt](docs/user-guide.md#录制全局快捷键) to show Velo.

[Back up your settings](docs/user-guide.md#备份与恢复配置) before trying this build. Saving a mixed group upgrades the group file format. Restore the old file if you return to v0.14.1.

## Screenshots

Captured on Windows with the **v0.14.1 Software portable edition** and isolated demo data. Select an image in the table for the original. [Capture notes](docs/images/README.md)

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/v0.14.1/home-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/images/v0.14.1/home-light.png" />
    <img src="docs/images/v0.14.1/home-light.png" alt="Velo Home with pinned apps and a launch group, frequent items and Windows shortcuts" width="840" />
  </picture>
</p>
<p align="center"><em>Open pinned apps, launch groups, frequent items and Windows shortcuts from Home.</em><br /><a href="docs/images/v0.14.1/home-light.png">View light theme</a> · <a href="docs/images/v0.14.1/home-dark.png">View dark theme</a></p>

<table>
  <tr><th width="50%">Launch groups</th><th width="50%">Appearance settings</th></tr>
  <tr>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/launch-groups.png"><img src="docs/images/v0.14.1/launch-groups.png" alt="Launch list with Word, Excel and Notepad in the first group" width="420" /></a><br />Expand a card to see its apps. Launch opens only the ones still needed.</td>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/appearance.png"><img src="docs/images/v0.14.1/appearance.png" alt="Windows Blue appearance preview with light theme and list layout selected" width="420" /></a><br />Choose a theme and layout, or reduce Home to a search box.</td>
  </tr>
  <tr><th width="50%">List search</th><th width="50%">Everything file search</th></tr>
  <tr>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/search-list.png"><img src="docs/images/v0.14.1/search-list.png" alt="List results for public demo apps, with names, paths and selection" width="420" /></a><br />Names, paths and icons, with arrow-key selection and Enter to launch.</td>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/everything-search.png"><img src="docs/images/v0.14.1/everything-search.png" alt="One folder and four files matching a meeting notes query" width="420" /></a><br />Press Tab to search files and folders, then open, reveal or copy paths.</td>
  </tr>
  <tr><th width="50%">Grid search</th><th width="50%">Context menu</th></tr>
  <tr>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/search-grid.png"><img src="docs/images/v0.14.1/search-grid.png" alt="Eight apps in a dark grid" width="420" /></a><br />Icons and names in a grid with four-way arrow-key selection.</td>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/context-menu.png"><img src="docs/images/v0.14.1/context-menu.png" alt="7-Zip menu with group and alias actions" width="226" /></a><br />Right-click or press Shift+F10 to assign an alias or start a group.</td>
  </tr>
  <tr><th width="50%">Workspace (experimental)</th><th width="50%">Gesture pad (experimental)</th></tr>
  <tr>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/workspace-panel.png"><img src="docs/images/v0.14.1/workspace-panel.png" alt="Workspace with global actions above and app-specific actions below" width="320" /></a><br />Tap the mouse side button to open the two-section panel.</td>
    <td align="center" valign="top"><a href="docs/images/v0.14.1/workspace-gesture.png"><img src="docs/images/v0.14.1/workspace-gesture.png" alt="Gesture pad with the launcher highlighted at the top and a release-to-run message in the center" width="278" /></a><br />Hold the side button, move toward a bound direction and release to run.</td>
  </tr>
</table>

See the [screenshot directory](docs/images/README.md) for more captures and promotional video stills.

## Features

- **Application search**: Chinese, English, pinyin, initials, keywords, fuzzy matching and single-character typo tolerance. Ranking considers launch frequency, recent use and query history.
- **[Search and window switching](docs/user-guide.md#候选项排列与右键菜单)** support app aliases and numbered results. Hold `Ctrl` and use the top-row keys `1` to `9` to open a result. System shortcuts are only selected and still require `Enter` to confirm. Enable window switching in Settings → General to return to an app with a single identifiable window.
- **[Launch groups](docs/user-guide.md#启动组合)** let you select apps across multiple searches. Choose 「建组合」 below the results, select the apps, then name and save the group. Recent activity keeps the last 20 group launches and retries until Velo exits. Retry individual unfinished items from the latest entry.
- **[Everything file search](docs/user-guide.md#everything-文件搜索)** supports names, paths and Everything syntax. Open a result, reveal it in Explorer or copy its full path. Run the default Everything instance and enable the integration in Settings → Search. It is off by default.
- **[Workspace and gestures](docs/user-guide.md#工作台测试版)** let you assign text, shortcuts and files to individual apps. Use a mouse side button or open the panel with a hotkey. This beta feature is off by default.
- **Automatic indexing**: discovers Start menu, desktop, Windows Apps, Program Files and custom-directory apps; merges duplicates and optionally filters uninstall, help and update utilities.
- **Custom items**: drag, select, or paste paths to add folders, `.exe`, `.lnk`, and `.url` files. Search for them by name or pin them to Home. Steam game shortcuts on the desktop or in the Start menu appear after an index refresh.
- **Appearance and preferences**: [custom Home layout](docs/user-guide.md#自定义首页布局), light, dark or system theme, list or grid layout, login startup, result limits, ranking weights and index refresh settings. The window has a thin outline that follows the theme and uses native rounded corners on Windows 11.
- **Window and session**: the launcher reopens on the display under the pointer by default. You can turn this off in General settings. Drag the logo, title or empty header area to move the window. Hiding preserves the current page, search, unsaved settings and update progress.
- **Local data and backups**: background index refresh, visible-range icon loading with a cache budget, and [backups of settings, workspace layouts, custom entries, pins and launch groups](docs/user-guide.md#备份与恢复配置).
- **Updates** check GitHub Releases, verify the download against its SHA-256 checksum and back up your settings. The installed version preserves your settings and shows [update progress](docs/user-guide.md#更新-velo) through preparation, installation and restart.

## Download and install

Get Velo for Windows 10/11 x64 from the [latest release](https://github.com/HBLADEH/velo-launcher/releases/latest).

- **Default**: `velo-rust-x64-installer.exe`, using the Software renderer.
- **Alternative**: `velo-rust-femtovg-x64-installer.exe`, using FemtoVG / OpenGL.
- **Portable**: `velo-rust-x64-portable.zip`, using the Software renderer. Extract all files to a writable folder and double-click `Velo.exe`.

Approve Windows UAC when running the system installer. Exit Velo from its tray before upgrading or switching renderers. The portable edition keeps its data in the `data` folder beside the executable. Keep that folder when updating manually.

Releases include `SHA256SUMS.txt`, a dependency license archive and a build manifest. Use `Get-FileHash -Algorithm SHA256` to verify the download.

The system installation stores data in `%LOCALAPPDATA%\Velo`. Velo saves a snapshot under the sibling `VeloRustMigrationBackups` directory before opening the original data. Uninstall preserves user data and the original Go recovery archive. [v0.10.0 migration instructions](docs/releases/0.10.0.md)

## Quick start

1. Install and start Velo. Wait for the first index; subsequent starts use the cache first.
2. Press `Alt+Space` and type an app name such as `code`, Chinese text, pinyin or initials.
3. Select a result with the arrow keys and press `Enter`. Use the star button to pin an app to home.
4. Press `Ctrl+,` to open settings, adjust the hotkey, theme, search preferences or index directories, then save.

Drag cards in the Pinned section on home to reorder them. To keep Velo visible when switching to another window, enable 「失去焦点时保留启动器」 in Settings → General and save.

Right-click an item in Frequently Used and choose 「移出常用」 to remove it from those recommendations. Find the user QQ group, website, GitHub and feedback links under Settings → About → Contact.

To add a folder, open “自定义项目” (Custom items) from home, drag the folder into the panel, and import it. Star it for quick access from home. See [Custom items](docs/user-guide.md#自定义项目).

If a custom item cannot be found, Velo offers to remove its library entry and any associated pin. If an item was pinned directly, Velo offers to unpin it.

Common controls:

- **Show / hide**: `Alt+Space`, configurable in Settings / Hotkeys.
- **Select**: `↑` / `↓`; home and grid views also support `←` / `→`.
- **Launch**: `Enter`; `Space` is also enabled by default.
- **Clear / return / hide**: `Esc`, according to the current page and input state.
- **Result menu**: right-click or `Shift+F10`.
- **Settings**: `Ctrl+,` or the gear button. Backups are under Settings / Backup; updates are under Settings / About.
- **Exit completely**: right-click the Velo tray icon and choose Exit.

For queries containing spaces, such as `visual studio`, disable space-to-launch in Settings / General. During IME composition, confirmation, spaces, arrows and `Esc` go to the input method first. Space always types a space in Everything file mode.

An optional setting suppresses the hotkey while another app is fullscreen; tray access remains available. See the [Chinese user guide](docs/user-guide.md) for more operations, storage details and troubleshooting.

## Anonymous usage statistics

**Enabled by default, including on upgrades.** In v0.14.1, open **Settings → About → Privacy** (设置 → 关于 → 隐私). In the v0.15.0 preview, use **设置 → 关于 → 体验改善**. Select **查看上报内容** to preview the JSON. Turn off **匿名使用统计** and save settings, or set `DO_NOT_TRACK=1` (any nonempty value except `0` works) or `VELO_NO_TELEMETRY=1` before launch. GitHub Releases update checks are independent.

The production app first checks after at least 60 seconds. In v0.15.0 it also checks the local date about once a minute so a new day can be counted without restarting. Each data directory records at most one successful POST per local day to `https://velo-telemetry.pjboy.org/v1/pulse`. The only fields are version `v`, `os` (`win10|win11|other`), `renderer` (`software|femtovg|other`), `dist` (`installer|portable|scoop|other`), enabled `flags` (`everything`, `groups`, `workbench`), and four 0/1 values in `period` (`d` day, `w` ISO week, `m` month, `n` first report). Velo generates no telemetry ID and sends no queries, app lists or paths. [Privacy and local deduplication (Chinese)](docs/user-guide.md#匿名使用统计)

## How Velo works

Velo builds an application catalog in the background, searches it in memory as you type, and asks Windows to open the selected result. **Slint handles the interface, Rust coordinates the application, and the Windows platform layer handles system integration.**

<p align="center">
  <img src="docs/diagrams/velo-how-it-works.en.svg" alt="Velo native single-process flow: Slint calls Rust UI adapters to search an in-memory snapshot; bounded workers handle indexing, Windows launches and atomic storage, with optional IPC to an external Everything instance" width="1100" />
</p>

### Responsibilities

- **Interface**: [ui/](ui/) defines pages, components, themes and motion. [src/ui.rs](src/ui.rs), [src/business.rs](src/business.rs) and related adapters connect Slint models and callbacks to application state.
- **Application and data**: [src/core/](src/core/) handles configuration, search, history, app libraries, indexing, launch groups, file queries and updates. [service.rs](src/core/service.rs) coordinates bounded workers and snapshots.
- **Windows integration**: [src/platform/windows/](src/platform/windows/) owns window, IME, hotkey, tray, Shell, COM, icon and installation/update system calls.
- **Entry point**: [src/main.rs](src/main.rs) parses arguments, assembles components and starts the event loop. Slint pages and fixed resources are embedded at build time.

### One search, from startup to launch

1. **Build the catalog**: read configuration, cached apps, library and history; scan app sources in the background, merge and filter entries, pre-normalize names, keywords and pinyin, then publish an in-memory snapshot.
2. **Find an app**: the search callback queries [search.rs](src/core/search.rs) and sends the required display rows back to Slint. Typing does not scan disk or extract icons. Visible icons are requested separately under a cache budget.
3. **Launch and record**: a background task asks Windows Shell to open the selected item. Accepted requests are recorded in history for future rankings and frequent apps; failures preserve existing data and display a notice.

Scanning, Shell metadata, icon extraction and writes run in the background. Results return through the Slint event loop; generation checks and similar guards reject stale work. JSON writes use a same-directory temporary file, flush and atomic replacement, publishing new state after success.

Everything is an optional external search service connected on demand through Windows IPC. Disabling integration leaves no file-query worker. File results have their own model and are not saved into the app library or app usage history. See the [diagram notes](docs/diagrams/README.md) for editing and regeneration.

## Development and builds

The repository root contains a single Cargo application. Development requires **Windows x64, PowerShell 7.4+, Rust 1.99.1, MSVC 14.50.35717 and Windows SDK 10.0.26100.0**. Exact versions are locked by `rust-toolchain.toml`, `windows-toolchain.json` and `Cargo.lock`; follow the [development guide (Chinese)](docs/development.md).

```powershell
git clone https://github.com/HBLADEH/velo-launcher.git
cd velo-launcher

# Build and start an isolated preview; open it with Ctrl+Alt+K
./scripts/run-preview.ps1 -Build

# Formatting, clippy, tests, Release builds and UI smoke tests for both renderers
./scripts/verify-rust.ps1 -Product -SmokeTest
```

Product builds go into `target/product-artifacts/`; preview data lives in `.dev-data/`. Use independent instance IDs, data directories and hotkeys where needed; never test against installed product data. Run `./scripts/clean.ps1` to clear build caches. Preview builds using `-SkipChecks` do not count as complete validation.

```text
src/                 Rust entry point, UI adapters, core and Windows platform layer
ui/                  Slint pages, components, themes and fixed assets
tests/               Behavior, data, discovery and page regression tests
examples/            Explicit native validation and measurement helpers
windows/             PE manifest, NSIS installers and installation transactions
licenses/            Third-party terms and provenance
scripts/             Build, preview, test, package and measurement entry points
docs/                User/developer guides, releases and validation evidence
```

## Documentation

The following guides are primarily in Chinese:

- [User guide](docs/user-guide.md): custom apps, file search, launch groups, backups, updates and troubleshooting.
- [Development guide](docs/development.md): prerequisites, preview, validation, cleanup and packaging.
- [Rust engineering](docs/rust-engineering.md): modules, thread boundaries, instance isolation and compatibility contracts.
- [Windows shortcuts](docs/system-shortcuts.md): available entries and Windows compatibility.
- [Validation](docs/verification.md): automated checks and manual-test scope.
- [Documentation index](docs/README.md): current feature notes, releases and historical acceptance records.

## Project status

Velo focuses on local Windows application search and launching. Plugins and cloud synchronization are not provided. Software is the default renderer; FemtoVG is an OpenGL alternative. Both are built and validated separately.

Existing release acceptance covers a Windows 11 / Intel UHD 630 host and an isolated Windows 10 guest. Other unavailable physical hardware was not tested. Renderer memory and animation cadence involve tradeoffs; conditions and limits are recorded in [validation notes](docs/verification.md) and the [baseline index](docs/baselines/README.md). No universal resource budget is promised.

## Contributing

Chinese and English bug reports, feature requests, documentation improvements and pull requests are welcome. Read the [contribution guidelines](CONTRIBUTING.md) first.

Open an [issue](https://github.com/HBLADEH/velo-launcher/issues) with the Windows version, Velo version, renderer, reproduction steps and expected/actual behavior. Remove personal paths and other sensitive information from logs and captures.

## License and acknowledgements

Velo uses the [MIT License](LICENSE). Dependencies retain their own terms.

The interface uses [Slint](https://slint.dev/) under Royalty-free 2.0 and [Microsoft Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons) under MIT. Settings / About provides the actual `AboutSlint` and third-party notices; full license texts ship in the installer and license archive. See [asset provenance](ui/assets/README.md) and [licenses/](licenses/).
