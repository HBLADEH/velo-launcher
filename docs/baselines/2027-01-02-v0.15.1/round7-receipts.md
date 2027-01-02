# WL08 第七轮 · 回执摘录

[验收口径和限制](round7.md)。仅保留与判断相关的输出，省略路径、进程号、绝对时间、无关日志及重复环境行。B 和 H 的逐次资源采样另附 CSV。

## 宿主机

~~~text
test result: ok. 243 passed; 0 failed; 9 ignored; 0 measured; 0 filtered out; finished in 4.54s
test result: ok. 30 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.26s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.29s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.18s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Data contract femtovg: frozen legacy fixtures, Rust round trip and NTFS write denial passed.
event=smoke_result passed=true backend=winit renderer=femtovg hwnd=true redraw_events=9 logical_size_ok=true nonuniform_snapshot=true opengl_frame=true
event=input_smoke_result passed=true error=None
event=smoke_result passed=true backend=winit renderer=femtovg hwnd=true redraw_events=45 logical_size_ok=true nonuniform_snapshot=true opengl_frame=true
event=business_smoke_result passed=true
event=pages_smoke_result passed=true restart=false
event=pages_smoke_result passed=true restart=true
Verified femtovg Release
test result: ok. 243 passed; 0 failed; 9 ignored; 0 measured; 0 filtered out; finished in 4.97s
test result: ok. 30 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.23s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.30s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.19s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Data contract software: frozen legacy fixtures, Rust round trip and NTFS write denial passed.
event=smoke_result passed=true backend=winit renderer=software hwnd=true redraw_events=9 logical_size_ok=true nonuniform_snapshot=true opengl_frame=false
event=input_smoke_result passed=true error=None
event=smoke_result passed=true backend=winit renderer=software hwnd=true redraw_events=44 logical_size_ok=true nonuniform_snapshot=true opengl_frame=false
event=business_smoke_result passed=true
event=pages_smoke_result passed=true restart=false
event=pages_smoke_result passed=true restart=true
Verified software Release
extra-femtovg-9af9680a6cc60e53
test core::service::layout::tests::wl06_dispatch_history_actions_and_cancellation ... WL06 cumulative launch 195.7359ms, missing file 210.7278ms, expired URL + missing directory + save 256.1279ms
WL06 44 file requests over 10.1866864s
test platform::windows::group_layout::batch::tests::wl05_controlled_staged_dispatch_order_capture_and_replay ... WL05 dispatch 480.2721ms, splash 1200 ms
max_error=0 max_gap=0
unmaximized=RectPx(2020, 112, 660, 440) error=0
mixed DPI not exercised: no second display with different DPI
limited={"fixed": PartialRestore, "min": Restored} fixed=RectPx(120, 90, 406, 293) min=RectPx(120, 90, 720, 520)
drag={"drag": UserMoved}
test platform::windows::group_layout::tests::wl04::wl08_cold_maximized_roundtrip ... cold primary=true round=1 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
cold primary=true round=2 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
cold primary=true round=3 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
cold primary=false round=1 original=RectPx(2127, 202, 626, 413) saved=RectPx(2127, 202, 626, 413) updated=RectPx(2127, 202, 626, 413) after=RectPx(2127, 202, 626, 413)
cold primary=false round=2 original=RectPx(2127, 202, 626, 413) saved=RectPx(2127, 202, 626, 413) updated=RectPx(2127, 202, 626, 413) after=RectPx(2127, 202, 626, 413)
cold primary=false round=3 original=RectPx(2127, 202, 626, 413) saved=RectPx(2127, 202, 626, 413) updated=RectPx(2127, 202, 626, 413) after=RectPx(2127, 202, 626, 413)
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 244 filtered out; finished in 62.94s
extra-femtovg-ee634866208cf8fb
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 30 filtered out; finished in 2.19s
extra-software-3466c5181b988e91
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 30 filtered out; finished in 0.94s
extra-software-61e4682a7c854655
test core::service::layout::tests::wl06_dispatch_history_actions_and_cancellation ... WL06 cumulative launch 199.7011ms, missing file 214.7946ms, expired URL + missing directory + save 277.4527ms
WL06 44 file requests over 10.2187086s
test platform::windows::group_layout::batch::tests::wl05_controlled_staged_dispatch_order_capture_and_replay ... WL05 dispatch 420.6165ms, splash 1200 ms
max_error=0 max_gap=0
unmaximized=RectPx(2020, 112, 660, 440) error=0
mixed DPI not exercised: no second display with different DPI
limited={"fixed": PartialRestore, "min": Restored} fixed=RectPx(120, 90, 406, 293) min=RectPx(120, 90, 720, 520)
drag={"drag": UserMoved}
test platform::windows::group_layout::tests::wl04::wl08_cold_maximized_roundtrip ... cold primary=true round=1 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
cold primary=true round=2 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
cold primary=true round=3 original=RectPx(207, 160, 626, 413) saved=RectPx(207, 160, 626, 413) updated=RectPx(207, 160, 626, 413) after=RectPx(207, 160, 626, 413)
cold primary=false round=1 original=RectPx(2127, 202, 626, 413) saved=RectPx(2127, 202, 626, 413) updated=RectPx(2127, 202, 626, 413) after=RectPx(2127, 202, 626, 413)
cold primary=false round=2 original=RectPx(2127, 202, 626, 413) saved=RectPx(2127, 202, 626, 413) updated=RectPx(2127, 202, 626, 413) after=RectPx(2127, 202, 626, 413)
cold primary=false round=3 original=RectPx(2127, 202, 626, 413) saved=RectPx(2127, 202, 626, 413) updated=RectPx(2127, 202, 626, 413) after=RectPx(2127, 202, 626, 413)
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 244 filtered out; finished in 62.14s
fixfg1.25 event=wl07 L04=true L17=true L18=true scale=1.25 synthetic=true
event=launch_group_editor_check passed=true renderer=femtovg synthetic=true wl07=true layout_only=true
fixfg1.5 event=wl07 L04=true L17=true L18=true scale=1.5 synthetic=true
event=launch_group_editor_check passed=true renderer=femtovg synthetic=true wl07=true layout_only=true
fixfg1 event=wl07 L04=true L17=true L18=true scale=1 synthetic=true
event=launch_group_editor_check passed=true renderer=femtovg synthetic=true wl07=true layout_only=true
fixsw1.25 event=wl07 L04=true L17=true L18=true scale=1.25 synthetic=true
event=launch_group_editor_check passed=true renderer=software synthetic=true wl07=true layout_only=true
fixsw1.5 event=wl07 L04=true L17=true L18=true scale=1.5 synthetic=true
event=launch_group_editor_check passed=true renderer=software synthetic=true wl07=true layout_only=true
fixsw1 event=wl07 L04=true L17=true L18=true scale=1 synthetic=true
event=launch_group_editor_check passed=true renderer=software synthetic=true wl07=true layout_only=true
updated-femtovg test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 7.92s
updated-software test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 6.96s
real_reuse=true different_thread=true same_process=true selection=Invalidated second_allocations=16767
event=launch_group_native passed=true synthetic=true submitted=2 skipped=1 duplicate_dispatch=0 two_member_submissions=2,1,0 partial_failure_submissions=1 targeted_retry_submissions=1 helpers_exited=true
~~~

