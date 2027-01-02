//! UI-thread owner of the single transient context menu.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
use slint::{CloseRequestResponse, ComponentHandle, Image, Model, PhysicalPosition, PhysicalSize};
use velo_slint::platform::windows::{
    context_menu as native,
    tray_overflow::{MenuKeys, TrayMenuRequest, TrayOverflow},
    window::NativeWindow,
};

use crate::{AppWindow, ContextMenuEntry, ContextMenuWindow, business};

#[cfg(test)]
mod tests;

pub(crate) mod application_action {
    pub const OPEN: i32 = 1;
    pub const OPEN_DIRECTORY: i32 = 2;
    pub const RUN_AS_ADMIN: i32 = 3;
    pub const TOGGLE_PIN: i32 = 4;
    pub const DISMISS_FREQUENT: i32 = 5;
    pub const BUILD_GROUP: i32 = 6;
    pub const EDIT_ALIAS: i32 = 7;
    pub const LAUNCH_ORIGINAL: i32 = 8;
    pub const EDIT_GROUP: i32 = 9;
    pub const RESTORE_LAYOUT: i32 = 10;
    pub const EDIT_LAYOUT: i32 = 11;
    pub const DELETE_GROUP: i32 = 12;
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<Session>>> = const { RefCell::new(None) };
    static CREATING: Cell<bool> = const { Cell::new(false) };
    static NEXT_TICKET: Cell<u64> = const { Cell::new(0) };
}

pub fn creating_window() -> bool {
    CREATING.get()
}

pub struct Entry(ContextMenuEntry);

impl Entry {
    pub fn new(action: i32, label: &str, icon: &str) -> Self {
        Self(ContextMenuEntry {
            action,
            label: label.into(),
            icon_key: icon.into(),
            enabled: true,
            separator_before: false,
            primary: false,
            destructive: false,
        })
    }

    pub fn disabled_if(mut self, disabled: bool) -> Self {
        self.0.enabled = !disabled;
        self
    }

    pub fn group_start(mut self) -> Self {
        self.0.separator_before = true;
        self
    }

    pub fn primary(mut self) -> Self {
        self.0.primary = true;
        self
    }

    pub fn destructive(mut self) -> Self {
        self.0.destructive = true;
        self
    }
}

pub struct Menu {
    name: String,
    subject: Option<(Image, String)>,
    entries: Vec<Entry>,
}

impl Menu {
    pub fn subject(title: &str, image: Image, fallback_icon: &str, entries: Vec<Entry>) -> Self {
        Self {
            name: title.into(),
            subject: Some((image, fallback_icon.into())),
            entries,
        }
    }

    pub fn group(
        group: &velo_slint::core::launch_groups::Group,
        pinned: bool,
        frequent: bool,
    ) -> Self {
        use application_action::*;
        use velo_slint::core::group_layout::{EligibilityReason, LayoutMode, layout_eligibility};
        let reason = layout_eligibility(group, LayoutMode::RestoreOnly)
            .err()
            .map(|why| match why {
                EligibilityReason::ContainsSubGroup => "含子组合",
                EligibilityReason::NoApplications => "无应用",
                EligibilityReason::NoLayout => "未记录",
                _ => "记录无效",
            });
        let layout = |action, name: &str, icon| {
            let label = reason.map_or_else(|| name.to_owned(), |why| format!("{name} · {why}"));
            Entry::new(action, &label, icon).disabled_if(reason.is_some())
        };
        let mut entries = vec![
            Entry::new(OPEN, "启动组合", "play").primary(),
            layout(RESTORE_LAYOUT, "仅恢复布局", "refresh"),
            layout(EDIT_LAYOUT, "编辑窗口布局", "apps"),
            Entry::new(EDIT_GROUP, "编辑组合", "edit").group_start(),
            if pinned {
                Entry::new(TOGGLE_PIN, "取消固定", "unpin")
            } else {
                Entry::new(TOGGLE_PIN, "固定到首页", "pin")
            },
        ];
        if frequent {
            entries.push(Entry::new(DISMISS_FREQUENT, "移出常用", "dismiss"));
        }
        entries.push(
            Entry::new(DELETE_GROUP, "删除组合", "delete")
                .group_start()
                .destructive(),
        );
        Self::subject(&group.name, Image::default(), "apps", entries)
    }

    pub fn utility(accessible_name: &str, entries: Vec<Entry>) -> Self {
        Self {
            name: accessible_name.into(),
            subject: None,
            entries,
        }
    }
}

