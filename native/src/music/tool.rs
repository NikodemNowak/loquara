//! Asks the small programs that come with a system, but never waits long for them.

use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// What it wrote. None when it is missing, failed or took too long.
pub fn ask(program: &str, arguments: &[&str], patience: Duration) -> Option<String> {
    let mut child = Command::new(program)
        .args(arguments)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut output = child.stdout.take()?;
    // On a thread, as it does not end before somebody has read what it wrote.
    let reader = thread::spawn(move || {
        let mut text = Vec::new();
        _ = output.read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(None) if start.elapsed() < patience => thread::sleep(Duration::from_millis(2)),
            Ok(Some(status)) => break status,
            _ => {
                _ = child.kill();
                break child.wait().ok()?;
            }
        }
    };
    let text = reader.join().ok()?;
    status.success().then_some(text)
}
