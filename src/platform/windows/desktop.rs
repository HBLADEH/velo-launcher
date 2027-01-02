//! One blocking Win32 message loop owns the tray and instance activation
//! endpoint. Tray menu requests are delivered to the UI thread.

use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    MONITOR_DEFAULTTONEAREST, MonitorFromPoint, MonitorFromWindow,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetSystemMetricsForDpi,
    SetThreadDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::{
    geometry,
    instance::{self, Identity, wide},
    tray_overflow::TrayMenuRequest,
};

const TRAY_MESSAGE: u32 = WM_APP + 20;
const OWNER_MESSAGE: u32 = WM_APP + 21;
const RETRY_TIMER: usize = 1;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1; // Shell's keyboard activation notification.
const ICON: &[u8] = include_bytes!("../../../ui/assets/velo.ico");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Event {
    Open = 1,
    Settings = 2,
    Quit = 3,
    MenuRequested = 4,
    EnvironmentChanged = 5,
    TrayRestored = 6,
    TrayUnavailable = 7,
    SecondInstance = 8,
    Toggle = 9,
    Hide = 10,
}

#[derive(Default)]
struct TrayPress {
    visible: Option<bool>,
    received_down: bool,
}

impl TrayPress {
    fn before_blur(&mut self, visible: bool) {
        if self.visible.is_none() {
            self.visible = Some(visible);
            self.received_down = false;
        }
    }

    fn down(&mut self, visible: Option<bool>) {
        // Focus loss can arrive on the UI thread before Explorer posts the
        // mouse-down callback. Keep that earlier snapshot for this gesture.
        // A new down replaces an unfinished previous press.
        if self.received_down || self.visible.is_none() {
            self.visible = visible;
        }
        self.received_down = true;
    }

    fn select(&mut self) -> Event {
        self.received_down = false;
        match self.visible.take() {
            Some(true) => Event::Hide,
            Some(false) => Event::Open,
            None => Event::Toggle,
        }
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

struct Context {
    callback: Box<dyn Fn(Event)>,
    icon: Cell<HICON>,
    added: Cell<bool>,
    retries: Cell<u32>,
    press: Arc<Mutex<TrayPress>>,
    menu_request: Arc<Mutex<Option<TrayMenuRequest>>>,
    taskbar_created: u32,
    activate: u32,
}

impl Context {
    fn notify_data(&self, hwnd: HWND) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        }
    }

