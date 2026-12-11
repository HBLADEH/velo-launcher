# Issue #29 右键菜单验收

2026-12-10 在 Windows 11 x64 build 26340 上，用独立 Velo 实例、数据目录和演示数据验证。记录覆盖以 `cba553008085` 为基底的本地开发构建，单项结果按各自可执行文件识别。 [Issue #29](https://github.com/HBLADEH/velo-launcher/issues/29)

## 外观与输入

应用、Everything 文件、自定义项目导入及托盘共用同一 Slint 菜单组件，沿用 Windows 蓝和炭灰主题、Segoe UI、Fluent 图标、12 DIP 圆角、细描边和分组。Software 使用不透明圆角窗口区域，阴影交由 Windows，本机截图仅见圆角与描边。FemtoVG 使用透明边缘和 Slint 阴影，以下专项构建在开启 Windows 动画时用 100 ms 淡入并移动 3 DIP。 [菜单组件](../../../ui/context-menu.slint) · [Windows 窗口适配](../../../src/platform/windows/context_menu.rs)

`Shift+F10` 的单元用例覆盖应用与文件模式、重复键和合成状态。定位用例覆盖负坐标工作区右下角翻转及顶置任务栏下方展开。 [快捷键](../../../src/input.rs) · [菜单定位](../../../src/platform/windows/context_menu.rs)

## 本机专项

- **Software 浅色开发构建**　应用菜单支持右键和 `Shift+F10`，方向键跳过灰显操作，`Esc` 后恢复搜索词，固定操作写入隔离库。自定义导入菜单关闭后，焦点回到导入入口。一次基于截图的整行像素比较失败，使用同一构建复跑通过。可执行文件 SHA-256 为 `315DF21F9044C21DA23AC02478B42A92191819BCED4B40C0B8E100C7CCA5D860`。
- **FemtoVG 深色开发构建**　通过同样的应用及导入专项。独立 Everything 实例通过真实 Query2 IPC 返回合成文件和文件夹，走查文件菜单和文件夹固定，确认固定记录写入隔离库。可执行文件 SHA-256 为 `5BA974FC66CE5B58284136FC146388BDABA83E3A88776DDBEBA63DD0BFE6DBF9`。
- **FemtoVG Release 托盘专项**　启动器隐藏时从托盘打开菜单，选择「设置…」唤起设置，再从托盘选择「退出」，确认隔离进程退出。主屏缩放 100%，分辨率 1920 × 1080。可执行文件 SHA-256 为 `8F4C49C67E80FC972BA9F21FBBB257E995E48DE8CCF1CBA0A2DF4F5D5391A843`。

原始专项回执和截图保存在本机 `target/issue29/`。锁定工具链下的 `./scripts/verify-rust.ps1 -SmokeTest` 通过，涵盖两种渲染器的 Clippy、测试、Release 构建及桌面冒烟。Software Release 可执行文件 SHA-256 为 `7210B6FD0013A5A1F4E01F1C5E473998C320821FBE5012BDA0D411819BB8FA4D`。实际 IME 合成、混合 DPI 跨屏及 Windows 10 菜单表现仍待复验。 [跨机器复验清单](../../rust-slint-dual-monitor-testing.md)

## 2026-12-11 动效调整

FemtoVG 菜单改为 60 ms 淡入并移动 2 DIP，沿用应用的快速减速曲线。关闭 Windows 动画时直接显示。 [动效实现](../../../ui/context-menu.slint#L81)

Windows 11 本机开启动画，用 FemtoVG 开发构建复验右键、`Shift+F10`、`Esc` 后的焦点恢复、固定和导入菜单交互。首轮因启动器失去前台中断，复跑通过。截图与回执位于 `target/issue29/femtovg-motion-012815/`，可执行文件 SHA-256 为 `DB6B78D5A85596CA57736CE8657BD7939119B4A1E61B32600313C8D79C2F4DA9`。

本次 `./scripts/verify-rust.ps1 -SmokeTest` 通过，覆盖两种渲染器的 Clippy、测试、Release 构建及桌面冒烟。Release 可执行文件的 SHA-256 如下。

- FemtoVG `78D7E5D954946AADBFFF4EFE405D55DE224EBF1505438173273D73CB0DDD2207`
- Software `2C579DB95355EC12A2AE42A2C90378B629252239A7BC3BAE9D48F724E8FEBD1F`

项目首页的深色应用菜单图采自上述 FemtoVG Release，Windows 11，100% 缩放。画面使用合成应用，裁去菜单外侧的阴影边距。采图后的导入菜单焦点像素断言失败，同一 Release 构建复跑通过右键、键盘、固定和导入菜单专项，回执保存在 `target/issue29/push-femtovg-recheck-015955/`。 [实机截图](../../images/context-menu-slint.png)

## 2026-12-12 菜单高亮

深色菜单普通操作使用更亮的灰色底来显示悬停、按下和键盘选中。「退出」与「清空预览…」在悬停、按下和键盘选中时使用红色文字和图标。键盘选中另有红色描边，禁用的「清空预览…」保持灰显。 [菜单组件](../../../ui/context-menu.slint)

Windows 11 本机使用隔离实例，验证了浅色和深色托盘菜单的普通项与「退出」的悬停底色、键盘选中底色和退出项的焦点描边。两种渲染器均通过像素检查，并由键盘执行「退出」结束测试实例。FemtoVG Release 还验证了导入菜单的「清空预览…」在有预览项目时以红色高亮、空列表时跳过该禁用项。截图与回执位于 `target/issue29/tray-colors-femtovg-release/`、`target/issue29/tray-colors-software-debug/` 和 `target/issue29/import-colors-femtovg-release-v2/`。

- FemtoVG Release SHA-256 `1E782F6EC9B44B19BBCCBC195C15A05C6F98320BB5AB802097208115702F88E4`
- Software 开发构建 SHA-256 `E0EC7CF5FBF38DC4D6AD56D00CBE9062BF30A34DC4109F1683584EE6E6289872`

两种渲染器均通过 `./scripts/verify-rust.ps1 -SmokeTest`。Software Release SHA-256 为 `975D7CB6746B0CE5C5826A7090CAE30F1DCF13FA0039B564A2208114B1077E33`。
