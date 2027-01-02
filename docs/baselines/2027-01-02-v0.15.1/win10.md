# WL08 第六轮 · Windows 10 串口记录

2027-01-02 · [复验方法和结论](README.md)

批次 A 摘录输入通过和清理行，省略含本地路径的错误文本。批次 B 和 C 保留复测输出。行尾空白已移除。批次 B 的编辑器检查中止，结果见批次 C。

## 批次 A

```text
INITIAL free=32217825280 ps=5.1.19041.1237
PRODUCT software E6C93E0BBBBBE3E0EB15035E7C18FD08AA3EE4A2CF38192A49EBFAE8C2944835
ASSERT software-input.log passed=104 failed=0
PASS software input
PRE-CLEAN free=32135331840
SKIP WL08 bytes=87297116 unknown=2
CLEAN WL08-R5-0101 absent
CLEAN WL08-R5-0102 files=247 bytes=96228736 remaining=0
CLEAN WL08-R5-0102B files=233 bytes=96397677 remaining=0
CLEAN WL08-R6-0102A files=11 bytes=87280775 remaining=0
FINAL free=32415920128 WL08_dirs=1 editors=0
Left WL08
```

## 批次 B

```text
INITIAL free=32409473024 ps=5.1.19041.1237
media matched script_cache=True scripts_cached=0
WL08 start OS=Microsoft Windows 10 Enterprise LTSC Evaluation version=10.0.19044 UBR=1288 elevated=False interactive=True session=1
Display VMware SVGA 3D 1024x767
deps\software.exe D976835F26E2113DA1F28ECE208E249C6AC4B5CFD9D156D5E8379951C2E3705E
deps\femtovg.exe E5F651FD8FF64E1ECE9802ABE2EFAA6362BAF07C58F9262F696C39D95C2A5E22
examples\wl01_test_window.exe B149ED413C7B277EE8BE6DDF75CB57AB56EEBF49063B39B03F3D4D7BA945F7CB
PRODUCT software E6C93E0BBBBBE3E0EB15035E7C18FD08AA3EE4A2CF38192A49EBFAE8C2944835
BEGIN software input
event=input_smoke_result passed=true error=None
event=smoke_result passed=true backend=winit renderer=software hwnd=true redraw_events=44 logical_size_ok=true nonuniform_snapshot=true opengl_frame=false
ASSERT software-input.log passed=104 failed=0
PASS software input
BEGIN software business
event=hotkey_bind success=true previous_retained=false
event=business_smoke_result passed=true
event=desktop_stopped tray_removed=true
ASSERT business.stderr.log passed=101 failed=0
PASS software business
BEGIN software pages
event=hotkey_bind success=true previous_retained=false
event=pages_smoke_result passed=true restart=true
event=desktop_stopped tray_removed=true
ASSERT pages-restart-test.stderr.log passed=25 failed=0
event=hotkey_bind success=true previous_retained=false
event=pages_smoke_result passed=true restart=false
event=desktop_stopped tray_removed=true
ASSERT pages-smoke-test.stderr.log passed=106 failed=0
PASS software pages
PRODUCT femtovg 577FE44A3A0B2335B7557B92838BB773D771C16849C517700CA86B0E167BA5F4
BEGIN femtovg input
event=input_smoke_result passed=true error=None
event=smoke_result passed=true backend=winit renderer=femtovg hwnd=true redraw_events=35 logical_size_ok=true nonuniform_snapshot=true opengl_frame=true
ASSERT femtovg-input.log passed=104 failed=0
PASS femtovg input
BEGIN femtovg business
event=hotkey_bind success=true previous_retained=false
event=business_smoke_result passed=true
event=desktop_stopped tray_removed=true
ASSERT business.stderr.log passed=101 failed=0
PASS femtovg business
BEGIN femtovg pages
event=hotkey_bind success=true previous_retained=false
event=pages_smoke_result passed=true restart=true
event=desktop_stopped tray_removed=true
ASSERT pages-restart-test.stderr.log passed=25 failed=0
event=hotkey_bind success=true previous_retained=false
event=pages_smoke_result passed=true restart=false
event=desktop_stopped tray_removed=true
ASSERT pages-smoke-test.stderr.log passed=106 failed=0
PASS femtovg pages
mode=normal dpi=96 info=True outer=200,160,840,580 client=208,191,832,572 borders=8,8 dwm=0 visual=207,160,833,573 borderHR=-2147024809 visible=0 system=1
mode=--maximized dpi=96 info=True outer=-8,-8,1032,735 client=0,23,1024,727 borders=8,8 dwm=0 visual=0,0,1024,727 borderHR=-2147024809 visible=0 system=1
BEGIN software wl08_cold
running 1 test
test platform::windows::group_layout::tests::wl04::wl08_cold_maximized_roundtrip ... cold primary=true round=1 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
cold primary=true round=2 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
cold primary=true round=3 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 251 filtered out; finished in 4.37s
END software wl08_cold exit=0 ms=4460
BEGIN software wl03_isolated
running 1 test
test platform::windows::group_layout::tests::wl03_isolated_capture ... primary=true monitor=RectPx(0, 0, 1024, 767) work=RectPx(0, 0, 1024, 727) dpi=96
skipped={"absent": NotRunning, "background": RunningWithoutWindow, "double": MultipleCandidates, "min": Minimized}
normal=RectPx(207, 160, 626, 413) max restore=RectPx(207, 160, 626, 413)
ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 251 filtered out; finished in 0.85s
END software wl03_isolated exit=0 ms=895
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
test platform::windows::group_layout::tests::wl04::wl04_isolated_launch_drag_and_constraints ... launch={"old": ExistingDisabled, "slow": Restored} elapsed=1.3588617s
limited={"fixed": PartialRestore, "min": Restored} fixed=RectPx(120, 90, 406, 293) min=RectPx(120, 90, 720, 520)
drag={"drag": UserMoved}
ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 248 filtered out; finished in 30.55s
END software wl04_isolated exit=0 ms=30645
BEGIN software wl05_controlled
running 1 test
test platform::windows::group_layout::batch::tests::wl05_controlled_staged_dispatch_order_capture_and_replay ... WL05 dispatch 266.1521ms, splash 1200 ms
WL05 staged result {"high": MonitorFallback, "ordinary": MonitorFallback}
ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 251 filtered out; finished in 2.86s
END software wl05_controlled exit=0 ms=2909
BEGIN software wl06_dispatch
running 1 test
test core::service::layout::tests::wl06_dispatch_history_actions_and_cancellation ... WL06 cumulative launch 153.7604ms, missing file 169.0062ms, expired URL + missing directory + save 231.7366ms
WL06 45 file requests over 10.2337926s
ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 251 filtered out; finished in 11.53s
END software wl06_dispatch exit=0 ms=11578
BEGIN femtovg wl08_cold
running 1 test
test platform::windows::group_layout::tests::wl04::wl08_cold_maximized_roundtrip ... cold primary=true round=1 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
cold primary=true round=2 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
cold primary=true round=3 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 251 filtered out; finished in 4.18s
END femtovg wl08_cold exit=0 ms=4233
BEGIN femtovg wl03_isolated
running 1 test
test platform::windows::group_layout::tests::wl03_isolated_capture ... primary=true monitor=RectPx(0, 0, 1024, 767) work=RectPx(0, 0, 1024, 727) dpi=96
skipped={"absent": NotRunning, "background": RunningWithoutWindow, "double": MultipleCandidates, "min": Minimized}
normal=RectPx(207, 160, 626, 413) max restore=RectPx(207, 160, 626, 413)
ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 251 filtered out; finished in 0.56s
END femtovg wl03_isolated exit=0 ms=594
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
test platform::windows::group_layout::tests::wl04::wl04_isolated_launch_drag_and_constraints ... launch={"old": ExistingDisabled, "slow": Restored} elapsed=1.3126811s
limited={"fixed": PartialRestore, "min": Restored} fixed=RectPx(120, 90, 406, 293) min=RectPx(120, 90, 720, 520)
drag={"drag": UserMoved}
ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 248 filtered out; finished in 30.43s
END femtovg wl04_isolated exit=0 ms=30482
BEGIN femtovg wl05_controlled
running 1 test
test platform::windows::group_layout::batch::tests::wl05_controlled_staged_dispatch_order_capture_and_replay ... WL05 dispatch 162.028ms, splash 1200 ms
WL05 staged result {"high": MonitorFallback, "ordinary": MonitorFallback}
ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 251 filtered out; finished in 2.73s
END femtovg wl05_controlled exit=0 ms=2780
BEGIN femtovg wl06_dispatch
running 1 test
test core::service::layout::tests::wl06_dispatch_history_actions_and_cancellation ... WL06 cumulative launch 58.4274ms, missing file 73.9974ms, expired URL + missing directory + save 121.1536ms
WL06 44 file requests over 10.0628131s
ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 251 filtered out; finished in 11.10s
END femtovg wl06_dispatch exit=0 ms=11155
remaining=0 fixture_count=0
REAL software work=1024,727 theme=light
event=measurement_state command=status visible=true presented=true focused=true native_focused=true utf8_bytes=8 business=true scanning=false count=53 settings=false
REAL software quit=0 tray_removed=True
FAIL software real line=116 search selection
REAL femtovg work=1024,727 theme=dark
event=measurement_state command=status visible=true presented=true focused=true native_focused=true utf8_bytes=8 business=true scanning=false count=53 settings=false
REAL femtovg quit=0 tray_removed=True
FAIL femtovg real line=116 search selection
WL08 SUITES END
PRE-CLEAN free=32313909248
CLEAN WL08 matched_bytes=87270932
cache item=err.txt bytes=0
cache item=out.txt bytes=2371
cache item=result.log bytes=25547
cache item=runner.log bytes=0
CLEAN WL08-R5-0101 absent
CLEAN WL08-R5-0102 absent
CLEAN WL08-R5-0102B absent
CLEAN WL08-R6-0102B files=277 bytes=96669088 remaining=0
FINAL free=32498569216 WL08_dirs=1 editors=0
Left WL08
WL08 COMPLETE
```