## 客机批次 A

~~~text
INITIAL free=32412966912 ps=5.1.19041.1237
media matched script_cache=True scripts_cached=0
WL08 start OS=Microsoft Windows 10 Enterprise LTSC Evaluation version=10.0.19044 UBR=1288 elevated=False interactive=True session=1
Display VMware SVGA 3D 1024x767
deps\software-old.exe 78D83083A7F0CE3A596592DEA522D9FFA442738387A27A6DC20E467A83EA38F4
deps\femtovg-old.exe 1DA273ED1980D2FFC4B3D796D348C0E4750F9866544AE3684C5E6B6D6E7F07AE
examples\wl01_test_window.exe B149ED413C7B277EE8BE6DDF75CB57AB56EEBF49063B39B03F3D4D7BA945F7CB
PRODUCT software E6C93E0BBBBBE3E0EB15035E7C18FD08AA3EE4A2CF38192A49EBFAE8C2944835
PRODUCT femtovg 577FE44A3A0B2335B7557B92838BB773D771C16849C517700CA86B0E167BA5F4
SAMPLE software,old,1,1,32583,15323136,45027328,17,456
QUIT software old 1 exit=0 tray_removed=True
FAIL sample software old 1 line=114 sample input
SAMPLE software,ui,2,1,19698,15224832,43544576,17,455
QUIT software ui 2 exit=0 tray_removed=True
FAIL sample software ui 2 line=114 sample input
SAMPLE software,ui,3,1,46344,15159296,43122688,17,455
QUIT software ui 3 exit=0 tray_removed=True
FAIL sample software ui 3 line=114 sample input
SAMPLE software,old,4,1,18293,15515648,43798528,17,461
QUIT software old 4 exit=0 tray_removed=True
FAIL sample software old 4 line=114 sample input
SAMPLE femtovg,old,1,1,20053,53583872,75603968,24,483
QUIT femtovg old 1 exit=0 tray_removed=True
FAIL sample femtovg old 1 line=114 sample input
SAMPLE femtovg,ui,2,1,113507,53936128,82497536,24,483
QUIT femtovg ui 2 exit=0 tray_removed=True
FAIL sample femtovg ui 2 line=114 sample input
SAMPLE femtovg,ui,3,1,19551,54042624,82518016,24,483
QUIT femtovg ui 3 exit=0 tray_removed=True
FAIL sample femtovg ui 3 line=114 sample input
SAMPLE femtovg,old,4,1,18464,53444608,81551360,24,483
QUIT femtovg old 4 exit=0 tray_removed=True
FAIL sample femtovg old 4 line=114 sample input
REAL software work=1024,727 theme=light
event=group_dispatch elapsed_us=6491921 dropped=0 run=1 whole=true rows=4 app_calls=2 folder_calls=1 url_calls=1 broker_calls=0 app_ok=2 folder_ok=1 url_ok=1
REAL software phase=1 editor=notepad edges=0,0,512,727 error=0
disturbed=52,85,688,518
REAL software phase=1 editor=wordpad edges=512,0,1024,727 error=0
disturbed=132,85,768,518
MIXED software phase=1 folder_windows=1 browser_windows=0 page_requests=0
event=group_dispatch elapsed_us=13140148 dropped=0 run=2 whole=false rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
REAL software phase=2 editor=notepad edges=0,0,512,727 error=0
REAL software phase=2 editor=wordpad edges=512,0,1024,727 error=0
MIXED software phase=2 folder_windows=1 browser_windows=1 page_requests=1
REAL software identity=stable history=1,1,1 history_bytes=unchanged layout_bytes=unchanged
REAL software quit=0 tray_removed=True
PASS software real
REAL femtovg work=1024,727 theme=dark
event=group_dispatch elapsed_us=6304803 dropped=0 run=1 whole=true rows=4 app_calls=2 folder_calls=1 url_calls=1 broker_calls=0 app_ok=2 folder_ok=1 url_ok=1
REAL femtovg phase=1 editor=notepad edges=0,0,512,727 error=0
disturbed=52,85,688,518
REAL femtovg phase=1 editor=wordpad edges=512,0,1024,727 error=0
disturbed=132,85,768,518
MIXED femtovg phase=1 folder_windows=1 browser_windows=0 page_requests=0
event=group_dispatch elapsed_us=11714918 dropped=0 run=2 whole=false rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
REAL femtovg phase=2 editor=notepad edges=0,0,512,727 error=0
REAL femtovg phase=2 editor=wordpad edges=512,0,1024,727 error=0
MIXED femtovg phase=2 folder_windows=1 browser_windows=1 page_requests=1
REAL femtovg identity=stable history=1,1,1 history_bytes=unchanged layout_bytes=unchanged
REAL femtovg quit=0 tray_removed=True
PASS femtovg real
CLEAN WL08 matched_bytes=81372539
CLEAN WL08-R7-0102A files=277 bytes=83201086 remaining=0
~~~