pub struct Anchor {
    location: AnchorLocation,
    keyboard: bool,
    overflow: Option<TrayOverflow>,
}

enum AnchorLocation {
    Screen(Option<native::Anchor>),
    Control(f32, f32, f32, bool),
}

impl Anchor {
    pub fn cursor(_app: &AppWindow) -> Self {
        Self {
            location: AnchorLocation::Screen(native::Anchor::cursor()),
            keyboard: false,
            overflow: None,
        }
    }

    pub fn control(x: f32, y: f32, height: f32, align_right: bool) -> Self {
        Self {
            location: AnchorLocation::Control(x, y, height, align_right),
            keyboard: true,
            overflow: None,
        }
    }

    pub fn item(app: &AppWindow) -> Self {
        let id = app.get_selected_id();
        let control = if app.get_file_mode() {
            app.get_file_items()
                .iter()
                .position(|item| item.path == id)
                .map(|index| (4, index))
        } else {
            let sections = if app.get_is_home() {
                crate::business::visible_home_models(app)
                    .into_iter()
                    .enumerate()
                    .map(|(group, model)| (group as i32, model))
                    .collect()
            } else {
                vec![(3, app.get_result_items())]
            };
            sections.into_iter().find_map(|(group, model)| {
                model
                    .iter()
                    .position(|item| item.id == id)
                    .map(|index| (group, index))
            })
        };
        let bounds = control.map_or_else(
            || app.invoke_menu_item_bounds(-1, 0),
            |(group, index)| app.invoke_menu_item_bounds(group, index as i32),
        );
        Self {
            keyboard: true,
            ..Self::control(bounds.x, bounds.y, bounds.height, false)
        }
    }

    pub fn tray(request: TrayMenuRequest) -> Self {
        Self {
            location: AnchorLocation::Screen(Some(native::Anchor {
                bounds: request.bounds,
                alignment: native::Alignment::Tray,
            })),
            keyboard: true,
            overflow: request.overflow,
        }
    }

    fn resolve(self, owner: Option<NativeWindow>) -> Option<native::Anchor> {
        match self.location {
            AnchorLocation::Screen(anchor) => anchor,
            AnchorLocation::Control(x, y, height, right) => {
                native::Anchor::control(owner?, x, y, height, right)
            }
        }
    }
}

type Completion = Box<dyn FnOnce(i32)>;

struct Session {
    ticket: u64,
    app: slint::Weak<AppWindow>,
    view: ContextMenuWindow,
    completion: Cell<Option<Completion>>,
    native: Cell<Option<NativeWindow>>,
    launcher: Option<NativeWindow>,
    // The tray HWND can be foreground while the UI-loop request is queued.
    previous_foreground: isize,
    overflow_watch: slint::Timer,
    menu_keys: RefCell<Option<MenuKeys>>,
}

pub fn active_ticket() -> Option<u64> {
    CURRENT.with_borrow(|current| current.as_ref().map(|session| session.ticket))
}

pub(crate) fn choose_in_business_probe(action: i32) -> bool {
    let session = CURRENT.with_borrow(Clone::clone);
    let Some(session) = session else {
        return false;
    };
    if !session
        .view
        .get_entries()
        .iter()
        .any(|entry| entry.action == action && entry.enabled)
    {
        return false;
    }
    session.view.invoke_chosen(action);
    true
}

pub fn update_application_capabilities(ticket: u64, directory: bool, admin: bool) {
    let session = CURRENT.with_borrow(Clone::clone);
    let Some(session) = session.filter(|session| session.ticket == ticket) else {
        return;
    };
    let model = session.view.get_entries();
    for (index, mut entry) in model.iter().enumerate() {
        let enabled = match entry.action {
            application_action::OPEN_DIRECTORY => directory,
            application_action::RUN_AS_ADMIN => admin,
            _ => continue,
        };
        if entry.enabled != enabled {
            entry.enabled = enabled;
            model.set_row_data(index, entry);
        }
    }
}

impl Session {
    fn show(&self) -> bool {
        if let Err(error) = self.view.show() {
            velo_slint::diagnostic!("event=context_menu_error operation=show error={error}");
            self.finish(-1, true);
            return false;
        }
        true
    }

