//! Production visibility state and its UI-thread adapter. No product data or
//! filesystem access; the same Slint component/HWND survives every hide/show.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use velo_slint::platform::windows::window_switch::SwitchTicket;

use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::{
    event::KeyEvent,
    keyboard::{KeyCode, ModifiersState, PhysicalKey},
};
use slint::{CloseRequestResponse, ComponentHandle, Model};

use crate::measurement::{self, Observer};
use crate::platform::windows::{
    desktop, geometry,
    hotkey::{self, Key, Service},
    instance::Identity,
    window::NativeWindow,
};
use crate::{AppWindow, context_menu};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    None,
    Show,
    Hide,
    Record,
}

#[derive(Default)]
struct State {
    native_ready: bool,
    content_ready: bool,
    startup_complete: bool,
    startup_choice: Option<bool>,
    background: bool,
    hotkey_available: bool,
    tray_available: bool,
    visible: bool,
    closing: bool,
    recording: bool,
    quitting_for_update: bool,
    generation: u64,
}

impl State {
    fn complete_startup(&mut self) -> Action {
        if !self.native_ready || !self.content_ready || self.startup_complete || self.closing {
            return Action::None;
        }
        self.startup_complete = true;
        if self
            .startup_choice
            .unwrap_or(!self.background || !self.hotkey_available)
        {
            Action::Show
        } else {
            Action::Hide
        }
    }

    fn transition(&mut self, visible: bool) {
        self.startup_choice = Some(visible);
        self.visible = visible;
        self.generation += 1;
        if !visible {
            self.recording = false;
        }
    }

    fn focus_allowed(&self, generation: u64) -> bool {
        self.visible && !self.closing && self.generation == generation
    }

    fn tray(&self) -> Action {
        if self.closing {
            Action::None
        } else if self.visible {
            Action::Hide
        } else {
            Action::Show
        }
    }

    fn hotkey(&self, active: bool, fullscreen: bool, disable_fullscreen: bool) -> Action {
        if self.closing || !self.hotkey_available {
            Action::None
        } else if self.recording && self.visible && active {
            Action::Record
        } else if self.visible {
            Action::Hide
        } else if disable_fullscreen && fullscreen {
            Action::None
        } else {
            Action::Show
        }
    }

    fn double_tap_allowed(&self) -> bool {
        // A conflict registering the regular hotkey does not stop the listener.
        self.startup_complete && !self.visible && !self.closing
    }

    fn blur(
        &mut self,
        owned_foreground: bool,
        importing: bool,
        native_dialog: bool,
        keep_open_on_blur: bool,
    ) -> Action {
        if owned_foreground || native_dialog {
            return Action::None;
        }
        self.recording = false;
        if importing || keep_open_on_blur {
            return Action::None;
        }
        if !self.closing && self.visible && (self.hotkey_available || self.tray_available) {
            Action::Hide
        } else {
            Action::None
        }
    }
}

pub struct Controller {
    app: slint::Weak<AppWindow>,
    state: RefCell<State>,
    native: Cell<Option<NativeWindow>>,
    service: Option<Service>,
    double_tap: crate::platform::windows::double_tap::Client,
    desktop: Option<desktop::Service>,
    position: Cell<Option<geometry::LauncherPosition>>,
    layout_queued: Cell<bool>,
    current: Cell<Option<Key>>,
    modifiers: Cell<ModifiersState>,
    launch_generation: Cell<Option<u64>>,
    switch: RefCell<Option<Arc<SwitchTicket>>>,
    observer: Option<Observer>,
    diagnostics: bool,
}