## 客机批次 B

~~~text
HISTORY software old 1 count=10 group_bytes=unchanged
QUIT software old 1 exit=0 tray_removed=True
HISTORY software ui 2 count=10 group_bytes=unchanged
QUIT software ui 2 exit=0 tray_removed=True
HISTORY software ui 3 count=10 group_bytes=unchanged
QUIT software ui 3 exit=0 tray_removed=True
HISTORY software old 4 count=10 group_bytes=unchanged
QUIT software old 4 exit=0 tray_removed=True
HISTORY femtovg old 1 count=10 group_bytes=unchanged
QUIT femtovg old 1 exit=0 tray_removed=True
HISTORY femtovg ui 2 count=10 group_bytes=unchanged
QUIT femtovg ui 2 exit=0 tray_removed=True
HISTORY femtovg ui 3 count=10 group_bytes=unchanged
QUIT femtovg ui 3 exit=0 tray_removed=True
HISTORY femtovg old 4 count=10 group_bytes=unchanged
QUIT femtovg old 4 exit=0 tray_removed=True
REAL software work=1024,727 theme=light
event=group_dispatch elapsed_us=6327425 dropped=0 run=1 whole=true rows=4 app_calls=2 folder_calls=1 url_calls=1 broker_calls=0 app_ok=2 folder_ok=1 url_ok=1
REAL software phase=1 editor=notepad edges=0,0,512,727 error=0
disturbed=52,85,688,518
REAL software phase=1 editor=wordpad edges=512,0,1024,727 error=0
disturbed=132,85,768,518
MIXED software phase=1 folder_windows=1 browser_windows=1 page_requests=1
event=group_dispatch elapsed_us=13428046 dropped=0 run=2 whole=false rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
REAL software phase=2 editor=notepad edges=0,0,512,727 error=0
REAL software phase=2 editor=wordpad edges=512,0,1024,727 error=0
MIXED software phase=2 folder_windows=1 browser_windows=1 page_requests=1
REAL software identity=stable history=1,1,1 history_bytes=unchanged layout_bytes=unchanged
REAL software quit=0 tray_removed=True
PASS software real
REAL femtovg work=1024,727 theme=dark
event=group_dispatch elapsed_us=6264025 dropped=0 run=1 whole=true rows=4 app_calls=2 folder_calls=1 url_calls=1 broker_calls=0 app_ok=2 folder_ok=1 url_ok=1
REAL femtovg phase=1 editor=notepad edges=0,0,512,727 error=0
disturbed=52,85,688,518
REAL femtovg phase=1 editor=wordpad edges=512,0,1024,727 error=0
disturbed=132,85,768,518
MIXED femtovg phase=1 folder_windows=1 browser_windows=1 page_requests=1
event=group_dispatch elapsed_us=12628600 dropped=0 run=2 whole=false rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
REAL femtovg phase=2 editor=notepad edges=0,0,512,727 error=0
REAL femtovg phase=2 editor=wordpad edges=512,0,1024,727 error=0
MIXED femtovg phase=2 folder_windows=1 browser_windows=1 page_requests=1
REAL femtovg identity=stable history=1,1,1 history_bytes=unchanged layout_bytes=unchanged
REAL femtovg quit=0 tray_removed=True
PASS femtovg real
CLEAN WL08 matched_bytes=81372911
CLEAN WL08-R7-0102B files=357 bytes=84101247 remaining=0
~~~