    fn icon_size(&self, hwnd: HWND) -> i32 {
        let monitor = if let Some(rect) = tray_icon_rect(hwnd) {
            unsafe {
                MonitorFromPoint(
                    POINT {
                        x: (rect.left + rect.right) / 2,
                        y: (rect.top + rect.bottom) / 2,
                    },
                    MONITOR_DEFAULTTONEAREST,
                )
            }
        } else {
            let taskbar = unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), null()) };
            unsafe { MonitorFromWindow(taskbar, MONITOR_DEFAULTTONEAREST) }
        };
        unsafe { GetSystemMetricsForDpi(SM_CXSMICON, geometry::monitor_dpi(monitor)) }.max(16)
    }

    fn refresh_icon(&self, hwnd: HWND) -> bool {
        let size = self.icon_size(hwnd);
        let Ok(icon) = create_icon(size) else {
            return false;
        };
        let mut data = self.notify_data(hwnd);
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = TRAY_MESSAGE;
        data.hIcon = icon;
        for (target, source) in data.szTip.iter_mut().zip(wide("Velo")) {
            *target = source;
        }
        let operation = if self.added.get() {
            NIM_MODIFY
        } else {
            NIM_ADD
        };
        if unsafe { Shell_NotifyIconW(operation, &data) } == 0 {
            unsafe { DestroyIcon(icon) };
            return false;
        }
        let old = self.icon.replace(icon);
        if !old.is_null() {
            unsafe { DestroyIcon(old) };
        }
        self.added.set(true);
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        unsafe {
            Shell_NotifyIconW(NIM_SETVERSION, &data);
            KillTimer(hwnd, RETRY_TIMER);
        }
        crate::diagnostic!("event=tray_icon registered=true physical_size={size}");
        true
    }

    fn recover(&self, hwnd: HWND) {
        if self.refresh_icon(hwnd) {
            (self.callback)(Event::TrayRestored);
        } else {
            (self.callback)(Event::TrayUnavailable);
            self.retries.set(0);
            // Explorer may broadcast before its notification area is ready.
            // Only recovery uses a timer, capped at ten retries.
            unsafe { SetTimer(hwnd, RETRY_TIMER, 1000, None) };
        }
    }

    fn remove_icon(&self, hwnd: HWND) {
        if let Ok(mut press) = self.press.lock() {
            press.clear();
        }
        if let Ok(mut menu_request) = self.menu_request.lock() {
            menu_request.take();
        }
        unsafe {
            KillTimer(hwnd, RETRY_TIMER);
            Shell_NotifyIconW(NIM_DELETE, &self.notify_data(hwnd));
            let old = self.icon.replace(null_mut());
            if !old.is_null() {
                DestroyIcon(old);
            }
        }
        self.added.set(false);
    }

    fn request_menu(&self, hwnd: HWND, coordinates: WPARAM) {
        let Some(anchor) = tray_menu_anchor(hwnd, coordinates) else {
            crate::diagnostic!("event=tray_menu_anchor_unavailable");
            return;
        };
        let Ok(mut pending) = self.menu_request.lock() else {
            crate::diagnostic!("event=tray_menu_request_unavailable");
            return;
        };
        // One queued notification carries the latest invocation point.
        let notify = pending.replace(anchor).is_none();
        drop(pending);
        if notify {
            // Taking the foreground here deactivates Explorer's overflow
            // flyout before the UI thread can show a non-activating menu.
            if anchor.overflow.is_none() {
                // SAFETY: The shell callback runs on the tray HWND's owner thread.
                unsafe { SetForegroundWindow(hwnd) };
            }
            (self.callback)(Event::MenuRequested);
        }
    }
}

fn tray_icon_rect(hwnd: HWND) -> Option<RECT> {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    let mut rect = RECT::default();
    // SAFETY: Both shell structures are valid for the duration of the call.
    (unsafe { Shell_NotifyIconGetRect(&id, &mut rect) } >= 0).then_some(rect)
}