impl Controller {
    pub fn connect(
        app: &AppWindow,
        background: bool,
        key: Key,
        await_configuration: bool,
        identity: &Identity,
        diagnostics: bool,
        observer: Option<Observer>,
    ) -> Rc<Self> {
        let weak = app.as_weak();
        let service = Service::start(move |event| {
            let text = match event {
                hotkey::Event::Pressed(key) => key.to_string(),
                hotkey::Event::Stopped => String::new(),
            };
            // One serialized event-loop queue; no task is spawned per key press.
            let _ = weak.upgrade_in_event_loop(move |app| app.invoke_global_hotkey(text.into()));
        });
        let (service, error) = match service {
            Ok(service) => (Some(service), None),
            Err(error) => (None, Some(error.to_string())),
        };
        let weak = app.as_weak();
        let double_tap = crate::platform::windows::double_tap::Client::new(move |event| {
            let _ = weak.upgrade_in_event_loop(move |app| {
                if event.current(app.get_disable_hotkey_fullscreen()) {
                    app.invoke_double_tap_triggered();
                }
            });
        });
        let weak = app.as_weak();
        let desktop = desktop::Service::start(identity, move |event| {
            let _ = weak.upgrade_in_event_loop(move |app| app.invoke_desktop_event(event as i32));
        });
        let desktop = match desktop {
            Ok(service) => Some(service),
            Err(error) => {
                app.set_platform_error(format!("托盘及实例唤起不可用: {error}").into());
                None
            }
        };
        let controller = Rc::new(Self {
            app: app.as_weak(),
            state: RefCell::new(State {
                background,
                content_ready: !await_configuration,
                ..Default::default()
            }),
            native: Cell::new(None),
            service,
            double_tap,
            desktop,
            position: Cell::new(None),
            layout_queued: Cell::new(false),
            current: Cell::new(None),
            modifiers: Cell::new(ModifiersState::empty()),
            launch_generation: Cell::new(None),
            switch: RefCell::default(),
            observer,
            diagnostics,
        });
        app.set_hotkey_draft(key.to_string().into());
        if let Some(error) = error {
            app.set_hotkey_error(format!("快捷键服务不可用: {error}").into());
        } else if !await_configuration {
            controller.apply_hotkey(&key.to_string());
        }
        let weak = Rc::downgrade(&controller);
        app.on_startup_configuration_ready(move |success| {
            let Some(controller) = weak.upgrade() else {
                return;
            };
            {
                let mut state = controller.state.borrow_mut();
                if state.content_ready {
                    return;
                }
                state.content_ready = true;
                // Failed data loading must remain reachable even if a fallback
                // chord happens to be available. Preserve later explicit hides.
                if !success && state.startup_choice.is_none() {
                    state.startup_choice = Some(true);
                }
            }
            controller.log("startup_configuration_ready", &format!("success={success}"));
            if !success {
                controller.apply_hotkey(&key.to_string());
            }
            controller.complete_startup();
        });
        let weak = Rc::downgrade(&controller);
        app.on_global_hotkey(move |text| {
            if let Some(controller) = weak.upgrade() {
                controller.global_hotkey(&text);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_double_tap_triggered(move || {
            if let Some(controller) = weak.upgrade() {
                controller.double_tap_hotkey();
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_desktop_event(move |event| {
            if let Some(controller) = weak.upgrade() {
                controller.desktop_event(event);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_layout_changed(move || {
            if let Some(controller) = weak.upgrade() {
                controller.queue_layout("content");
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_drag_requested(move || {
            if let Some(controller) = weak.upgrade()
                && let Some(app) = controller.app.upgrade()
            {
                app.invoke_ctrl_numbers_invalidated();
                let success = app
                    .window()
                    .with_winit_window(|window| window.drag_window().is_ok())
                    .unwrap_or(false);
                controller.log("window_drag", &format!("started={success}"));
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_hide_requested(move || {
            if let Some(controller) = weak.upgrade() {
                controller.hide("escape");
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_hotkey_apply(move |text| {
            if let Some(controller) = weak.upgrade() {
                controller.apply_hotkey(&text);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_hotkey_committed(move |text| {
            if let Some(controller) = weak.upgrade()
                && let Ok(key) = Key::parse(&text)
            {
                controller.current.set(Some(key));
                controller.state.borrow_mut().hotkey_available = true;
                if let Some(app) = controller.app.upgrade() {
                    app.set_hotkey_current(key.to_string().into());
                    app.set_hotkey_error("".into());
                }
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_hotkey_record(move |enabled| {
            if let Some(controller) = weak.upgrade() {
                controller.record(enabled);
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_native_interaction_finished(move || {
            if let Some(controller) = weak.upgrade() {
                if controller.state.borrow().quitting_for_update {
                    controller.quit();
                    return;
                }
                controller.focused(controller.native.get().is_some_and(NativeWindow::active));
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_launch_started(move |hide_immediately| {
            if let Some(controller) = weak.upgrade() {
                if hide_immediately {
                    controller.hide("launch");
                }
                controller
                    .launch_generation
                    .set(Some(controller.state.borrow().generation));
                if let Some(app) = controller.app.upgrade() {
                    app.set_native_dialog_active(true);
                    if !hide_immediately {
                        app.invoke_suspend_input();
                    }
                }
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_group_launch_submitted(move || {
            if let Some(controller) = weak.upgrade() {
                controller.hide("launch");
                if let Some(app) = controller.app.upgrade()
                    && !app.get_presented()
                {
                    app.invoke_clear_input();
                }
            }
        });
        let weak = Rc::downgrade(&controller);
        app.on_launch_finished(move |success| {
            let Some(controller) = weak.upgrade() else {
                return;
            };
            let Some(generation) = controller.launch_generation.take() else {
                return;
            };
            let Some(app) = controller.app.upgrade() else {
                return;
            };
            app.set_native_dialog_active(false);
            if controller.state.borrow().quitting_for_update {
                controller.quit();
                return;
            }
            let visible = {
                let state = controller.state.borrow();
                if state.generation != generation || state.closing {
                    return;
                }
                state.visible
            };
            match (success, visible) {
                (true, true) => {
                    app.invoke_clear_input();
                    controller.hide("launch");
                }
                (false, true) => controller.defer_focus(),
                (false, false) => controller.show("launch_failure"),
                (true, false) => {}
            }
        });
        let weak = Rc::downgrade(&controller);
        app.window().on_close_requested(move || {
            if let Some(controller) = weak.upgrade() {
                if let Some(app) = controller.app.upgrade()
                    && app.get_confirmation_open()
                {
                    app.invoke_confirmation_answered(false);
                    return CloseRequestResponse::KeepWindowShown;
                }
                controller.cancel_switch();
                let state = controller.state.borrow();
                let recording = state.recording;
                let recoverable = state.hotkey_available || state.tray_available;
                drop(state);
                let modal = controller
                    .app
                    .upgrade()
                    .is_some_and(|app| app.get_native_dialog_active());
                if recording || modal {
                    return CloseRequestResponse::KeepWindowShown;
                }
                if recoverable {
                    controller.hide("close");
                } else {
                    controller.quit();
                }
            }
            CloseRequestResponse::KeepWindowShown
        });
        let weak = Rc::downgrade(&controller);
        app.on_quit_requested(move || {
            if let Some(controller) = weak.upgrade() {
                if controller
                    .app
                    .upgrade()
                    .is_some_and(|app| app.get_update_handoff())
                {
                    controller.state.borrow_mut().quitting_for_update = true;
                }
                controller.quit();
            }
        });
        controller
    }

    fn log(&self, name: &str, fields: &str) {
        measurement::event(&self.observer, name, fields);
        if self.diagnostics {
            velo_slint::diagnostic!("event={name} {fields}");
        }
    }

    pub fn native_ready(self: &Rc<Self>, hwnd: isize) {
        self.native.set(Some(NativeWindow::new(hwnd)));
        if let Some(desktop) = &self.desktop {
            desktop.set_owner(hwnd);
        }
        {
            let mut state = self.state.borrow_mut();
            state.native_ready = true;
        }
        self.log(
            "lifecycle_ready",
            &format!(
                "native_visible={} content_ready={} background={} hotkey_available={}",
                self.native.get().unwrap().visible(),
                self.state.borrow().content_ready,
                self.state.borrow().background,
                self.state.borrow().hotkey_available
            ),
        );
        self.complete_startup();
    }

    fn complete_startup(self: &Rc<Self>) {
        let action = self.state.borrow_mut().complete_startup();
        match action {
            Action::Show => self.show("startup"),
            Action::Hide => self.hide("startup"),
            _ => return,
        }
        if let Some(app) = self.app.upgrade() {
            app.invoke_lifecycle_started();
        }
    }

    pub fn begin_switch(&self, app: &AppWindow, ticket: Arc<SwitchTicket>) {
        self.switch.replace(Some(ticket));
        app.invoke_ctrl_numbers_invalidated();
        app.invoke_launch_started(false);
    }

    fn cancel_switch(&self) {
        if let Some(ticket) = self.switch.take() {
            ticket.cancel();
            self.launch_generation.take();
            if let Some(app) = self.app.upgrade() {
                app.set_native_dialog_active(false);
            }
        }
    }

    // Switch failures never use the normal Shell failure path that can show
    // the launcher again. A late completion must not release a newer dialog.
    pub fn finish_switch(
        &self,
        app: &AppWindow,
        ticket: &Arc<SwitchTicket>,
        success: bool,
        manual: bool,
    ) -> bool {
        if !self
            .switch
            .borrow()
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, ticket))
        {
            return false;
        }
        self.switch.take();
        let generation = self.launch_generation.take();
        app.set_native_dialog_active(false);
        if ticket.cancelled() || !generation.is_some_and(|g| self.state.borrow().focus_allowed(g)) {
            return false;
        }
        if success {
            self.hide("launch");
            if !manual {
                app.invoke_clear_input();
            }
            return true;
        }
        if !self.native.get().is_some_and(NativeWindow::active) {
            return false;
        }
        app.invoke_focus_input();
        true
    }

    fn show(self: &Rc<Self>, reason: &str) {
        self.cancel_switch();
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if app.get_native_dialog_active() {
            return;
        }
        let was_visible = {
            let mut state = self.state.borrow_mut();
            if state.closing {
                return;
            }
            state.startup_choice = Some(true);
            if !state.native_ready || !state.content_ready {
                return;
            }
            let was_visible = state.visible;
            state.transition(true);
            was_visible
        };
        let target = if self.position.get().is_none() {
            geometry::LayoutTarget::FirstShow
        } else if !was_visible {
            geometry::LayoutTarget::Reveal {
                follow_cursor: app.get_show_on_cursor_monitor(),
            }
        } else {
            geometry::LayoutTarget::CurrentWindow
        };
        self.update_layout("show", target);
        app.set_presented(true);
        if let Err(error) = app.show() {
            self.state.borrow_mut().transition(false);
            app.set_presented(false);
            app.set_hotkey_error(format!("窗口显示失败: {error}").into());
            self.log("lifecycle_error", "operation=show");
            return;
        }
        if app.get_update_restarting() {
            // Slint may have pre-rendered while hidden. Request a visible paint
            // even when reduced motion disables the home entry animation.
            app.window().request_redraw();
        }
        if let Some(native) = self.native.get() {
            native.activate();
            // The first activation can precede Slint's native event routing.
            // Synchronize from the real foreground HWND and UI-thread focus,
            // rather than treating visibility or component focus as activation.
            let focused = native.focused();
            app.set_native_focused(focused);
            app.window()
                .dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(focused));
            self.log(
                "native_focus_sync",
                &format!("focused={focused} source=GetForegroundWindow+GetFocus"),
            );
        }
        if app.get_appearance_open() {
            app.invoke_show_appearance(true);
        } else {
            app.invoke_focus_input();
        }
        self.defer_focus();
        self.log(
            "lifecycle_shown",
            &format!(
                "reason={reason} generation={} native_active={} query_bytes={} appearance_open={}",
                self.state.borrow().generation,
                self.native.get().is_some_and(NativeWindow::active),
                app.get_input_text().len(),
                app.get_appearance_open()
            ),
        );
    }

    fn hide(&self, reason: &str) {
        self.cancel_switch();
        let Some(app) = self.app.upgrade() else {
            return;
        };
        app.invoke_ctrl_numbers_invalidated();
        if app.get_native_dialog_active() {
            return;
        }
        let mut state = self.state.borrow_mut();
        // A failed hotkey and failed tray must never strand the only window.
        if !state.hotkey_available && !state.tray_available && reason != "startup" {
            return;
        }
        if state.closing {
            return;
        }
        state.transition(false);
        let generation = state.generation;
        drop(state);
        self.record(false);
        app.set_presented(false);
        app.invoke_group_interaction_left();
        app.invoke_show_import(false);
        app.set_drop_hovering(false);
        app.set_native_focused(false);
        app.set_native_composing(false);
        app.invoke_suspend_input();
        if app.hide().is_err() {
            self.log("lifecycle_error", "operation=hide");
        }
        self.log(
            "lifecycle_hidden",
            &format!("reason={reason} generation={generation}"),
        );
    }

    pub fn defer_focus(self: &Rc<Self>) {
        let generation = self.state.borrow().generation;
        let weak = Rc::downgrade(self);
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if let Some(controller) = weak.upgrade() {
                let state = controller.state.borrow();
                let allowed = state.focus_allowed(generation);
                drop(state);
                if allowed
                    && controller
                        .native
                        .get()
                        .is_some_and(|native| native.visible() && native.active())
                    && let Some(app) = controller.app.upgrade()
                {
                    app.invoke_focus_input();
                }
            }
        });
    }

    pub fn focused(self: &Rc<Self>, focused: bool) {
        if focused {
            self.defer_focus();
            return;
        }
        // A successful transfer can deactivate us before the worker returns.
        if !self.switch.borrow().as_ref().is_some_and(|ticket| {
            self.native
                .get()
                .is_some_and(|window| ticket.awaiting_transfer(window.hwnd() as isize))
        }) {
            self.cancel_switch();
        }
        // Explorer can deactivate us before its tray thread sends mouse down.
        // Snapshot this click before the normal blur path hides the owner.
        if self
            .desktop
            .as_ref()
            .is_some_and(|desktop| desktop.preserve_press_before_blur(self.state.borrow().visible))
        {
            self.log("tray_press_preserved", "before=blur");
        }
        // Native activation/ownership settles after Focused(false). A single
        // queued check handles owned popups without blanket IME/blur immunity.
        let generation = self.state.borrow().generation;
        let weak = Rc::downgrade(self);
        slint::Timer::single_shot(std::time::Duration::from_millis(30), move || {
            let Some(controller) = weak.upgrade() else {
                return;
            };
            if controller.state.borrow().generation != generation {
                return;
            }
            let owned = controller.native.get().is_some_and(NativeWindow::active)
                || controller
                    .desktop
                    .as_ref()
                    .is_some_and(desktop::Service::menu_pending);
            let Some(app) = controller.app.upgrade() else {
                return;
            };
            let importing = app.get_import_open() || app.get_groups_open();
            let modal = app.get_native_dialog_active();
            // Do not let the new progress HWND hide Settings before its first paint.
            let keep_open = app.get_keep_open_on_blur() || app.get_update_handoff();
            let action = controller
                .state
                .borrow_mut()
                .blur(owned, importing, modal, keep_open);
            controller.log(
                "lifecycle_blur_check",
                &format!("owned_foreground={owned} importing={importing} native_dialog={modal} keep_open={keep_open} action={action:?}"),
            );
            if !owned {
                controller.record(false);
            }
            if action == Action::Hide {
                controller.hide("blur");
            }
        });
    }

    fn global_hotkey(self: &Rc<Self>, text: &str) {
        if self.state.borrow().closing {
            return;
        }
        if text.is_empty() {
            self.state.borrow_mut().hotkey_available = false;
            self.current.set(None);
            if let Some(app) = self.app.upgrade() {
                app.set_hotkey_error("快捷键服务已停止，请重新启动。".into());
            }
            self.show("hotkey_failure");
            return;
        }
        if Key::parse(text).ok() != self.current.get() {
            return;
        }
        let native = self.native.get();
        let Some(app) = self.app.upgrade() else {
            return;
        };
        self.cancel_switch();
        if app.get_native_dialog_active() {
            self.log("global_hotkey", "action=None native_dialog=true");
            return;
        }
        if app.get_workspace_recording() {
            app.invoke_workspace_recorded_chord(text.into());
            return;
        }
        let action = self.state.borrow().hotkey(
            native.is_some_and(NativeWindow::active),
            native.is_some_and(NativeWindow::foreground_fullscreen),
            app.get_disable_hotkey_fullscreen(),
        );
        self.log("global_hotkey", &format!("action={action:?}"));
        match action {
            Action::Show => self.show("hotkey"),
            Action::Hide => self.hide("hotkey"),
            Action::Record => {
                app.set_hotkey_draft(text.into());
                self.record(false);
            }
            Action::None => {}
        }
    }

    fn double_tap_hotkey(self: &Rc<Self>) {
        if !self.state.borrow().double_tap_allowed() || self.native.get().is_none() {
            return;
        }
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if app.get_native_dialog_active()
            || app.get_native_composing()
            || app.get_has_preedit()
            || app.get_workspace_recording()
        {
            return;
        }
        self.cancel_switch();
        self.log("double_tap", "action=Show");
        self.show("double_tap");
    }

    fn desktop_event(self: &Rc<Self>, event: i32) {
        if self.state.borrow().closing {
            return;
        }
        if [
            desktop::Event::Open,
            desktop::Event::Toggle,
            desktop::Event::Hide,
            desktop::Event::SecondInstance,
            desktop::Event::Settings,
            desktop::Event::Quit,
        ]
        .iter()
        .any(|action| *action as i32 == event)
        {
            self.cancel_switch();
            if self
                .app
                .upgrade()
                .is_some_and(|app| app.get_native_dialog_active())
            {
                self.log(
                    "desktop_event_deferred",
                    &format!("action={event} native_dialog=true"),
                );
                return;
            }
        }
        self.log("desktop_event", &format!("action={event}"));
        match event {
            n if n == desktop::Event::Open as i32 => self.show("tray"),
            n if n == desktop::Event::Hide as i32 => self.hide("tray"),
            n if n == desktop::Event::Toggle as i32 => {
                let action = self.state.borrow().tray();
                match action {
                    Action::Show => self.show("tray"),
                    Action::Hide => self.hide("tray"),
                    _ => {}
                }
            }
            n if n == desktop::Event::SecondInstance as i32 => self.show("second_instance"),
            n if n == desktop::Event::Settings as i32 => {
                if let Some(app) = self.app.upgrade() {
                    app.invoke_show_appearance(true);
                }
                self.show("tray_settings");
            }
            n if n == desktop::Event::Quit as i32 => self.quit(),
            n if n == desktop::Event::TrayRestored as i32 => {
                self.state.borrow_mut().tray_available = true;
                if let Some(app) = self.app.upgrade() {
                    app.set_platform_error("".into());
                }
            }
            n if n == desktop::Event::TrayUnavailable as i32 => {
                self.state.borrow_mut().tray_available = false;
                if let Some(app) = self.app.upgrade() {
                    app.set_platform_error("托盘暂时不可用，请使用快捷键或重新启动。".into());
                }
                if !self.state.borrow().hotkey_available {
                    self.show("tray_failure");
                }
            }
            n if n == desktop::Event::EnvironmentChanged as i32 => {
                context_menu::dismiss();
                if let Some(app) = self.app.upgrade() {
                    app.invoke_environment_changed();
                    app.invoke_workspace_environment_changed();
                }
                self.queue_layout("display_or_resume")
            }
            n if n == desktop::Event::MenuRequested as i32 => self.tray_menu(),
            _ => {}
        }
    }

    fn tray_menu(self: &Rc<Self>) {
        let Some(anchor) = self
            .desktop
            .as_ref()
            .and_then(desktop::Service::take_menu_request)
        else {
            return;
        };
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let menu = context_menu::Menu::subject(
            &format!("Velo  ·  {}", crate::ui::memory_label()),
            slint::Image::default(),
            "info",
            vec![
                context_menu::Entry::new(desktop::Event::Open as i32, "打开 Velo", "open")
                    .primary(),
                context_menu::Entry::new(desktop::Event::Settings as i32, "设置…", "settings"),
                context_menu::Entry::new(desktop::Event::Quit as i32, "退出", "power")
                    .group_start()
                    .destructive(),
            ],
        );
        let weak = Rc::downgrade(self);
        if !context_menu::open(
            &app,
            context_menu::Anchor::tray(anchor),
            menu,
            move |action| {
                if action > 0
                    && let Some(controller) = weak.upgrade()
                {
                    controller.desktop_event(action);
                }
            },
        ) && !app.get_native_dialog_active()
        {
            self.focused(false);
        }
    }

    pub fn queue_layout(self: &Rc<Self>, reason: &'static str) {
        if self.layout_queued.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        // Run after winit/Slint have consumed ScaleFactorChanged/Resized.
        let moving = self.native.get().is_some_and(NativeWindow::moving);
        let delay = if moving {
            std::time::Duration::from_millis(50)
        } else {
            std::time::Duration::ZERO
        };
        slint::Timer::single_shot(delay, move || {
            if let Some(controller) = weak.upgrade() {
                controller.layout_queued.set(false);
                // Do not clamp a window back to the old monitor mid-drag.
                if controller.native.get().is_some_and(NativeWindow::moving) {
                    controller.queue_layout("drag_completed");
                    return;
                }
                if controller.position.get().is_some() && !controller.state.borrow().closing {
                    controller.update_layout(reason, geometry::LayoutTarget::CurrentWindow);
                }
            }
        });
    }

    fn update_layout(&self, reason: &str, target: geometry::LayoutTarget) {
        let (Some(native), Some(app)) = (self.native.get(), self.app.upgrade()) else {
            return;
        };
        let layout_editing = app.get_layout_editing();
        let settings = app.get_appearance_open();
        let editor = app.get_import_open() || app.get_groups_open();
        let compact = app.get_search_only_home() && !settings && !editor;
        let header_height = app.get_launcher_header_height().ceil() as i32;
        let automatic = if app.get_home_has_modules() {
            geometry::AutomaticPlacement::WithModules
        } else {
            geometry::AutomaticPlacement::SearchOnly { header_height }
        };
        // Leave room for the settings frame around a full-width launcher preview.
        let launcher_width = app.get_default_viewport_width() as i32;
        let page_width = launcher_width
            + if layout_editing {
                2 * app.get_layout_preview_inset().round() as i32
            } else {
                0
            };
        let heights_for_width = |width| {
            let min_height = if compact { header_height } else { 160 }
                .max(app.get_confirmation_minimum_height().ceil() as i32)
                .max(app.get_alias_minimum_height().ceil() as i32);
            let max_height = if layout_editing { 900 } else { 720 };
            let height = if layout_editing {
                app.invoke_layout_height_for_width(width).ceil() as i32
            } else if app.get_is_home() && !app.get_file_mode() && !settings && !editor {
                (app.invoke_home_height_for_width(width).ceil() as i32).min(660)
            } else if app.get_file_mode() && !settings && !editor {
                if app.get_file_loading() {
                    // Keep the window steady while replacing asynchronous results.
                    app.get_viewport_height().round() as i32
                } else {
                    156 + (app.get_file_items().row_count().max(1) * 58) as i32
                }
            } else if !app.get_is_home() && !settings && !editor && app.get_grid_results() {
                let columns = app.invoke_columns_for_width(width);
                156 + (app.invoke_result_grid_content_height(columns) as i32).max(160)
            } else {
                geometry::content_height(settings, editor, app.get_result_items().row_count())
            };
            (height.clamp(min_height, max_height), min_height)
        };
        let Some((layout, position)) = geometry::layout(
            native,
            (launcher_width, page_width),
            heights_for_width,
            target,
            self.position.get(),
            automatic,
        ) else {
            self.log("geometry_error", "operation=monitor_layout");
            return;
        };
        let bounds = layout.bounds;
        let scale = layout.dpi as f32 / 96.0;
        let width = bounds.width as f32 / scale;
        let height = bounds.height as f32 / scale;
        if app.get_confirmation_open() {
            // Slint may paint a Software frame before Winit delivers Resized.
            // Reveal the panel when its actual height reaches the work-area-clamped target.
            app.set_confirmation_layout_height(height);
        }
        if app.get_alias_open() {
            app.set_alias_layout_height(height.min(app.get_alias_minimum_height()));
        }
        let changed = (app.get_viewport_width() - width).abs() > 0.1
            || (app.get_viewport_height() - height).abs() > 0.1;
        if changed {
            app.set_viewport_width(width);
            app.set_viewport_height(height);
            app.window().set_size(slint::PhysicalSize::new(
                bounds.width as u32,
                bounds.height as u32,
            ));
        }
        let result = geometry::apply_layout(native, layout);
        let applied = result.is_ok();
        match result {
            Ok(()) => self.position.set(Some(position)),
            Err(error) => self.log(
                "geometry_error",
                &format!("operation=placement error={error}"),
            ),
        }
        if changed || reason == "show" || reason == "display_or_resume" || reason == "dpi" {
            self.log("window_layout", &format!("reason={reason} applied={applied} dpi={} x={} y={} physical_width={} physical_height={} logical_width={width:.1} logical_height={height:.1} work_x={} work_y={} work_width={} work_height={}", layout.dpi, bounds.x, bounds.y, bounds.width, bounds.height, layout.work.x, layout.work.y, layout.work.width, layout.work.height));
        }
    }

    fn apply_hotkey(&self, text: &str) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        self.record(false);
        let outcome = Key::parse(text).and_then(|key| {
            self.service.as_ref().ok_or("快捷键服务不可用")?.bind(key)?;
            self.current.set(Some(key));
            self.state.borrow_mut().hotkey_available = true;
            app.set_hotkey_current(key.to_string().into());
            app.set_hotkey_draft(key.to_string().into());
            Ok(())
        });
        app.set_hotkey_error(outcome.as_ref().err().map_or("", String::as_str).into());
        self.log(
            "hotkey_bind",
            &format!(
                "success={} previous_retained={}",
                outcome.is_ok(),
                outcome.is_err() && self.current.get().is_some()
            ),
        );
    }

    pub fn hotkey_client(&self) -> Option<hotkey::Client> {
        self.service.as_ref().map(Service::client)
    }

    pub fn double_tap_client(&self) -> crate::platform::windows::double_tap::Client {
        self.double_tap.clone()
    }

    fn record(&self, enabled: bool) {
        let enabled = enabled
            && self.state.borrow().visible
            && self.native.get().is_some_and(NativeWindow::active);
        let changed = self.state.borrow().recording != enabled;
        self.state.borrow_mut().recording = enabled;
        if let Some(app) = self.app.upgrade() {
            app.set_hotkey_recording(enabled);
        }
        if changed {
            self.log("hotkey_recording", &format!("enabled={enabled}"));
        }
    }

    pub fn modifiers(&self, modifiers: ModifiersState) {
        self.modifiers.set(modifiers);
    }

    pub fn record_key(&self, event: &KeyEvent) -> bool {
        if !self.state.borrow().recording {
            return false;
        }
        if !event.state.is_pressed() || event.repeat {
            return true;
        }
        let Some(app) = self.app.upgrade() else {
            return true;
        };
        if app.get_native_composing() || app.get_has_preedit() {
            return false;
        }
        let PhysicalKey::Code(code) = event.physical_key else {
            return true;
        };
        if code == KeyCode::Escape {
            self.record(false);
            return true;
        }
        let Some(virtual_key) = virtual_key(code) else {
            return true;
        };
        let modifiers = self.modifiers.get();
        let flags = u32::from(modifiers.alt_key())
            | u32::from(modifiers.control_key()) << 1
            | u32::from(modifiers.shift_key()) << 2
            | u32::from(modifiers.super_key()) << 3;
        if let Some(key) = Key::from_native(virtual_key, flags) {
            app.set_hotkey_draft(key.to_string().into());
            self.record(false);
        }
        true
    }

    pub fn quit(&self) {
        self.cancel_switch();
        if self
            .app
            .upgrade()
            .is_some_and(|app| app.get_native_dialog_active())
        {
            self.log("lifecycle_quit_deferred", "native_dialog=true");
            return;
        }
        self.state.borrow_mut().closing = true;
        if let Some(app) = self.app.upgrade() {
            if self.state.borrow().quitting_for_update
                && app.get_presented()
                && !app.get_reduce_motion()
                && let Some(native) = self.native.get()
            {
                native.fade_out();
            }
            app.set_presented(false);
            app.invoke_suspend_input();
        }
        self.log("lifecycle_quit", "");
        let _ = slint::quit_event_loop();
    }
}

pub(crate) fn virtual_key(code: KeyCode) -> Option<u32> {
    let raw = code as u32;
    Some(match code {
        KeyCode::Space => 0x20,
        KeyCode::Enter | KeyCode::NumpadEnter => 0x0d,
        KeyCode::Tab => 9,
        _ if (KeyCode::KeyA as u32..=KeyCode::KeyZ as u32).contains(&raw) => {
            0x41 + raw - KeyCode::KeyA as u32
        }
        _ if (KeyCode::Digit0 as u32..=KeyCode::Digit9 as u32).contains(&raw) => {
            0x30 + raw - KeyCode::Digit0 as u32
        }
        _ if (KeyCode::F1 as u32..=KeyCode::F24 as u32).contains(&raw) => {
            0x70 + raw - KeyCode::F1 as u32
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_waits_for_both_lifecycles_and_only_runs_once() {
        for native_first in [false, true] {
            let mut state = State::default();
            if native_first {
                state.native_ready = true;
            } else {
                state.content_ready = true;
            }
            assert_eq!(state.complete_startup(), Action::None);
            state.native_ready = true;
            state.content_ready = true;
            assert_eq!(state.complete_startup(), Action::Show);
            state.transition(false);
            assert_eq!(state.complete_startup(), Action::None);
            assert!(!state.visible);
        }
    }

    #[test]
    fn background_requires_recovery_and_respects_explicit_startup_actions() {
        for available in [false, true] {
            let mut state = State {
                background: true,
                native_ready: true,
                content_ready: true,
                hotkey_available: available,
                ..Default::default()
            };
            assert_eq!(
                state.complete_startup(),
                if available {
                    Action::Hide
                } else {
                    Action::Show
                }
            );
        }
        for choice in [false, true] {
            let mut state = State {
                background: true,
                startup_choice: Some(choice),
                native_ready: true,
                content_ready: true,
                ..Default::default()
            };
            assert_eq!(
                state.complete_startup(),
                if choice { Action::Show } else { Action::Hide }
            );
        }
    }

    #[test]
    fn hotkey_recording_fullscreen_order_and_blur_follow_the_window_contract() {
        let mut state = State {
            visible: true,
            recording: true,
            hotkey_available: true,
            ..Default::default()
        };
        assert_eq!(state.hotkey(true, true, true), Action::Record);
        assert_eq!(state.blur(true, false, false, false), Action::None);
        assert!(state.recording);
        assert_eq!(state.blur(false, false, false, false), Action::Hide);
        assert!(!state.recording);
        state.transition(false);
        let hidden_generation = state.generation;
        assert_eq!(state.hotkey(false, true, true), Action::None);
        assert_eq!(state.hotkey(false, true, false), Action::Show);
        for _ in 0..20 {
            assert_eq!(state.hotkey(false, false, true), Action::Show);
            state.transition(true);
            assert_eq!(state.hotkey(true, false, true), Action::Hide);
            state.transition(false);
        }
        assert!(!state.visible && state.generation > hidden_generation);
        state.hotkey_available = false;
        state.visible = true;
        assert_eq!(state.blur(false, false, false, false), Action::None);
        state.closing = true;
        assert_eq!(state.complete_startup(), Action::None);
        assert_eq!(state.hotkey(true, false, false), Action::None);
    }

    #[test]
    fn double_tap_only_shows_a_hidden_launcher_even_when_the_hotkey_is_taken() {
        let mut state = State {
            native_ready: true,
            content_ready: true,
            tray_available: true,
            ..Default::default()
        };
        assert!(!state.double_tap_allowed());
        assert_eq!(state.complete_startup(), Action::Show);
        state.transition(true);
        assert!(!state.double_tap_allowed());
        state.transition(false);
        assert_eq!(state.hotkey(false, false, false), Action::None);
        assert!(state.double_tap_allowed());
        state.closing = true;
        assert!(!state.double_tap_allowed());
    }

    #[test]
    fn late_focus_and_startup_cannot_reactivate_a_dismissed_window() {
        let mut state = State {
            native_ready: true,
            content_ready: true,
            ..Default::default()
        };
        assert_eq!(state.complete_startup(), Action::Show);
        state.transition(true);
        let first_show = state.generation;
        assert!(state.focus_allowed(first_show));
        state.transition(false);
        assert!(!state.focus_allowed(first_show));
        assert_eq!(state.complete_startup(), Action::None);
        state.transition(true);
        assert!(!state.focus_allowed(first_show));
        assert!(state.focus_allowed(state.generation));
        state.closing = true;
        assert!(!state.focus_allowed(state.generation));
    }

    #[test]
    fn tray_is_a_recovery_route_after_hotkey_failure_but_not_after_both_fail() {
        let mut state = State {
            visible: true,
            tray_available: true,
            ..Default::default()
        };
        assert_eq!(state.blur(false, false, false, false), Action::Hide);
        state.tray_available = false;
        assert_eq!(state.blur(false, false, false, false), Action::None);
        state.tray_available = true;
        assert_eq!(state.blur(true, false, false, false), Action::None);
    }

    #[test]
    fn tray_toggles_visibility_without_a_hotkey_and_invalidates_late_focus() {
        let mut state = State::default();
        for _ in 0..3 {
            assert_eq!(state.tray(), Action::Show);
            state.transition(true);
            let generation = state.generation;
            state.recording = true;
            assert_eq!(state.tray(), Action::Hide);
            state.transition(false);
            assert!(!state.recording);
            assert!(!state.focus_allowed(generation));
        }
        state.closing = true;
        assert_eq!(state.tray(), Action::None);
    }

    #[test]
    fn import_and_owned_modal_have_scoped_blur_protection() {
        let mut state = State {
            visible: true,
            hotkey_available: true,
            recording: true,
            ..Default::default()
        };
        assert_eq!(state.blur(false, true, false, false), Action::None);
        assert!(!state.recording);
        assert_eq!(state.blur(false, false, true, false), Action::None);
        assert_eq!(state.blur(true, false, false, false), Action::None);
        assert_eq!(state.blur(false, false, false, false), Action::Hide);
        state.transition(false);
        assert_eq!(state.blur(false, true, false, false), Action::None);
        assert!(!state.visible);
    }

    #[test]
    fn keeping_the_launcher_open_on_blur_still_allows_explicit_hide() {
        let mut state = State {
            visible: true,
            hotkey_available: true,
            tray_available: true,
            recording: true,
            ..Default::default()
        };
        assert_eq!(state.blur(false, false, false, true), Action::None);
        assert!(state.visible && !state.recording);
        assert_eq!(state.hotkey(false, false, false), Action::Hide);
        assert_eq!(state.tray(), Action::Hide);
        assert_eq!(state.blur(false, false, false, false), Action::Hide);
    }
}