## 批次 C

```text
INITIAL free=32408158208 ps=5.1.19041.1237
media matched script_cache=True scripts_cached=0
WL08 start OS=Microsoft Windows 10 Enterprise LTSC Evaluation version=10.0.19044 UBR=1288 elevated=False interactive=True session=1
Display VMware SVGA 3D 1024x767
deps\software.exe D976835F26E2113DA1F28ECE208E249C6AC4B5CFD9D156D5E8379951C2E3705E
deps\femtovg.exe E5F651FD8FF64E1ECE9802ABE2EFAA6362BAF07C58F9262F696C39D95C2A5E22
examples\wl01_test_window.exe B149ED413C7B277EE8BE6DDF75CB57AB56EEBF49063B39B03F3D4D7BA945F7CB
PRODUCT software E6C93E0BBBBBE3E0EB15035E7C18FD08AA3EE4A2CF38192A49EBFAE8C2944835
PRODUCT femtovg 577FE44A3A0B2335B7557B92838BB773D771C16849C517700CA86B0E167BA5F4
REAL software work=1024,727 theme=light
event=measurement_state command=status visible=true presented=true focused=true native_focused=true utf8_bytes=8 business=true scanning=false count=53 settings=false
event=group_dispatch pid=6468 unix_us=1798865064144190 elapsed_us=11316548 dropped=0 run=1 whole=true rows=2 app_calls=2 folder_calls=0 url_calls=0 broker_calls=0 app_ok=2 folder_ok=0 url_ok=0
REAL software phase=1 editor=notepad edges=0,0,512,727 error=0
disturbed=52,85,688,518
REAL software phase=1 editor=wordpad edges=512,0,1024,727 error=0
disturbed=132,85,768,518
event=measurement_state command=status visible=true presented=true focused=true native_focused=true utf8_bytes=8 business=true scanning=false count=53 settings=false
event=group_dispatch pid=6468 unix_us=1798865070202012 elapsed_us=17374370 dropped=0 run=2 whole=false rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
REAL software phase=2 editor=notepad edges=0,0,512,727 error=0
REAL software phase=2 editor=wordpad edges=512,0,1024,727 error=0
REAL software identity=stable history=1,1,1 history_bytes=unchanged layout_bytes=unchanged
REAL software quit=0 tray_removed=True
PASS software real
REAL femtovg work=1024,727 theme=dark
event=measurement_state command=status visible=true presented=true focused=true native_focused=true utf8_bytes=8 business=true scanning=false count=53 settings=false
event=group_dispatch pid=6928 unix_us=1798865077830513 elapsed_us=6242691 dropped=0 run=1 whole=true rows=2 app_calls=2 folder_calls=0 url_calls=0 broker_calls=0 app_ok=2 folder_ok=0 url_ok=0
REAL femtovg phase=1 editor=notepad edges=0,0,512,727 error=0
disturbed=52,85,688,518
REAL femtovg phase=1 editor=wordpad edges=512,0,1024,727 error=0
disturbed=132,85,768,518
event=measurement_state command=status visible=true presented=true focused=true native_focused=true utf8_bytes=8 business=true scanning=false count=53 settings=false
event=group_dispatch pid=6928 unix_us=1798865082514285 elapsed_us=11446882 dropped=0 run=2 whole=false rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
REAL femtovg phase=2 editor=notepad edges=0,0,512,727 error=0
REAL femtovg phase=2 editor=wordpad edges=512,0,1024,727 error=0
REAL femtovg identity=stable history=1,1,1 history_bytes=unchanged layout_bytes=unchanged
REAL femtovg quit=0 tray_removed=True
PASS femtovg real
WL08 SUITES END
PRE-CLEAN free=32326402048
CLEAN WL08 matched_bytes=87266207
cache item=err.txt bytes=0
cache item=out.txt bytes=2371
cache item=result.log bytes=25547
cache item=runner.log bytes=0
CLEAN WL08-R5-0101 absent
CLEAN WL08-R5-0102 absent
CLEAN WL08-R5-0102B absent
CLEAN WL08-R6-0102C files=61 bytes=87638626 remaining=0
FINAL free=32501501952 WL08_dirs=1 editors=0
Left WL08
WL08 COMPLETE
```
