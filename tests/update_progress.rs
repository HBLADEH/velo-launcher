//! Opt-in desktop integration. Exercise the real PowerShell pipe, both Slint
//! windows and executable replacement without UAC, network or installed data.
use sha2::{Digest, Sha256};
use std::fs;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::ptr::null_mut;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use velo_slint::core::update;
use velo_slint::platform::windows::{instance::wide, updater};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};

struct Fixture(Child);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn visible(pid: u32, class: &str) -> Option<HWND> {
    let class = wide(class);
    let mut window = null_mut();
    loop {
        let mut owner = 0;
        // SAFETY: borrowed HWND, terminated class and writable PID.
        unsafe {
            window = FindWindowExW(null_mut(), window, class.as_ptr(), std::ptr::null());
            if window.is_null() {
                return None;
            }
            GetWindowThreadProcessId(window, &mut owner);
            if owner == pid && IsWindowVisible(window) != 0 {
                return Some(window);
            }
        }
    }
}

fn wait_for(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !condition() {
        assert!(Instant::now() < deadline, "update handoff timed out");
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
#[ignore = "requires an interactive Windows desktop"]
fn progress_bridges_old_and_new_frames_and_releases_the_executable() {
    let dir = tempfile::Builder::new()
        .prefix("Velo 更新 ")
        .tempdir()
        .unwrap();
    let target = dir.path().join("launcher.exe");
    let download = dir.path().join("download.exe");
    for file in [&target, &download] {
        fs::copy(env!("CARGO_BIN_EXE_velo-slint"), file).unwrap();
    }
    let mut old = Fixture(
        Command::new(&target)
            .arg("--isolated")
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap(),
    );
    let app = || visible(old.0.id(), "VeloSlintLauncherWindow");
    wait_for(|| app().is_some());
    let owner = app().unwrap();
    let script = tempfile::Builder::new()
        .prefix("velo-update-")
        .suffix(".ps1")
        .tempfile_in(dir.path())
        .unwrap()
        .into_temp_path();
    let sha = format!("{:x}", Sha256::digest(fs::read(&download).unwrap()));
    let body = update::script(
        &target,
        &download,
        true,
        &sha,
        old.0.id(),
        &["--smoke-test".into(), "--reduce-motion".into()],
    );
    fs::write(&script, format!("\u{feff}{body}")).unwrap();
    let mut helper = Fixture(
        updater::schedule_with_progress(
            &script,
            &target,
            updater::ProgressView {
                owner: owner as isize,
                dark: true,
                reduce_motion: true,
            },
            "v1.0.0",
            &AtomicBool::new(false),
        )
        .unwrap(),
    );
    let progress = visible(helper.0.id(), "VeloSlintUpdateWindow").unwrap();
    assert_eq!(app(), Some(owner));
    // SAFETY: WM_CLOSE has no pointer arguments and these HWNDs belong to the fixtures.
    unsafe {
        PostMessageW(progress, WM_CLOSE, 0, 0);
        PostMessageW(owner, WM_CLOSE, 0, 0);
    }
    wait_for(|| old.0.try_wait().unwrap().is_some());
    assert_eq!(
        visible(helper.0.id(), "VeloSlintUpdateWindow"),
        Some(progress)
    );
    // The new --smoke-test launcher signals from its visible paint and exits on its own.
    wait_for(|| helper.0.try_wait().unwrap().is_some());
    assert!(helper.0.wait().unwrap().success());
    wait_for(|| !script.exists() && !script.with_extension("exe").exists() && !download.exists());
    wait_for(|| fs::OpenOptions::new().write(true).open(&target).is_ok());
}