## 客机批次 C

~~~text
SAVE software version=1 records=0
FAIL software record line=127 capture not persisted
SAVE femtovg version=1 records=0
FAIL femtovg record line=127 capture not persisted
CLEAN WL08 matched_bytes=116374590
CLEAN WL08-R7-0102C files=333 bytes=159400564 remaining=0
~~~

## 客机批次 D

~~~text
APPLIED software
SAVE software version=1 records=0
FAIL software record line=135 capture not persisted
APPLIED femtovg
SAVE femtovg version=1 records=0
FAIL femtovg record line=135 capture not persisted
CLEAN WL08 matched_bytes=116373700
CLEAN WL08-R7-0102D files=63 bytes=116741577 remaining=0
~~~

## 客机批次 E

~~~text
SAVE software version=1 records=0
FAIL software record line=135 capture not persisted
SAVE femtovg version=1 records=0
FAIL femtovg record line=135 capture not persisted
CLEAN WL08 matched_bytes=116374055
CLEAN WL08-R7-0102E files=62 bytes=116734272 remaining=0
~~~

## 客机批次 F

~~~text
FAIL editor exit
FAIL femtovg record line=97 position 1
CLEAN WL08 matched_bytes=116375354
CLEAN WL08-R7-0102F files=14 bytes=116390742 remaining=0
~~~