    fn watch_overflow(self: &Rc<Self>, panel: TrayOverflow, hwnd: NativeWindow) {
        match panel.route_keys(hwnd) {
            Ok(keys) => *self.menu_keys.borrow_mut() = keys,
            Err(error) => {
                velo_slint::diagnostic!("event=context_menu_error operation=keys error={error}")
            }
        }
        // A non-activating popup won't get Focused(false) when the user
        // leaves Explorer or clicks another icon inside the same flyout.
        let weak = Rc::downgrade(self);
        self.overflow_watch.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(30),
            move || {
                if panel.should_dismiss(hwnd)
                    && let Some(session) = weak.upgrade()
                {
                    session.finish(0, false);
                }
            },
        );
    }

    fn finish(&self, action: i32, restore: bool) {
        let Some(completion) = self.completion.take() else {
            return;
        };
        self.overflow_watch.stop();
        self.menu_keys.take();
        let restore_launcher = restore
            && (self.native.get().is_some_and(native::exact_foreground)
                || native::foreground() as isize == self.previous_foreground);
        self.view.set_presented(false);
        if let Err(error) = self.view.hide() {
            velo_slint::diagnostic!("event=context_menu_error operation=hide error={error}");
        }
        CURRENT.with_borrow_mut(|current| *current = None);
        let Some(app) = self.app.upgrade() else {
            return;
        };
        app.set_native_dialog_active(false);
        if restore_launcher && let Some(window) = self.launcher.filter(|window| window.visible()) {
            window.activate();
        }
        completion(action);
        if !app.get_native_dialog_active() {
            app.invoke_native_interaction_finished();
            if !app.get_lifecycle_enabled() {
                app.invoke_focus_input();
            }
        }
    }
}

fn finish_later(session: Weak<Session>, action: i32, restore: bool) {
    // Native activation and Slint callbacks can run while the adapter handles
    // an event. Close on the next turn so they finish before destroying it.
    slint::Timer::single_shot(Duration::ZERO, move || {
        if let Some(session) = session.upgrade() {
            session.finish(action, restore);
        }
    });
}

pub fn dismiss() {
    let session = CURRENT.with_borrow(Clone::clone);
    if let Some(session) = session {
        session.finish(0, false);
    }
}

