# OrbitStart 工作区深度拆解

2026-12-20 · [返回 Velo 场景启动设计](README.md) · [验收与试用计划](acceptance.md)

**最值得借鉴的一步，是让用户把已经在用的东西存成下次可以直接运行的任务。** OrbitStart 围绕「我要按什么顺序打开哪些资源、摆到哪里」组织产品。Velo 已经能回答另一个更常见于中途返回的问题，「现在还差什么，能不能只补那一项」。两个方向可以共享创建方式，运行规则各有取舍。

## 取证范围

查阅 [GitHub 发布页](https://github.com/xuxinxi14/OrbitStart/releases/tag/v0.9.2)、[仓库说明](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/README.md#工作区系统)、工作区界面、插件执行器、宿主桥接、Windows 原生层与测试。以下结论来自静态阅读，没有安装或执行第三方程序。未用界面文案推断运行成功率、耗时或内存。

有一个版本细节值得保留。发布页标为 v0.9.2，标签指向 [5daa358](https://github.com/xuxinxi14/OrbitStart/commit/5daa3580ff601a31da8ffe60104a77d8010a00d0)，标签内的 [Tauri 配置](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src-tauri/tauri.conf.json#L1-L6)仍写 0.8.9。调研时主线 [5cea025](https://github.com/xuxinxi14/OrbitStart/compare/v0.9.2...5cea025c21f19d436e8503ff6c2a443dea84a3d5) 更新了版本号。逐文件比较后，两个提交的工作区编辑器、图形布局、步骤类型、执行插件及两份专项测试一致。下文行号均按发布标签，未核验安装包与源码的对应关系。

## 1. 用户如何从零走到下一次使用

| 阶段 | OrbitStart 的具体实现 | Velo 的选择 |
|---|---|---|
| 已经整理好资源 | 在资源页多选，生成工作区和步骤，先写入，再带着编辑 ID 跳转。原条目 ID 和目标等信息一起复制。[创建路径](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/App.tsx#L2537-L2607) | 保留 Velo 跨查询勾选。未点击保存前只有草稿，取消不会留下一条空任务 |
| 已经打开应用 | 先扫描窗口，再建议新建步骤或更新旧步骤。编辑器中「自动关联当前窗口位置」的按钮要求至少已有一个步骤。[按钮条件](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/components/Workspaces/Workspaces.tsx#L1240-L1248) · [导入逻辑](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/components/Workspaces/Workspaces.tsx#L510-L639) | 允许从空组合直接找当前应用，优先解决想不起来安装名称的问题。只导入经确认的应用库引用 |
| 定义任务 | 区分资源引用、应用、网站、文件夹、文件、脚本、等待。步骤有顺序、参数、目录、开关、延迟、依赖、失败策略和可选布局。[数据类型](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/components/Workspaces/types.ts#L3-L59) | 当前版本只在原组合上增加可选的主应用。把每种成员能否检测、能否切回解释清楚，再扩资源类型 |
| 配置复杂任务 | 新建与编辑默认图形视图，也能切换卡片、列表。保存按数组顺序重新编号。列表里的前置项可多选。[视图](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/components/Workspaces/Workspaces.tsx#L337-L373) · [保存](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/components/Workspaces/Workspaces.tsx#L475-L505) · [前置条件](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/components/Workspaces/Workspaces.tsx#L1763-L1784) | 维持选择、命名两步。Velo 当前最多并发派发三项，界面中成员排列只表达展示顺序 |
| 再次运行 | 已启用工作区可以由命令、名称搜索、工作台首页和快捷键进入。首页最多显示前五项。快捷键事件走工作区命令。[命令与搜索](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/plugins/workspaces/main.ts#L488-L511) · [搜索提供器](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/plugins/workspaces/main.ts#L632-L653) · [首页](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/App.tsx#L4799-L4829) · [热键](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/App.tsx#L1943-L1965) | 搜索、首页、列表共享已有组合 ID。工作台侧键可作为后续入口，不能绕过启动器的提权确认或前台校验 |
| 出错和恢复 | 有进行中状态、取消控制和最近 100 条执行日志，记录步骤数、结果、错误及用时。中断后陈旧任务会标记已取消。[日志](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/plugins/workspaces/main.ts#L329-L362) · [恢复](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/plugins/workspaces/main.ts#L529-L583) | Velo 保留会话内最近 20 条，增加直接回到未完成项的路径。退出后丢弃现场数据，不重放动作 |

## 2. 四个容易从功能清单看错的地方

### 2.1 图上有两条分支，实际按什么顺序运行？

[图形布局](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/components/Workspaces/workspaceGraph.ts#L31-L50)取每个步骤的首个依赖作为父节点。执行插件则筛掉停用步骤，按顺序号排序，逐个检查所有前置项是否已经成功。前置未满足时跳过并记入失败，没有看到稍后返回该步骤再调度的分支。[执行顺序与依赖检查](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/plugins/workspaces/main.ts#L173-L250)

例如，「启动服务」同时依赖数据库和代理。图上的父节点只体现一项，真正执行时两项都要满足。若用户把服务拖到代理之前，执行器不能凭连线自动修正顺序。这个例子是按代码路径推演，未经实机复现。

**对 Velo 的启发**　先让并发启动的承诺足够清楚。将来若做「先开加速器，再开游戏」，需要显式区分「请求已发送」「进程出现」和「服务可用」。首版只考虑一种可验证的前置条件，避免把拖动排序解释为严格的执行顺序。

### 2.2 程序已经开着，防重复能否独立工作？

OrbitStart 的工作区执行器遇到已配置窗口布局、且未关闭防重复的步骤，会先尝试应用布局。成功时跳过启动，否则继续走资源或目标启动路径。新启动的步骤会在后台尝试恢复位置，最多约 10 秒，每隔约 500 毫秒尝试一次。[已有窗口分支](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/plugins/workspaces/main.ts#L254-L316) · [后台恢复](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/plugins/workspaces/main.ts#L97-L115)

原生层匹配可见窗口，有路径时按可执行路径，否则按进程名。指定标题时还要包含目标文本，找到首个匹配即停。布局操作会尝试恢复、激活、移动或最大化窗口。[匹配规则](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src-tauri/src/main.rs#L10272-L10333) · [应用布局](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src-tauri/src/main.rs#L10366-L10421)

| 例子 | 从上述路径能推断的风险 | Velo 应承诺的行为 |
|---|---|---|
| 已开语音应用，关闭窗口后仅在托盘 | 布局分支可能找不到窗口，后续是否多开还取决于应用 | 已确认相同程序在运行就跳过。切回时若未找到可用窗口，明确告知用户 |
| 编辑器标题由项目 A 变成项目 B | 保存的标题可能已过时。宽松匹配又可能选错窗口 | 执行时按应用判断。若开放多窗口选择，显示当前标题，用户选择后重新核对 |
| 双屏改成单屏 | 布局恢复承担坐标、屏幕、缩放和焦点变化 | 本版不主动移动已有窗口。用户选中的最小化窗口可恢复，保持已最大化状态 |
| 没有保存布局，但程序已在运行 | 这条布局防重分支不参与。不能据此断言一定会多开 | 进程判断始终独立于位置和窗口数量 |

**对 Velo 的启发**　运行一个组合只补缺。主动切回只处理已经存在的窗口。将来如支持排布，应单独提供「恢复布局」操作，避免每次补开都打乱用户摆好的窗口。

### 2.3 采集桌面，究竟应该保存什么？

OrbitStart 会过滤不可见窗口、部分系统窗口、子窗口、工具窗和过小窗口，收集路径、标题、矩形和最大化状态。编辑器可按进程名、标题和目标等信息建议绑定已有步骤。标签源码还能看到将捕获明细写入临时调试日志的路径。[枚举与采集](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src-tauri/src/main.rs#L10147-L10268) · [记录位置](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src-tauri/src/main.rs#L10335-L10362) · [关联选择](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/components/Workspaces/WorkspaceModals.tsx#L251-L326)

Velo 可以把采集成本进一步压低。用户点「正在使用」后，在内存中把窗口映射到应用库。多个窗口合成一行。同一程序有多个入口时要求用户指定。**保存结果只包含他勾选的成员引用和原有配置。** 不保存桌面窗口标题、坐标、截图、命令行或进程号。浏览器打开文档不代表用户希望下次自动打开同一份文档。

### 2.4 启动请求、运行成功和环境就绪相差几步？

OrbitStart 可以等待时间、进程、TCP 端口、路径和 URL，默认超时 30 秒。条件不同，实际验证的事情也不同。例如 TCP 能建立连接仍不足以说明用户已经登录。[等待界面](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/components/Workspaces/Workspaces.tsx#L1564-L1582) · [执行器](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/plugins/workspaces/main.ts#L59-L95) · [Windows 检查](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src-tauri/src/main.rs#L9886-L9954)

有两条值得借来做 Velo 设计反例的调用链。

* 布局恢复在后台进行，工作区已经可以记录启动步骤成功。原生层找到窗口后返回成功的分支没有逐项确认最终位置和前台状态。因此日志成功不能直接证明窗口已处于目标位置。[执行结果](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/plugins/workspaces/main.ts#L296-L362) · [原生返回值](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src-tauri/src/main.rs#L10381-L10421)
* 启动目标时，插件传入目标、参数和工作目录。检查的 Worker 接口只将前两项转发给宿主。宿主与原生层虽然接受工作目录，该调用链中仍存在参数丢失的风险。实际包行为待验证。[插件调用](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/plugins/workspaces/main.ts#L279-L288) · [Worker 转发](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/plugin/workerRuntime.ts#L253-L259) · [宿主接收](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/plugin/workerRuntime.ts#L723-L728) · [原生启动](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src-tauri/src/main.rs#L6128-L6137)

**对 Velo 的启发**　应以最后能证明的事实给用户反馈。桌面采集不能还原启动参数。补开不能宣称应用就绪。切回要通过最终前台状态确认。测试要观察实际启动标记、获得焦点的窗口和历史变化。

## 3. 真正值得借鉴的后台机制

OrbitStart 有多个触发窗口。工作区插件用一次运行的标识、持有者标识、互斥锁和存储心跳协调，心跳周期约 2 秒，租约 8 秒。写入前核对持有者，陈旧任务经复查标记取消。主界面另有 60 秒的停滞提示，两种时间用于不同问题。[运行互斥](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/plugins/workspaces/main.ts#L396-L479) · [心跳](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/plugins/workspaces/main.ts#L142-L204) · [界面反馈](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/src/App.tsx#L2390-L2423)

Velo 的组合与工作台运行于同一个程序，已有串行操作入口和完整结果快照。保留现有调度，给只读预览增加独立的选择标识即可。重点防止「旧窗口的迟到结果覆盖新查询」和「旧活动还能对新成员发号施令」。不必引入定时心跳、跨进程租约或持久任务恢复。

其[专项测试](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/tests/workspace-launch-harness.cjs#L170-L285)包含并发提交、跨界面取消、中断回收和旧任务失效，[编辑器测试](https://github.com/xuxinxi14/OrbitStart/blob/v0.9.2/tests/workspaces.spec.ts#L108-L178)覆盖保存、资源选择、视图切换和右键操作。Velo 应补一层实机验证，让同一应用出现两个窗口、切换虚拟桌面、快捷方式更换目标，再验证没有错误启动或错误切回。

## 4. 最后取舍

| 直接进入下一版 | 有条件加入 | 先观察用户再决定 |
|---|---|---|
| 从当前应用创建、保留原搜索入口、按需查看现场、主应用切回、失败后的直接处理 | 组合内部多窗口选择、工作台直达。两项可独立降级，详见[版本范围](README.md#release) | 混合资料、步骤串联、网页与端口等待、关系图、坐标复原、跨重启的执行日志 |

一篇[中文产品介绍](https://xiaozha.org/article/orbitstart/)把多软件开工与窗口布局作为典型场景。仓库 [Issue #2](https://github.com/xuxinxi14/OrbitStart/issues/2) 则反映了路径变化和便携迁移需求。两者适合帮助选择试验题目，不能推导需求规模。建议先验证「反复补开」是否比「一次搭起整张桌面」更能带来持续使用。