## 客机批次 G

~~~text
SAVE software version=3 records=2
RECORD software preview_clean=True adopted_clean=True backup_exact=True
event=group_dispatch elapsed_us=5391935 dropped=0 run=1 whole=true rows=2 app_calls=2 folder_calls=0 url_calls=0 broker_calls=0 app_ok=2 folder_ok=0 url_ok=0
RESTART software 0 edges=57,60,693,503 max_error=0
RESTART software 1 edges=277,150,913,593 max_error=0
FAIL editor exit
PASS software record
FAIL femtovg record line=69 Editors already open
EV software exe=8F853443C0B0E8C144315A27D1E8BF1595BD09CB364393226ACCFE105C0A2C85 lib=821ADBA33C31D13BF40DDEFA02AB662B980FA5BEE522A4696580C0A444274DB0
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 251 filtered out; finished in 0.03s
PASS software Everything
EV software passed=20 failed=0
event=everything_smoke_result passed=true
event=desktop_stopped tray_removed=true
EV femtovg exe=8F853443C0B0E8C144315A27D1E8BF1595BD09CB364393226ACCFE105C0A2C85 lib=8AF3862C70EBC4AD329F3C662EFD17E8E2455079C607CDC229855964CB772E80
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 251 filtered out; finished in 0.03s
PASS femtovg Everything
EV femtovg passed=20 failed=0
event=everything_smoke_result passed=true
event=desktop_stopped tray_removed=true
BEGIN software input
event=input_smoke_result passed=true error=None
event=smoke_result passed=true backend=winit renderer=software hwnd=true redraw_events=61 logical_size_ok=true nonuniform_snapshot=true opengl_frame=false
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
BEGIN femtovg input
event=input_smoke_result passed=true error=None
event=smoke_result passed=true backend=winit renderer=femtovg hwnd=true redraw_events=34 logical_size_ok=true nonuniform_snapshot=true opengl_frame=true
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
CLEAN WL08 matched_bytes=128921705
CLEAN WL08-R7-0102G files=560 bytes=182618500 remaining=0
~~~

## 客机批次 H