fn tray_menu_anchor(hwnd: HWND, coordinates: WPARAM) -> Option<TrayMenuRequest> {
    let icon = tray_icon_rect(hwnd).filter(|r| r.right > r.left && r.bottom > r.top);
    // NOTIFYICON_VERSION_4 packs two signed screen coordinates into wParam.
    let mut point = POINT {
        x: i32::from(coordinates as i16),
        y: i32::from((coordinates >> 16) as i16),
    };
    // SAFETY: point is a writable output when the notification has no position.
    if point.x == -1 && point.y == -1 {
        if let Some(rect) = icon {
            point = POINT {
                x: rect.left,
                y: rect.top,
            };
        } else if unsafe { GetCursorPos(&mut point) } == 0 {
            return None;
        }
    }
    Some(TrayMenuRequest::locate(icon, point))
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = unsafe { &*(lparam as *const CREATESTRUCTW) };
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize) };
    }
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const Context;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
    }
    // SAFETY: The stable Context allocation outlives DestroyWindow. Window
    // messages can reenter this procedure, so only take a shared reference.
    let context = unsafe { &*ptr };
    match message {
        msg if msg == context.activate => {
            (context.callback)(Event::SecondInstance);
            1
        }
        msg if msg == context.taskbar_created => {
            context.remove_icon(hwnd);
            context.recover(hwnd);
            0
        }
        TRAY_MESSAGE => {
            match lparam as u32 & 0xffff {
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                    // Explorer can take focus before NIN_SELECT. Remember the
                    // press state so blur cannot turn a hide click into a show.
                    // SAFETY: Only query the owner; no HWND is retained here.
                    let owner = unsafe { GetWindow(hwnd, GW_OWNER) };
                    let visible = (!owner.is_null()).then(|| {
                        // SAFETY: Win32 handles an owner destroyed after GetWindow.
                        unsafe { IsWindowVisible(owner) != 0 }
                    });
                    if let Ok(mut press) = context.press.lock() {
                        press.down(visible);
                    }
                }
                NIN_SELECT => {
                    let event = context
                        .press
                        .lock()
                        .map_or(Event::Toggle, |mut press| press.select());
                    (context.callback)(event);
                }
                NIN_KEYSELECT => {
                    if let Ok(mut press) = context.press.lock() {
                        press.clear();
                    }
                    (context.callback)(Event::Toggle);
                }
                WM_CONTEXTMENU => {
                    if let Ok(mut press) = context.press.lock() {
                        press.clear();
                    }
                    context.request_menu(hwnd, wparam);
                }
                _ => {}
            }
            0
        }
        OWNER_MESSAGE => {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, wparam as isize) };
            0
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED => {
            context.recover(hwnd);
            (context.callback)(Event::EnvironmentChanged);
            0
        }
        WM_POWERBROADCAST if matches!(wparam, 7 | 18) => {
            context.recover(hwnd);
            (context.callback)(Event::EnvironmentChanged);
            1
        }
        WM_TIMER if wparam == RETRY_TIMER => {
            context.retries.set(context.retries.get() + 1);
            if context.refresh_icon(hwnd) {
                (context.callback)(Event::TrayRestored);
            } else if context.retries.get() >= 10 {
                unsafe { KillTimer(hwnd, RETRY_TIMER) };
            }
            0
        }
        WM_CLOSE => {
            unsafe { DestroyWindow(hwnd) };
            0
        }
        WM_DESTROY => {
            context.remove_icon(hwnd);
            unsafe { PostQuitMessage(0) };
            0
        }
        WM_NCDESTROY => {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

// The embedded multi-resolution ICO is the repository's existing Velo icon.
// Pick a source at least as large as the requested taskbar DPI before scaling.
fn create_icon(size: i32) -> Result<HICON, String> {
    let count = u16::from_le_bytes([ICON[4], ICON[5]]) as usize;
    let mut entries = (0..count)
        .filter_map(|index| {
            let entry = ICON.get(6 + index * 16..6 + (index + 1) * 16)?;
            let width = if entry[0] == 0 {
                256
            } else {
                i32::from(entry[0])
            };
            let length = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
            let offset = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
            Some((width, ICON.get(offset..offset.checked_add(length)?)?))
        })
        .collect::<Vec<_>>();
    entries.sort_by_key(|(width, _)| *width);
    let (_, pixels) = entries
        .iter()
        .find(|(width, _)| *width >= size)
        .or(entries.last())
        .ok_or("Invalid embedded ICO")?;
    let icon = unsafe {
        CreateIconFromResourceEx(
            pixels.as_ptr(),
            pixels.len() as u32,
            1,
            0x00030000,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
    };
    if icon.is_null() {
        Err(std::io::Error::last_os_error().to_string())
    } else {
        Ok(icon)
    }
}

pub struct Service {
    hwnd: isize,
    menu_request: Arc<Mutex<Option<TrayMenuRequest>>>,
    press: Arc<Mutex<TrayPress>>,
    worker: Option<JoinHandle<()>>,
}

impl Service {
    pub fn start(
        identity: &Identity,
        callback: impl Fn(Event) + Send + 'static,
    ) -> Result<Self, String> {
        let title = wide(&identity.window_title());
        let menu_request = Arc::new(Mutex::new(None));
        let context_menu_request = menu_request.clone();
        let press = Arc::new(Mutex::new(TrayPress::default()));
        let context_press = press.clone();
        let (ready, result) = mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("velo-desktop".into())
            .spawn(move || {
                let class = wide(instance::WINDOW_CLASS);
                unsafe {
                    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                    let instance = GetModuleHandleW(null());
                    let window_class = WNDCLASSW {
                        lpfnWndProc: Some(procedure),
                        hInstance: instance,
                        lpszClassName: class.as_ptr(),
                        ..Default::default()
                    };
                    if RegisterClassW(&window_class) == 0 {
                        let _ = ready.send(Err(std::io::Error::last_os_error().to_string()));
                        return;
                    }
                    let context = Box::new(Context {
                        callback: Box::new(callback),
                        icon: Cell::new(null_mut()),
                        added: Cell::new(false),
                        retries: Cell::new(0),
                        press: context_press,
                        menu_request: context_menu_request,
                        taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
                        activate: instance::activation_message(),
                    });
                    let hwnd = CreateWindowExW(
                        WS_EX_TOOLWINDOW,
                        class.as_ptr(),
                        title.as_ptr(),
                        WS_POPUP,
                        0,
                        0,
                        0,
                        0,
                        null_mut(),
                        null_mut(),
                        instance,
                        (&*context as *const Context).cast(),
                    );
                    if hwnd.is_null() {
                        let _ = ready.send(Err(std::io::Error::last_os_error().to_string()));
                    } else {
                        context.recover(hwnd);
                        let _ = ready.send(Ok(hwnd as isize));
                        let mut message = MSG::default();
                        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                            TranslateMessage(&message);
                            DispatchMessageW(&message);
                        }
                        if IsWindow(hwnd) != 0 {
                            DestroyWindow(hwnd);
                        }
                        crate::diagnostic!("event=desktop_stopped tray_removed=true");
                    }
                    UnregisterClassW(class.as_ptr(), instance);
                }
            })
            .map_err(|e| e.to_string())?;
        match result.recv().map_err(|e| e.to_string())? {
            Ok(hwnd) => Ok(Self {
                hwnd,
                menu_request,
                press,
                worker: Some(worker),
            }),
            Err(error) => {
                let _ = worker.join();
                Err(error)
            }
        }
    }

    pub fn set_owner(&self, owner: isize) {
        unsafe { PostMessageW(self.hwnd as HWND, OWNER_MESSAGE, owner as usize, 0) };
    }
    pub fn preserve_press_before_blur(&self, visible: bool) -> bool {
        if !visible {
            return false;
        }
        let mut point = POINT::default();
        // SAFETY: Async key state uses physical buttons, so account for the
        // user's swapped-button setting. GetCursorPos has a writable output.
        let primary_down = unsafe {
            let primary = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
                VK_RBUTTON
            } else {
                VK_LBUTTON
            };
            GetAsyncKeyState(i32::from(primary)) < 0 && GetCursorPos(&mut point) != 0
        };
        let own_press = primary_down
            && tray_icon_rect(self.hwnd as HWND).is_some_and(|rect| {
                point.x >= rect.left
                    && point.x < rect.right
                    && point.y >= rect.top
                    && point.y < rect.bottom
            });
        if !own_press {
            return false;
        }
        if let Ok(mut press) = self.press.lock() {
            press.before_blur(visible);
            true
        } else {
            crate::diagnostic!("event=tray_press_state_unavailable");
            false
        }
    }
    pub fn menu_pending(&self) -> bool {
        self.menu_request
            .lock()
            .is_ok_and(|request| request.is_some())
    }

    pub fn take_menu_request(&self) -> Option<TrayMenuRequest> {
        self.menu_request.lock().ok()?.take()
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        unsafe { PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0) };
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn tray_press_keeps_click_intent_when_blur_precedes_mouse_down() {
        let mut press = TrayPress::default();
        // Explorer takes focus, the UI snapshots the click, then blur hides the
        // launcher before Explorer's delayed mouse-down callback is delivered.
        press.before_blur(true);
        press.down(Some(false));
        assert_eq!(press.select(), Event::Hide);

        // The opposite ordering and a long held press have the same intent.
        press.down(Some(true));
        press.before_blur(true);
        assert_eq!(press.select(), Event::Hide);
        press.down(Some(false));
        assert_eq!(press.select(), Event::Open);

        // A cancelled prior gesture must not poison the next complete press.
        press.down(Some(true));
        press.down(Some(false));
        assert_eq!(press.select(), Event::Open);
        press.before_blur(true);
        press.clear();
        assert_eq!(press.select(), Event::Toggle);
    }

    struct Owner(HWND);

    impl Drop for Owner {
        fn drop(&mut self) {
            // SAFETY: This thread created the test owner; the service drops first.
            unsafe { DestroyWindow(self.0) };
        }
    }

    #[test]
    fn native_endpoint_second_launch_tray_recovery_and_cleanup() {
        let identity = Identity::resolve(
            Some(format!("desktop-test-{}", std::process::id())),
            Some(std::env::temp_dir().join(format!("velo-desktop-test-{}", std::process::id()))),
        )
        .unwrap();
        let instance::Acquisition::Primary(guard) = identity.acquire().unwrap() else {
            panic!("not primary")
        };
        let (events, received) = mpsc::channel();
        // A zero-sized owner exercises visibility without showing test content.
        // SAFETY: STATIC is a system class; this thread owns the returned HWND.
        let owner = Owner(unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                wide("STATIC").as_ptr(),
                null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            )
        });
        assert!(!owner.0.is_null());
        let service = Service::start(&identity, move |event| {
            let _ = events.send(event);
        })
        .unwrap();
        assert_eq!(
            received.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::TrayRestored
        );
        assert!(matches!(
            identity.acquire(),
            Ok(instance::Acquisition::Forwarded)
        ));
        assert_eq!(
            received.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::SecondInstance
        );
        // SAFETY: The service owns its endpoint, and the test owner outlives it.
        unsafe {
            SendMessageW(service.hwnd as HWND, OWNER_MESSAGE, owner.0 as usize, 0);
            ShowWindow(owner.0, SW_SHOWNOACTIVATE);
            SendMessageW(
                service.hwnd as HWND,
                TRAY_MESSAGE,
                0,
                WM_LBUTTONDOWN as isize,
            );
            ShowWindow(owner.0, SW_HIDE);
            SendMessageW(service.hwnd as HWND, TRAY_MESSAGE, 0, NIN_SELECT as isize);
        }
        // Blur between press and release must not reopen the visible launcher.
        assert_eq!(
            received.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::Hide
        );
        // Reproduce the ordering missed by the original regression: the focus
        // callback captures visible=true, then the owner hides BEFORE down.
        service.press.lock().unwrap().before_blur(true);
        // SAFETY: the test still owns owner, and the endpoint lives on its worker.
        unsafe {
            ShowWindow(owner.0, SW_HIDE);
            SendMessageW(
                service.hwnd as HWND,
                TRAY_MESSAGE,
                0,
                WM_LBUTTONDOWN as isize,
            );
            SendMessageW(service.hwnd as HWND, TRAY_MESSAGE, 0, NIN_SELECT as isize);
        }
        assert_eq!(
            received.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::Hide
        );
        // SAFETY: Both windows are still owned by their live test/service threads.
        unsafe {
            SendMessageW(
                service.hwnd as HWND,
                TRAY_MESSAGE,
                0,
                WM_LBUTTONDOWN as isize,
            );
            SendMessageW(service.hwnd as HWND, TRAY_MESSAGE, 0, NIN_SELECT as isize);
        }
        assert_eq!(
            received.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::Open
        );
        // SAFETY: These synchronous callbacks use the live service endpoint.
        unsafe {
            SendMessageW(
                service.hwnd as HWND,
                TRAY_MESSAGE,
                0,
                NIN_KEYSELECT as isize,
            );
            SendMessageW(service.hwnd as HWND, TRAY_MESSAGE, 0, NIN_SELECT as isize);
        }
        for _ in 0..2 {
            assert_eq!(
                received.recv_timeout(Duration::from_secs(2)).unwrap(),
                Event::Toggle
            );
        }
        // SAFETY: These messages target the service's live notification HWND.
        unsafe {
            for _ in 0..2 {
                SendMessageW(
                    service.hwnd as HWND,
                    TRAY_MESSAGE,
                    0,
                    WM_CONTEXTMENU as isize,
                );
            }
        }
        assert_eq!(
            received.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::MenuRequested
        );
        assert!(service.menu_pending());
        let anchor = service.take_menu_request().unwrap();
        assert!(anchor.bounds.width >= 0 && anchor.bounds.height >= 0);
        assert!(!service.menu_pending());
        assert!(received.try_recv().is_err());
        unsafe {
            PostMessageW(
                service.hwnd as HWND,
                RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
                0,
                0,
            );
        }
        assert_eq!(
            received.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::TrayRestored
        );
        let hwnd = service.hwnd;
        drop(service);
        assert_eq!(unsafe { IsWindow(hwnd as HWND) }, 0);
        drop(guard);
        assert!(matches!(
            identity.acquire(),
            Ok(instance::Acquisition::Primary(_))
        ));
    }
}
