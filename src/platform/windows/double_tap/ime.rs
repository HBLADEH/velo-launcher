//! Cross-process composition checks. An open IME can be completely idle.
use std::ptr::null_mut;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationTextEditPattern, IUIAutomationTextRange,
    UIA_TextEditPatternId,
};
use windows::core::Interface;
use windows_sys::Win32::UI::Input::{
    Ime::ImmGetDefaultIMEWnd, KeyboardAndMouse::GetKeyboardLayout,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GUI_INMENUMODE, GUI_POPUPMENUMODE, GUI_SYSTEMMENUMODE, GUITHREADINFO, GetGUIThreadInfo,
    SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT, SendMessageTimeoutW, WM_IME_CONTROL,
};

use super::super::workspace::Foreground;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Target {
    window: Foreground,
    focus: Foreground,
    layout: usize,
}

impl Target {
    pub(super) fn capture() -> Option<Self> {
        let window = Foreground::current()?;
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: the output buffer is local and the handles are borrowed.
        if unsafe { GetGUIThreadInfo(window.thread(), &mut info) } == 0
            || info.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE) != 0
        {
            return None;
        }
        let focus = if info.hwndFocus.is_null() {
            window
        } else {
            Foreground::identify(info.hwndFocus)?
        };
        // SAFETY: only query the input layout of the focused thread.
        let layout = unsafe { GetKeyboardLayout(focus.thread()) };
        (!layout.is_null()).then_some(Self {
            window,
            focus,
            layout: layout as usize,
        })
    }

    pub(super) fn current(self, disable_fullscreen: bool) -> bool {
        Self::capture() == Some(self) && (!disable_fullscreen || self.window.is_windowed())
    }

    pub(super) fn needs_probe(self) -> bool {
        matches!(self.layout & 0x3ff, 0x04 | 0x11 | 0x12)
    }

    pub(super) fn idle(self) -> bool {
        // SAFETY: the probe has its own MTA thread. All COM references are
        // released inside composition() before we balance CoInitializeEx.
        if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
            return false;
        }
        let result = composition(self.focus);
        // SAFETY: balanced on this thread after dropping the UIA interfaces.
        unsafe { CoUninitialize() };
        allows_input(result, || ime_closed(self.focus))
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Composition {
    Idle,
    Active,
    Unsupported,
    FocusChanged,
}

fn allows_input(result: windows::core::Result<Composition>, closed: impl FnOnce() -> bool) -> bool {
    match result {
        Ok(Composition::Idle) => true,
        Ok(Composition::Active | Composition::FocusChanged) | Err(_) => false,
        Ok(Composition::Unsupported) => closed(),
    }
}

fn composition(focus: Foreground) -> windows::core::Result<Composition> {
    // SAFETY: the current thread owns all these interfaces. Only the existence
    // of the range matters. Never request the text or the selection.
    unsafe {
        let automation: IUIAutomation2 =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        automation.SetConnectionTimeout(100)?;
        automation.SetTransactionTimeout(100)?;
        let element = automation.ElementFromHandle(HWND(focus.hwnd()))?;
        if !element.CurrentHasKeyboardFocus()?.as_bool()
            || element.CurrentProcessId()? as u32 != focus.process()
        {
            return Ok(Composition::FocusChanged);
        }
        // The generated non-null return types conflate S_OK + null with an
        // error. Preserve that distinction for both nullable COM outputs.
        let mut pattern = null_mut();
        (element.vtable().GetCurrentPatternAs)(
            element.as_raw(),
            UIA_TextEditPatternId,
            &IUIAutomationTextEditPattern::IID,
            &mut pattern,
        )
        .ok()?;
        if pattern.is_null() {
            return Ok(Composition::Unsupported);
        }
        let pattern = IUIAutomationTextEditPattern::from_raw(pattern);
        let mut range = null_mut();
        (pattern.vtable().GetActiveComposition)(pattern.as_raw(), &mut range).ok()?;
        if range.is_null() {
            Ok(Composition::Idle)
        } else {
            drop(IUIAutomationTextRange::from_raw(range));
            Ok(Composition::Active)
        }
    }
}

// Legacy controls without TextEdit support may only prove the IME is closed.
fn ime_closed(focus: Foreground) -> bool {
    const IMC_GETOPENSTATUS: usize = 5;
    let mut open = 0;
    // SAFETY: borrowed HWND, scalar-only message and a local result buffer.
    unsafe {
        let ime = ImmGetDefaultIMEWnd(focus.hwnd());
        !ime.is_null()
            && SendMessageTimeoutW(
                ime,
                WM_IME_CONTROL,
                IMC_GETOPENSTATUS,
                0,
                SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
                25,
                &mut open,
            ) != 0
            && open == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composition_takes_priority_over_ime_mode() {
        for closed in [true, false] {
            assert!(allows_input(Ok(Composition::Idle), || closed));
            assert!(!allows_input(Ok(Composition::Active), || closed));
            assert!(!allows_input(Ok(Composition::FocusChanged), || closed));
            assert!(!allows_input(Err(windows::core::Error::empty()), || closed));
            assert_eq!(
                allows_input(Ok(Composition::Unsupported), || closed),
                closed
            );
        }
    }

    #[test]
    fn pinyin_needs_a_composition_check_in_both_modes() {
        let window = Foreground::synthetic(1, 2, 3);
        let mut target = Target {
            window,
            focus: window,
            layout: 0x0804_0804,
        };
        assert!(target.needs_probe());
        target.layout = 0x0409_0409;
        assert!(!target.needs_probe());
    }
}