~~~text
INITIAL free=32361017344 ps=5.1.19041.1237
media matched script_cache=True scripts_cached=0
WL08 start OS=Microsoft Windows 10 Enterprise LTSC Evaluation version=10.0.19044 UBR=1288 elevated=False interactive=True session=1
Display VMware SVGA 3D 1024x767
deps\software-old.exe 78D83083A7F0CE3A596592DEA522D9FFA442738387A27A6DC20E467A83EA38F4
deps\femtovg-old.exe 1DA273ED1980D2FFC4B3D796D348C0E4750F9866544AE3684C5E6B6D6E7F07AE
examples\wl01_test_window.exe 385CB66D55ECDC92ABC6E8920CF985127AC1CC9BEBEF19FC6B4DA91C63F3CB00
PRODUCT software D6480E7BAB7FEF5054DDBFD46FF80BAA96306CFC8E7F03E3F24653F2C3776973
PRODUCT femtovg E2A70A9DD869B295DB0B112BBF69D67703A64C1F4962617680F281AC80773200
CJK msyh=True simsun=True dengl=False language=en-US
SOURCE femtovg 0 edges=57,60,693,503
SOURCE femtovg 1 edges=277,150,913,593
PREVIEW femtovg
APPLY femtovg
SAVE FOCUS femtovg
SAVE femtovg version=3 records=2
RECORD femtovg preview_clean=True adopted_clean=True backup_exact=True
event=group_dispatch elapsed_us=5310014 dropped=0 run=1 whole=true rows=2 app_calls=2 folder_calls=0 url_calls=0 broker_calls=0 app_ok=2 folder_ok=0 url_ok=0
RESTART femtovg 0 edges=57,60,693,503 max_error=0
RESTART femtovg 1 edges=277,150,913,593 max_error=0
PASS femtovg record
SOURCE software 0 edges=57,60,693,503
SOURCE software 1 edges=277,150,913,593
PREVIEW software
APPLY software
SAVE FOCUS software
SAVE software version=3 records=2
RECORD software preview_clean=True adopted_clean=True backup_exact=True
event=group_dispatch elapsed_us=5333337 dropped=0 run=1 whole=true rows=2 app_calls=2 folder_calls=0 url_calls=0 broker_calls=0 app_ok=2 folder_ok=0 url_ok=0
RESTART software 0 edges=57,60,693,503 max_error=0
RESTART software 1 edges=277,150,913,593 max_error=0
PASS software record
HISTORY software old 1 count=10 group_bytes=unchanged
QUIT software old 1 exit=0 tray_removed=True
HISTORY software ui 2 count=10 group_bytes=unchanged
QUIT software ui 2 exit=0 tray_removed=True
HISTORY software ui 3 count=10 group_bytes=unchanged
QUIT software ui 3 exit=0 tray_removed=True
HISTORY software old 4 count=10 group_bytes=unchanged
QUIT software old 4 exit=0 tray_removed=True
HISTORY femtovg old 1 count=10 group_bytes=unchanged
QUIT femtovg old 1 exit=0 tray_removed=True
HISTORY femtovg ui 2 count=10 group_bytes=unchanged
QUIT femtovg ui 2 exit=0 tray_removed=True
HISTORY femtovg ui 3 count=10 group_bytes=unchanged
QUIT femtovg ui 3 exit=0 tray_removed=True
HISTORY femtovg old 4 count=10 group_bytes=unchanged
QUIT femtovg old 4 exit=0 tray_removed=True
REAL software work=1024,727 theme=light
event=group_dispatch elapsed_us=7132165 dropped=0 run=1 whole=true rows=4 app_calls=2 folder_calls=1 url_calls=1 broker_calls=0 app_ok=2 folder_ok=1 url_ok=1
REAL software phase=1 editor=notepad edges=0,0,512,727 error=0
disturbed=52,85,688,518
REAL software phase=1 editor=wordpad edges=512,0,1024,727 error=0
disturbed=132,85,768,518
MIXED software phase=1 folder_windows=1 browser_windows=1 page_requests=1
event=group_dispatch elapsed_us=14714043 dropped=0 run=2 whole=false rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
REAL software phase=2 editor=notepad edges=0,0,512,727 error=0
REAL software phase=2 editor=wordpad edges=512,0,1024,727 error=0
MIXED software phase=2 folder_windows=1 browser_windows=1 page_requests=1
REAL software identity=stable history=1,1,1 history_bytes=unchanged layout_bytes=unchanged
REAL software quit=0 tray_removed=True
PASS software real
REAL femtovg work=1024,727 theme=dark
event=group_dispatch elapsed_us=6267813 dropped=0 run=1 whole=true rows=4 app_calls=2 folder_calls=1 url_calls=1 broker_calls=0 app_ok=2 folder_ok=1 url_ok=1
REAL femtovg phase=1 editor=notepad edges=0,0,512,727 error=0
disturbed=52,85,688,518
REAL femtovg phase=1 editor=wordpad edges=512,0,1024,727 error=0
disturbed=132,85,768,518
MIXED femtovg phase=1 folder_windows=1 browser_windows=1 page_requests=1
event=group_dispatch elapsed_us=12260209 dropped=0 run=2 whole=false rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
REAL femtovg phase=2 editor=notepad edges=0,0,512,727 error=0
REAL femtovg phase=2 editor=wordpad edges=512,0,1024,727 error=0
MIXED femtovg phase=2 folder_windows=1 browser_windows=1 page_requests=1
REAL femtovg identity=stable history=1,1,1 history_bytes=unchanged layout_bytes=unchanged
REAL femtovg quit=0 tray_removed=True
PASS femtovg real
CLEAN WL08 matched_bytes=128934040
CLEAN WL08-R7-0102H files=428 bytes=132062114 remaining=0
~~~

