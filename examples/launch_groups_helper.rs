//! Private native-test helper: no window, network, registry or user data.
#![windows_subsystem = "windows"]

use std::io::Write;
use std::time::{Duration, Instant};

fn main() -> std::io::Result<()> {
    let executable = std::env::current_exe()?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(executable.with_extension("started"))?;
    writeln!(file, "{}", std::process::id())?;
    file.sync_all()?;
    if executable.with_extension("wait-for-release").is_file() {
        let release = executable.with_extension("release");
        let deadline = Instant::now() + Duration::from_secs(12);
        while !release.is_file() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(15));
        }
    } else {
        std::thread::sleep(Duration::from_secs(8));
    }
    Ok(())
}
