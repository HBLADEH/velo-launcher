//! Data contracts shared by the native application and offline migration checks.

#[path = "platform/windows/atomic_file.rs"]
mod atomic_file;
pub mod core;
pub mod platform;

/// Diagnostic output can lose its reader while the launcher is still running.
/// Never unwind through a native callback or interrupt shutdown on a write error.
#[macro_export]
macro_rules! diagnostic {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr().lock(), $($arg)*);
    }};
}

#[cfg(test)]
mod diagnostics_tests {
    #[test]
    fn disconnected_stderr_does_not_abort() {
        use std::io::{Read, Write};
        use std::process::{Command, Stdio};

        const CHILD: &str = "VELO_TEST_CLOSED_STDERR";
        if std::env::var_os(CHILD).is_some() {
            // The parent closes the read end before signalling us.
            std::io::stdin().read_exact(&mut [0]).unwrap();
            crate::diagnostic!("event=window_focus focused=false");
            crate::diagnostic!("event=desktop_stopped tray_removed=true");
            println!("diagnostic child survived");
            return;
        }
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "diagnostics_tests::disconnected_stderr_does_not_abort",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stderr.take());
        child.stdin.take().unwrap().write_all(&[1]).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("diagnostic child survived"));
    }
}