pub fn open(
    app: &AppWindow,
    anchor: Anchor,
    menu: Menu,
    completion: impl FnOnce(i32) + 'static,
) -> bool {
    if app.get_native_dialog_active()
        || app.get_confirmation_open()
        || app.get_native_composing()
        || app.get_has_preedit()
        || CURRENT.with_borrow(Option::is_some)
    {
        return false;
    }
    let launcher = business::owner(app).map(NativeWindow::new);
    let keyboard = anchor.keyboard;
    let overflow = anchor.overflow;
    let Some(anchor) = anchor.resolve(launcher) else {
        return false;
    };
    let Some((work, dpi)) = anchor.monitor() else {
        return false;
    };
    let scale = dpi as f32 / 96.0;
    let px = move |dip: f32| (dip * scale).round() as i32;
    let attached = !matches!(anchor.alignment, native::Alignment::Tray);
    if overflow.is_some_and(|panel| !panel.active()) {
        return false;
    }

    CREATING.set(true);
    let view = ContextMenuWindow::new();
    CREATING.set(false);
    let view = match view {
        Ok(view) => view,
        Err(error) => {
            velo_slint::diagnostic!("event=context_menu_error operation=create error={error}");
            return false;
        }
    };
    view.set_dark(app.get_dark_theme());
    view.set_reduce_motion(app.get_reduce_motion());
    view.set_keyboard_open(keyboard);
    view.set_accessible_name(menu.name.as_str().into());
    if let Some((image, fallback)) = menu.subject {
        view.set_subject_title(menu.name.into());
        view.set_subject_image(image);
        view.set_subject_icon(fallback.into());
    }
    let entries = menu
        .entries
        .into_iter()
        .map(|entry| entry.0)
        .collect::<Vec<_>>();
    view.set_separator_count(
        entries
            .iter()
            .filter(|entry| entry.separator_before)
            .count() as i32,
    );
    view.set_entries(Rc::new(slint::VecModel::from(entries)).into());
    let weak_view = view.as_weak();
    view.on_next_enabled(move |start, step| {
        let Some(view) = weak_view.upgrade() else {
            return -1;
        };
        let rows = view.get_entries();
        let count = rows.row_count() as i32;
        (0..count)
            .map(|offset| (start + step * offset).rem_euclid(count))
            .find(|&index| rows.row_data(index as usize).is_some_and(|row| row.enabled))
            .unwrap_or(-1)
    });
    let max_surface = |pixels: i32| (pixels.max(1) as f32 / scale - 16.0).max(1.0);
    view.set_surface_max_width(max_surface(work.width));
    view.set_surface_max_height(max_surface(work.height));
    let (bounds, above) = native::place(
        anchor,
        work,
        (px(view.get_surface_width()), px(view.get_surface_height())),
        px(8.0),
        px(5.0),
    );
    let position = PhysicalPosition::new(bounds.x, bounds.y);
    let size = PhysicalSize::new(bounds.width as u32, bounds.height as u32);
    view.set_open_above(above);
    view.window().set_position(position);
    view.window().set_size(size);
    let session = Rc::new(Session {
        ticket: NEXT_TICKET.with(|ticket| {
            let next = ticket.get().wrapping_add(1);
            ticket.set(next);
            next
        }),
        app: app.as_weak(),
        view,
        completion: Cell::new(Some(Box::new(completion))),
        native: Cell::new(None),
        launcher: launcher.filter(|_| overflow.is_none()),
        overflow_watch: slint::Timer::default(),
        menu_keys: RefCell::new(None),
        previous_foreground: native::foreground() as isize,
    });
    let weak = Rc::downgrade(&session);
    session
        .view
        .on_chosen(move |action| finish_later(weak.clone(), action, true));
    let weak = Rc::downgrade(&session);
    session
        .view
        .on_dismissed(move || finish_later(weak.clone(), 0, true));
    let weak = Rc::downgrade(&session);
    session.view.window().on_close_requested(move || {
        finish_later(weak.clone(), 0, true);
        CloseRequestResponse::KeepWindowShown
    });
    let weak = Rc::downgrade(&session);
    session
        .view
        .window()
        .on_winit_window_event(move |_, event| {
            if overflow.is_none()
                && matches!(event, WindowEvent::Focused(false))
                && weak
                    .upgrade()
                    .is_some_and(|session| session.native.get().is_some())
            {
                let weak = weak.clone();
                slint::Timer::single_shot(Duration::ZERO, move || {
                    if let Some(session) = weak.upgrade()
                        && !session.native.get().is_some_and(native::exact_foreground)
                    {
                        session.finish(0, false);
                    }
                });
            }
            EventResult::Propagate
        });
    let was_presented = app.get_presented();
    app.set_native_dialog_active(true);
    if was_presented {
        app.invoke_suspend_input();
    }
    CURRENT.with_borrow_mut(|current| *current = Some(session.clone()));
    // Configure the frame and activation policy before the first visible paint.
    let weak = Rc::downgrade(&session);
    let started = slint::spawn_local(async move {
        let Some(session) = weak.upgrade() else {
            return;
        };
        let ready = session.view.window().winit_window().await;
        let weak = Rc::downgrade(&session);
        slint::Timer::single_shot(Duration::ZERO, move || {
            let Some(session) = weak.upgrade() else {
                return;
            };
            let hwnd = ready
                .ok()
                .and_then(|window| match window.window_handle().ok()?.as_raw() {
                    RawWindowHandle::Win32(handle) => Some(NativeWindow::new(handle.hwnd.get())),
                    _ => None,
                });
            let Some(hwnd) = hwnd else {
                session.finish(-1, true);
                return;
            };
            let foreground = native::foreground() as isize;
            if overflow.is_some_and(|panel| !panel.active())
                || (foreground != session.previous_foreground
                    && !native::exact_foreground(hwnd)
                    && !session.launcher.is_some_and(NativeWindow::active))
            {
                session.finish(0, false);
                return;
            }
            session.view.window().set_position(position);
            session.view.window().set_size(size);
            if let Err(error) = native::prepare(
                hwnd,
                session.launcher.filter(|_| attached),
                overflow.is_some(),
            ) {
                velo_slint::diagnostic!("event=context_menu_error operation=prepare error={error}");
                session.finish(-1, true);
                return;
            }
            let border = session.view.global::<crate::Theme>().get_window_border();
            session.view.set_draw_border(!hwnd.set_border_color([
                border.red(),
                border.green(),
                border.blue(),
            ]));
            session.native.set(Some(hwnd));
            if !session.show() {
                return;
            }
            if let Some(panel) = overflow {
                session.watch_overflow(panel, hwnd);
            }
            session.view.set_presented(true);
            if overflow.is_none() {
                hwnd.activate();
                if !native::exact_foreground(hwnd) {
                    session.finish(-1, false);
                    return;
                }
            }
            session.view.invoke_focus_menu();
        });
    });
    if let Err(error) = started {
        velo_slint::diagnostic!("event=context_menu_error operation=schedule error={error}");
        session.finish(-1, true);
    }
    true
}
