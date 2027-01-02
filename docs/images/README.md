# Velo 界面截图

[项目首页](../../README.md) · [用户指南](../user-guide.md) · [v0.14.1 版本说明](../releases/0.14.1.md) · [v0.14.1 采集清单与校验值](v0.14.1/capture-manifest.json)

## 工作台开发版

2027-01-02 的 Windows 11 Software 隔离实例，100% 缩放。[面板编辑](workspace-edit.png)使用测试动作。[浏览器圆盘](workspace-wheel.png)与[独立配置窗](workspace-config.png)使用独立 Chrome 配置，配置窗裁去外侧背景。详见[测试记录](../baselines/2027-01-02-workspace/README.md)。

## v0.14.1 Software

这 10 张图采自 GitHub Releases 发布的 Windows x64 免安装版。采集前已核对 ZIP 的 SHA-256。使用 Windows 11（26340）、100% 缩放、独立实例、独立热键和演示数据目录。保留窗口位图原始像素，不含鼠标指针和操作光晕。

| 场景 | 原图 | 演示内容 |
| --- | --- | --- |
| 首页 | [浅色](v0.14.1/home-light.png) · [深色](v0.14.1/home-dark.png) | 固定了 7 个应用和「专注工作」组合，常用项目使用示例记录。 |
| 搜索 | [列表](v0.14.1/search-list.png) · [网格](v0.14.1/search-grid.png) · [应用菜单](v0.14.1/context-menu.png) | 搜索关键词「演示」，在 8 个结果中选中 7-Zip，按 `Shift+F10` 打开菜单。 |
| 启动组合 | [启动列表](v0.14.1/launch-groups.png) | 「专注工作」包含 Word、Excel 和记事本。 |
| 文件搜索 | [会议纪要](v0.14.1/everything-search.png) | Everything 1.4.1.1015 的独立客户端仅索引 `D:\VeloDemo` 下的示例文件和文件夹。 |
| 外观 | [外观设置](v0.14.1/appearance.png) | 首页布局入口、浅色主题和列表排列。 |
| 工作台 | [短按工作台](v0.14.1/workspace-panel.png) · [长按快捷盘](v0.14.1/workspace-gesture.png) | 使用[桌面验证脚本](../../scripts/test-workspace-preview.ps1)的测试编辑器和模拟侧键，向上划选启动器。 |

Everything 集成和工作台默认关闭。下面的旧截图、官网 WebP 和宣传片素材保留原始版本及采集记录。

## v0.13.0 Software

[项目首页](../../README.md) · [用户指南](../user-guide.md) · [宣传片素材](video-v0.13/README.md) · [采集清单与校验值](capture-manifest.json)

2026-11-26（北京时间）采集了 20 张 Windows 实机截图。使用 v0.13.0 标签源码的本机 Software 正式产品构建，Slint 1.18.1、winit。系统为 Windows 11 x64 26340，桌面 1920 × 1080，缩放 100%。 [版本说明](../releases/0.13.0.md)

### 启动器与工作台

- 首页展示固定项目、常用项目和系统快捷。「专注工作」组合已固定。 [浅色首页](home-light.png) · [深色首页](home-dark.png)
- 搜索「演示」查看同一组 6 个应用的名称、图标和列表路径。 [列表](search-list.png) · [六列网格](search-grid.png) · [7-Zip 原生菜单](context-menu.png)
- 搜索「会议纪要」返回 5 个示例文件与文件夹，截图选中了文本纪要。 [文件搜索](everything-search.png) · [Everything 设置](everything-settings.png)
- 「专注工作」组合配置了记事本、计算器和字符映射表。 [启动组合编辑器](launch-groups.png)
- 短按侧键打开上方全局动作和下方应用动作。长按划向上方后，快捷盘提示「松开执行」。 [工作台](workspace-panel.png) · [快捷盘](workspace-gesture.png)
- 设置和自定义项目页面。 [外观](appearance.png) · [自定义项目](custom-apps.png) · [配置备份](config-backup.png) · [关于](about.png)

### 官网用图

独立官网的主题切换使用 `/assets/home-light.webp` 和 `/assets/home-dark.webp`。对应文件是 640 × 660 的无损 WebP，解码像素与上面的 PNG 一致。 [浅色 WebP](site/home-light.webp) · [深色 WebP](site/home-dark.webp)

### 采集环境

Velo 使用独立实例、数据目录与热键。固定项、组合和使用记录使用演示数据，应用名称与图标来自本机真实应用。Everything 使用独立的 1.4.1.1015 客户端配置，只索引 `D:\VeloDemo` 的公开样例。Everything 和工作台默认关闭。

启动器以原始窗口位图采集。原生菜单和记事本按窗口可见边界截取，工作台与快捷盘使用桌面验证脚本的合成侧键和隔离编辑器。截图保留原比例，鼠标指针与操作光晕在画面外。清单记录尺寸、采集时间、来源、构建提交与 SHA-256。 [采集清单](capture-manifest.json)

旧版 Go/Wails 图片随历史源码保存。 [v0.9.11 截图](https://github.com/HBLADEH/velo-launcher/tree/v0.9.11/docs/images) · [Rust 验收基线](../baselines/README.md)