## 客机批次 I

~~~text
WEB browser_version=92.0.902.67
WEB software on before=142,85,868,553
FAIL browser fixture exit
FAIL software web-on line=106 initial move
FAIL software web-off line=71 browser already visible
FAIL femtovg web-on line=71 browser already visible
FAIL femtovg web-off line=71 browser already visible
CLEAN WL08 matched_bytes=128917479
CLEAN ERROR WL08-R7-0102I line=56 browser still using profile
~~~

## 客机批次 J

~~~text
WEB browser_version=92.0.902.67
WEB software on before=142,85,868,553
WEB software on before=142,85,868,553
REUSE software same_pid_hwnd=True
event=group_dispatch elapsed_us=6657365 dropped=0 run=1 whole=true rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
WEB software on app=0 edges=0,0,512,727 error=0
WEB software on app=1 edges=512,0,1024,727 error=0
PASS software web-on
EDGE software on background=False
WEB browser_version=92.0.902.67
WEB software off before=142,85,868,553
WEB software off before=142,85,868,553
event=group_dispatch elapsed_us=5663167 dropped=0 run=1 whole=true rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
WEB software off app=0 edges=142,85,868,553 error=0
WEB software off app=1 edges=142,85,868,553 error=0
PASS software web-off
EDGE software off background=False
WEB browser_version=92.0.902.67
WEB femtovg on before=142,85,868,553
WEB femtovg on before=142,85,868,553
REUSE femtovg same_pid_hwnd=True
event=group_dispatch elapsed_us=6592567 dropped=0 run=1 whole=true rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
WEB femtovg on app=0 edges=0,0,512,727 error=0
WEB femtovg on app=1 edges=512,0,1024,727 error=0
PASS femtovg web-on
EDGE femtovg on background=False
WEB browser_version=92.0.902.67
WEB femtovg off before=142,85,868,553
WEB femtovg off before=142,85,868,553
event=group_dispatch elapsed_us=5660522 dropped=0 run=1 whole=true rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
WEB femtovg off app=0 edges=142,85,868,553 error=0
WEB femtovg off app=1 edges=142,85,868,553 error=0
PASS femtovg web-off
EDGE femtovg off background=False
CLEAN WL08 matched_bytes=128919920
CLEAN WL08-R7-0102I files=175 bytes=137039019 remaining=0
CLEAN WL08-R7-0102J files=123 bytes=129673952 remaining=0
~~~

## 客机批次 K

~~~text
FILE software sha=1962C4A257F3BDE5EA07AFFDAB245C40D3ED210312F39E3AFB806A7C33593572
done layout=(2, 2) saved=true
file_ack_ms=64 foreground_ms=126 done_ms=7670 changed_samples=0
FILE software exit=0
FILE femtovg sha=0AC47377575ABF08F9F61E46394792C515411BF379AFD34EB730C2C306CAEDFE
done layout=(2, 2) saved=true
file_ack_ms=82 foreground_ms=126 done_ms=7501 changed_samples=0
FILE femtovg exit=0
MENU software home event=group_dispatch elapsed_us=6663198 dropped=0 run=1 whole=false rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
MENU software list event=group_dispatch elapsed_us=10078838 dropped=0 run=2 whole=false rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
MENU software search event=group_dispatch elapsed_us=14106053 dropped=0 run=3 whole=false rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
PASS software menus
MENU femtovg home event=group_dispatch elapsed_us=6597782 dropped=0 run=1 whole=false rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
MENU femtovg list event=group_dispatch elapsed_us=10020069 dropped=0 run=2 whole=false rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
MENU femtovg search event=group_dispatch elapsed_us=14072636 dropped=0 run=3 whole=false rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
PASS femtovg menus
CLEAN WL08 matched_bytes=149051625
CLEAN WL08-R7-0102K files=92 bytes=339007522 remaining=0
~~~

