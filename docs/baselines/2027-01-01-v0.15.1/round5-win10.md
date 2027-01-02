# WL08 第五轮 · Windows 10 客机复验回执

2027-01-02 · [范围和构建身份](round5.md) · 串口输出仅移除行尾空白。

```text
WL08 start OS=Microsoft Windows 10 Enterprise LTSC Evaluation version=10.0.19044 UBR=1288 elevated=False interactive=True session=1
Display VMware SVGA 3D 1024x767
deps\software.exe D976835F26E2113DA1F28ECE208E249C6AC4B5CFD9D156D5E8379951C2E3705E
deps\femtovg.exe E5F651FD8FF64E1ECE9802ABE2EFAA6362BAF07C58F9262F696C39D95C2A5E22
examples\wl01_test_window.exe B86C842B09960CF0F1BC0604BFBD62886F7F1F306F82DE71B891B76EB011D01A
PRODUCT software 03BA88363EEBDFF21826BA7EB5581E4E7FCF65D6FF5DA3F8F1B1DC9728B913BA
BEGIN software input
event=input_smoke_result passed=true error=None
event=smoke_result passed=true backend=winit renderer=software hwnd=true redraw_events=44 logical_size_ok=true nonuniform_snapshot=true opengl_frame=false
PASS software input
BEGIN software business
event=business_smoke_result passed=true
event=desktop_stopped tray_removed=true
PASS software business
BEGIN software pages
event=pages_smoke_result passed=true restart=true
event=desktop_stopped tray_removed=true
event=pages_smoke_result passed=true restart=false
event=desktop_stopped tray_removed=true
PASS software pages
PRODUCT femtovg 45A5095FB24F0E0F2DC69C4D2581F5999873C0A96D2729AF98120F7B18D457A6
BEGIN femtovg input
event=input_smoke_result passed=true error=None
event=smoke_result passed=true backend=winit renderer=femtovg hwnd=true redraw_events=33 logical_size_ok=true nonuniform_snapshot=true opengl_frame=true
PASS femtovg input
BEGIN femtovg business
event=business_smoke_result passed=true
event=desktop_stopped tray_removed=true
PASS femtovg business
BEGIN femtovg pages
event=pages_smoke_result passed=true restart=true
event=desktop_stopped tray_removed=true
event=pages_smoke_result passed=true restart=false
event=desktop_stopped tray_removed=true
PASS femtovg pages
mode=normal dpi=96 info=True outer=200,160,840,580 client=208,191,832,572 borders=8,8 dwm=0 visual=207,160,833,573 borderHR=-2147024809 visible=0 system=1
mode=--maximized dpi=96 info=True outer=-8,-8,1032,735 client=0,23,1024,727 borders=8,8 dwm=0 visual=0,0,1024,727 borderHR=-2147024809 visible=0 system=1
BEGIN software wl08_cold
running 1 test
test platform::windows::group_layout::tests::wl04::wl08_cold_maximized_roundtrip ... cold primary=true round=1 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
cold primary=true round=2 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
cold primary=true round=3 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 251 filtered out; finished in 4.50s
END software wl08_cold exit=0 ms=4613
BEGIN software wl03_isolated
running 1 test
test platform::windows::group_layout::tests::wl03_isolated_capture ... primary=true monitor=RectPx(0, 0, 1024, 767) work=RectPx(0, 0, 1024, 727) dpi=96
skipped={"absent": NotRunning, "background": RunningWithoutWindow, "double": MultipleCandidates, "min": Minimized}
normal=RectPx(207, 160, 626, 413) max restore=RectPx(207, 160, 626, 413)
ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 251 filtered out; finished in 0.72s
END software wl03_isolated exit=0 ms=779
BEGIN software wl04_isolated
running 4 tests
test platform::windows::group_layout::tests::wl04::wl04_isolated_edges_order_and_show_state ... primary=true work=RectPx(0, 0, 1024, 727) dpi=96
round=1 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=2 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=3 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=4 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=5 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=6 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=7 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=8 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=9 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=10 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
max_error=0 max_gap=0
maximize primary=true independent_capture=RectPx(100, 70, 660, 440) outcome={"left": Restored}
unmaximized=RectPx(100, 70, 660, 440) error=0
mixed DPI not exercised: no second display with different DPI
ok
test platform::windows::group_layout::tests::wl04::wl04_isolated_full_launch_maximize_with_order_keeps_foreground ... ok
test platform::windows::group_layout::tests::wl04::wl04_isolated_iconic_to_maximized_keeps_the_normal_frame ... iconic to maximized={"iconic": Restored} unmaximized=RectPx(120, 90, 720, 520)
ok
test platform::windows::group_layout::tests::wl04::wl04_isolated_launch_drag_and_constraints ... launch={"old": ExistingDisabled, "slow": Restored} elapsed=1.3318243s
limited={"fixed": PartialRestore, "min": Restored} fixed=RectPx(120, 90, 406, 293) min=RectPx(120, 90, 720, 520)
drag={"drag": UserMoved}
ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 248 filtered out; finished in 30.79s
END software wl04_isolated exit=0 ms=30913
BEGIN femtovg wl08_cold
running 1 test
test platform::windows::group_layout::tests::wl04::wl08_cold_maximized_roundtrip ... cold primary=true round=1 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
cold primary=true round=2 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
cold primary=true round=3 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 251 filtered out; finished in 4.24s
END femtovg wl08_cold exit=0 ms=4320
BEGIN femtovg wl03_isolated
running 1 test
test platform::windows::group_layout::tests::wl03_isolated_capture ... primary=true monitor=RectPx(0, 0, 1024, 767) work=RectPx(0, 0, 1024, 727) dpi=96
skipped={"absent": NotRunning, "background": RunningWithoutWindow, "double": MultipleCandidates, "min": Minimized}
normal=RectPx(207, 160, 626, 413) max restore=RectPx(207, 160, 626, 413)
ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 251 filtered out; finished in 0.63s
END femtovg wl03_isolated exit=0 ms=679
BEGIN femtovg wl04_isolated
running 4 tests
test platform::windows::group_layout::tests::wl04::wl04_isolated_edges_order_and_show_state ... primary=true work=RectPx(0, 0, 1024, 727) dpi=96
round=1 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=2 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=3 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=4 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=5 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=6 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=7 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=8 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=9 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
round=10 left=RectPx(0, 0, 512, 727) right=RectPx(512, 0, 512, 727) result={"left": Restored, "pinned": Restored, "right": Restored}
max_error=0 max_gap=0
maximize primary=true independent_capture=RectPx(100, 70, 660, 440) outcome={"left": Restored}
unmaximized=RectPx(100, 70, 660, 440) error=0
mixed DPI not exercised: no second display with different DPI
ok
test platform::windows::group_layout::tests::wl04::wl04_isolated_full_launch_maximize_with_order_keeps_foreground ... ok
test platform::windows::group_layout::tests::wl04::wl04_isolated_iconic_to_maximized_keeps_the_normal_frame ... iconic to maximized={"iconic": Restored} unmaximized=RectPx(120, 90, 720, 520)
ok
test platform::windows::group_layout::tests::wl04::wl04_isolated_launch_drag_and_constraints ... launch={"old": ExistingDisabled, "slow": Restored} elapsed=1.3288058s
limited={"fixed": PartialRestore, "min": Restored} fixed=RectPx(120, 90, 406, 293) min=RectPx(120, 90, 720, 520)
drag={"drag": UserMoved}
ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 248 filtered out; finished in 30.60s
END femtovg wl04_isolated exit=0 ms=30709
remaining=0 fixture_count=0
WL08 COMPLETE
```
