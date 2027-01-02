//! Desktop integration with a stand-in for the shell flyout. All events are
//! delivered to the test's own windows, without moving the system pointer.

use super::*;
use crate::interaction_probe::wait;
use slint::platform::{PointerEventButton, WindowEvent};
use slint::winit_030::winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
use std::time::Instant;
use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_HOME, VK_RETURN};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetClientRect, GetWindowLongPtrW, GetWindowRect, MA_NOACTIVATE, PostMessageW,
    SendMessageW, WM_KEYDOWN, WM_KEYUP, WM_MOUSEACTIVATE, WS_EX_NOACTIVATE, WindowFromPoint,
};

fn center(window: NativeWindow) -> POINT {
    let mut rect = RECT::default();
    // SAFETY: the test owns the window and the buffer.
    assert_ne!(unsafe { GetWindowRect(window.hwnd(), &mut rect) }, 0);
    POINT {
        x: (rect.left + rect.right) / 2,
        y: (rect.top + rect.bottom) / 2,
    }
}

fn menu_key(popup: NativeWindow, key: u16, scan: isize) {
    // Reproduce forwarded key messages on the test-owned popup alone.
    let flags = 1 | (scan << 16);
    unsafe {
        assert_ne!(PostMessageW(popup.hwnd(), WM_KEYDOWN, key.into(), flags), 0);
        assert_ne!(
            PostMessageW(popup.hwnd(), WM_KEYUP, key.into(), flags | 0xc000_0000),
            0
        );
    }
}

async fn wait_for<T>(operation: &str, mut observe: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(value) = observe() {
            return value;
        }
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "timed out waiting for {operation}"
        );
        wait(Duration::from_millis(10)).await;
    }
}

#[test]
#[ignore = "requires an interactive Windows desktop with foreground access"]
fn tray_overflow_menu_preserves_foreground_and_handles_input() {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(crate::RENDERER.into())
        .with_winit_window_attributes_hook(|attrs| {
            let attrs = attrs
                .with_visible(false)
                .with_resizable(false)
                .with_skip_taskbar(true);
            if creating_window() {
                attrs
                    .with_active(false)
                    .with_class_name("VeloSlintContextMenuWindow")
                    .with_decorations(false)
                    .with_transparent(false)
                    .with_corner_preference(CornerPreference::Round)
            } else {
                attrs.with_class_name("TopLevelWindowForOverflowXamlIsland")
            }
        })
        .select()
        .unwrap();
    let app = AppWindow::new().unwrap();
    app.set_reduce_motion(true);
    app.show().unwrap();
    slint::spawn_local(async move {
        let host = wait_for("flyout HWND", || {
            business::owner(&app).map(NativeWindow::new)
        })
        .await;
        host.activate();
        assert!(native::exact_foreground(host));
        let request = TrayMenuRequest::locate(None, center(host));
        assert!(request.overflow.is_some());
        for (step, expected) in [("click", 2), ("keyboard", 1), ("escape", 0), ("hide", 0)] {
            assert!(
                native::exact_foreground(host),
                "{step}: flyout lost foreground"
            );
            let result = Rc::new(Cell::new(None));
            let reply = result.clone();
            let menu = Menu::utility(
                "Velo",
                vec![
                    Entry::new(1, "打开 Velo", "open"),
                    Entry::new(2, "设置…", "settings"),
                ],
            );
            assert!(
                open(&app, Anchor::tray(request), menu, move |action| {
                    reply.set(Some(action));
                }),
                "{step}: menu request rejected"
            );
            {
                // Creating the FemtoVG surface can span several event-loop turns.
                let (session, popup) = wait_for(&format!("{step} popup"), || {
                    assert_eq!(
                        result.get(),
                        None,
                        "{step}: menu closed before it was ready"
                    );
                    let session = CURRENT.with_borrow(Clone::clone)?;
                    let popup = session.native.get()?;
                    Some((session, popup))
                })
                .await;
                assert!(popup.visible() && native::exact_foreground(host));
                assert!(session.menu_keys.borrow().is_some());
                // SAFETY: the test owns both HWNDs on this UI thread.
                unsafe {
                    assert_ne!(
                        GetWindowLongPtrW(popup.hwnd(), GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE,
                        0
                    );
                    assert_eq!(
                        SendMessageW(popup.hwnd(), WM_MOUSEACTIVATE, host.hwnd() as usize, 0),
                        MA_NOACTIVATE as isize
                    );
                    // The compositor shadow must not enlarge the interactive area.
                    let mut client = RECT::default();
                    assert_ne!(GetClientRect(popup.hwnd(), &mut client), 0);
                    let scale = session.view.window().scale_factor();
                    assert_eq!(
                        client.right,
                        (session.view.get_surface_width() * scale).round() as i32
                    );
                    assert_eq!(
                        client.bottom,
                        (session.view.get_surface_height() * scale).round() as i32
                    );
                    assert_eq!(WindowFromPoint(center(popup)), popup.hwnd());
                }
                let position = slint::LogicalPosition::new(70., 55.);
                let window = session.view.window();
                window.dispatch_event(WindowEvent::PointerMoved { position });
                wait(Duration::from_millis(100)).await;
                assert!(popup.visible() && native::exact_foreground(host));
                match step {
                    "click" => {
                        let button = PointerEventButton::Left;
                        window.dispatch_event(WindowEvent::PointerPressed { position, button });
                        window.dispatch_event(WindowEvent::PointerReleased { position, button });
                    }
                    "keyboard" => {
                        menu_key(popup, VK_HOME, 0x147);
                        menu_key(popup, VK_RETURN, 0x1c);
                    }
                    "escape" => menu_key(popup, VK_ESCAPE, 0x01),
                    _ => app.hide().unwrap(),
                }
            }
            let actual = wait_for(&format!("{step} completion"), || result.get()).await;
            assert_eq!(actual, expected, "{step}");
            assert!(active_ticket().is_none() && !app.get_native_dialog_active());
        }
        assert!(!request.overflow.unwrap().active());
        slint::quit_event_loop().unwrap();
    })
    .unwrap();
    slint::run_event_loop_until_quit().unwrap();
}

#[test]
fn wl07_group_actions_share_reasons_and_cannot_select_missing_or_nested_layouts() {
    use application_action::*;
    use velo_slint::core::launch_groups::{Group, Member, Target};
    let mut group = Group {
        members: vec![Member {
            app_id: "one".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    for reason in ["未记录", "含子组合"] {
        for frequent in [true, false] {
            let menu = Menu::group(&group, true, frequent);
            for action in [EDIT_LAYOUT, RESTORE_LAYOUT] {
                let row = menu.entries.iter().find(|e| e.0.action == action).unwrap();
                assert!(!row.0.enabled && row.0.label.contains(reason));
            }
            assert!(
                menu.entries
                    .iter()
                    .any(|e| e.0.action == EDIT_GROUP && e.0.enabled)
            );
        }
        group.members.push(Member {
            target: Target::SubGroup {
                group_id: "group:x".into(),
            },
            ..Default::default()
        });
    }
}