## 客机批次 L

~~~text
COUNTER home counts=[0, 0, 0, 0, 0] event=group_dispatch elapsed_us=5030510 dropped=0 run=1 whole=true rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
POSITION home 0 edges=142,85,868,553
POSITION home 1 edges=142,85,868,553
PASS home counters
COUNTER search counts=[0, 0, 0, 0, 0] event=group_dispatch elapsed_us=5609629 dropped=0 run=1 whole=true rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
POSITION search 0 edges=142,85,868,553
POSITION search 1 edges=142,85,868,553
PASS search counters
COUNTER list counts=[0, 0, 0, 0, 0] event=group_dispatch elapsed_us=5296853 dropped=0 run=1 whole=true rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
POSITION list 0 edges=142,85,868,553
POSITION list 1 edges=142,85,868,553
PASS list counters
COUNTER save counts=[0, 0, 0, 0, 0] event=group_dispatch elapsed_us=7317927 dropped=0 run=1 whole=true rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
POSITION save 0 edges=142,85,868,553
POSITION save 1 edges=142,85,868,553
PASS save counters
COUNTER workspace counts=[0, 0, 0, 0, 0] event=group_dispatch elapsed_us=6004093 dropped=0 run=1 whole=true rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
POSITION workspace 0 edges=142,85,868,553
POSITION workspace 1 edges=142,85,868,553
PASS workspace counters
COUNTER child counts=[1, 15, 8, 1, 14] event=group_dispatch elapsed_us=5954722 dropped=0 run=1 whole=true rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
POSITION child 0 edges=0,0,512,727
POSITION child 1 edges=512,0,1024,727
PASS child counters
CLEAN WL08 matched_bytes=211205454
CLEAN WL08-R7-0102L files=155 bytes=602468549 remaining=0
~~~

## 客机批次 M

~~~text
COUNTER home counts=[0, 0, 0, 0, 0] event=group_dispatch elapsed_us=5016873 dropped=0 run=1 whole=true rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
POSITION home 0 edges=142,85,868,553
POSITION home 1 edges=142,85,868,553
PASS home counters
COUNTER workspace counts=[0, 0, 0, 0, 0] event=group_dispatch elapsed_us=6015832 dropped=0 run=1 whole=true rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
POSITION workspace 0 edges=142,85,868,553
POSITION workspace 1 edges=142,85,868,553
PASS workspace counters
WEB browser_version=92.0.902.67
FAIL software background line=106 not background
WEB browser_version=92.0.902.67
FAIL femtovg background line=106 not background
CLEAN WL08 matched_bytes=211211653
CLEAN WL08-R7-0102M files=136 bytes=214483730 remaining=0
~~~

## 客机批次 N

~~~text
WEB browser_version=92.0.902.67
PRE software launcher_exited=False visible=0
BACKGROUND software connected=True visible=0
event=group_dispatch elapsed_us=9509972 dropped=0 run=1 whole=true rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
PASS software background editor_edges=0,0,512,727
WEB browser_version=92.0.902.67
PRE femtovg launcher_exited=False visible=0
BACKGROUND femtovg connected=True visible=0
event=group_dispatch elapsed_us=9463373 dropped=0 run=1 whole=true rows=2 app_calls=0 folder_calls=0 url_calls=0 broker_calls=0 app_ok=0 folder_ok=0 url_ok=0
PASS femtovg background editor_edges=0,0,512,727
WL08 SUITES END
PRE-CLEAN free=32066457600
CLEAN WL08 matched_bytes=211206339
cache item=err.txt bytes=0
cache item=out.txt bytes=2371
cache item=result.log bytes=25547
cache item=runner.log bytes=0
CLEAN WL08-R7-0102N files=138 bytes=214494271 remaining=0
FINAL free=32490795008 WL08_dirs=1 editors=0
Left WL08
WL08 COMPLETE
~~~
