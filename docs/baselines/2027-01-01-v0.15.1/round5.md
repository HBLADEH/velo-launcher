# WL08 第五轮 · 真实 UAC 与物理混合 DPI

2027-01-01 至 01-02 · [第四轮](round4.md) · [验收矩阵](../2026-12-30-v0.15.1/README.md)

在 4f7dd2f 的未提交工作树上验证，验收目标 0.15.1，程序仍标为 0.15.0。Windows 11 x64 26340，主副屏均为 1920 × 1080。主屏原点 (0, 0)，96 DPI，工作区高 1032 px。副屏原点 (1920, 42)，120 和 144 DPI 时工作区分别高 1020 和 1008 px。

## 构建与复现

运行 `./scripts/verify-rust.ps1 -Product -SmokeTest`，格式、Clippy、测试、双 Release 和冒烟均通过。每种渲染器库测试 243 通过、9 默认跳过。另调度下述桌面专项。用 Read-VeloVerifiedBuild 核对两份 Product 回执。下表为 SHA-256。

| 渲染器 | Product | 对应特性的库测试程序 |
| --- | --- | --- |
| Software | `03BA88363EEBDFF21826BA7EB5581E4E7FCF65D6FF5DA3F8F1B1DC9728B913BA` | `D976835F26E2113DA1F28ECE208E249C6AC4B5CFD9D156D5E8379951C2E3705E` |
| FemtoVG | `45A5095FB24F0E0F2DC69C4D2581F5999873C0A96D2729AF98120F7B18D457A6` | `E5F651FD8FF64E1ECE9802ABE2EFAA6362BAF07C58F9262F696C39D95C2A5E22` |

第四轮两份 Product 在 150% 下均未点到关于页的复制按钮。修正页面探针以滚动到固定页脚上方再点击，用回调验证内容。截图队列满时保留一帧，下一次计时器重试，保留原超时和断言。随后暴露出布局编辑器的实际裁切问题。在 538 逻辑像素高的窗口中，预览内部高度不足。现按首行内容设置最小高度，由外层设置页滚动。[Software 副屏截图](round5-150.png)中可见图标，完整首行需下滚。

逐次把指针置于副屏，分别运行 test-business-ui.ps1 和 test-pages-ui.ps1。两种渲染器在两档缩放的业务、页面、重启共 12 个结果均通过，逐份确认 window_layout 为 120 或 144 DPI。125% 首次业务测试两份均在失焦隐藏后失败于 picking_cancel_restores_origin，最小化系统设置后原样复跑通过。独立输入冒烟两份均通过，初始 scale=1，不计作副屏输入或真实 IME 验收。

## 物理跨屏

两份库测试程序分别运行 `wl04_isolated_edges_order_and_show_state --ignored --nocapture --test-threads=1`。每种渲染器在 100% + 125%、100% + 150% 各往返 10 轮。[80 次跨屏定位](round5-cross.csv)两窗全部恢复，边缘误差和接缝均为 0 px。8 次最大化检查的目标、保存和还原框均一致。使用受控窗口，未复测 VS Code 或浏览器。结束后核对双屏均回到 96 DPI，工作区高 1032 px。

## 真实 UAC

在完整验证编译期间使用 wl05_layout_session.exe，SHA-256 为 `ADCCF76AAF1EF5044A52BDDFDAE9AB4DFF500A62E6874A203B44339411939B3D`。由人在 Windows 安全桌面选择。--uac-cycle 分别授权启动、检测运行、只读捕获、仅恢复，交替顺序通过。两个高权限窗口完整性 0x3000，普通窗口 0x2000，三窗均恢复。--uac-cancel 授权后派发再取消，进程退出。--uac 一次授权通过，重试明确拒绝后仅普通成员恢复，高权限两项取消，runas 一次。较早一次取消无法区分超时和主动拒绝，未用作拒绝证据。未复测父进程异常退出。

## Windows 10 LTSC 复验

2027-01-02 在原离线客机中完成。[串口回执](round5-win10.md)中的两份 Product 和库测试程序均与上表 SHA-256 一致。系统为 Windows 10 Enterprise LTSC Evaluation 19044.1288，普通权限交互会话，VMware SVGA 3D，单屏 96 DPI。首次启动被 VMware Tools 重启打断，不计入通过结果。

首轮 1024 × 768。两种渲染器的输入、业务和页面程序都输出了成功标记，但六个脚本检查均读到空退出码，不能据此认定重启通过。宿主机用 Windows PowerShell 5.1 重定向标准错误，启动一个以 7 退出的进程，未保留句柄时读到空值，启动后读取 Handle 再等待能取得 7。修正脚本并在新目录复跑，保留非零退出码、退出日志和业务断言。两次均使用相同的 Velo 程序。

复验 1024 × 767，工作区 1024 × 727。每份 Product 先执行输入冒烟，再运行 test-business-ui.ps1、test-pages-ui.ps1，包括页面重启。两种渲染器均通过，FemtoVG 确认 OpenGL 帧。每份对应特性的库测试程序串行执行 wl08_cold、wl03_isolated、wl04_isolated，使用 `--ignored --nocapture --test-threads=1`。每份 1 + 1 + 4 项均通过。

| 受控窗口检查 | 复验结果 |
| --- | --- |
| 初始最大化、冷采集、跨进程还原 | 共 6 次，原始、保存、更新、还原框均为 (207, 160, 626, 413)，四边误差 0 px |
| 左右分屏、前景顺序、显示状态 | 20 轮，两侧各宽 512 px，边界相接。最大化后还原误差 0 px |
| 缺失、后台、多候选、最小化 | 分别跳过并报告原因 |
| 受限窗口、人工移动模拟 | 固定尺寸报告部分恢复，检测到用户移动后停止覆盖 |
| 结束检查 | 受测进程和原生测试夹具目录计数均为 0，客机正常关机 |

## 修正脚本后的宿主机复验

Windows 11 上先后运行 `./scripts/verify-rust.ps1 -Product -SmokeTest -Renderer Software` 和同命令的 `-Renderer FemtoVG`。每份均完成全部检查，库测试各 243 通过、9 默认跳过，输入、业务、页面和重启均通过。先前 FemtoVG 业务测试两次因未获得前景而隐藏，单独补测业务通过，页面与其他测试并行时又有一次超时。最终串行完整复跑，未调整焦点断言或超时。两份新回执均已通过 Read-VeloVerifiedBuild 核对。

| 宿主机重建 Product | SHA-256 |
| --- | --- |
| Software | `E6C93E0BBBBBE3E0EB15035E7C18FD08AA3EE4A2CF38192A49EBFAE8C2944835` |
| FemtoVG | `577FE44A3A0B2335B7557B92838BB773D771C16849C517700CA86B0E167BA5F4` |

本次追加修改仅涉及 PowerShell 验证脚本和文档。新构建未在客机上重跑，客机证据仅适用于首表中的程序。

## 范围限制

客机覆盖受控窗口和脚本驱动的组件流程，未在 Windows 10 重做真实浏览器、编辑器、UAC、IME 和物理多屏，也未人工逐键走完布局编辑器。未批准发布。
