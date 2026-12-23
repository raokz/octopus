//! The real program, in a terminal that goes away.

use std::fs;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

/// Until it is true, or ten seconds.
fn wait(mut done: impl FnMut() -> bool) -> bool {
    (0..100).any(|_| {
        sleep(Duration::from_millis(100));
        done()
    })
}

#[test]
fn it_ends_when_its_terminal_is_closed() {
    let dir = std::env::temp_dir().join(format!("octopus-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let (screen, ended) = (dir.join("screen"), dir.join("ended"));
    // The shell outlives the terminal, to say how the program ended.
    let program = format!(
        "trap '' HUP; stty cols 80 rows 24; '{}' --demo; echo $? >'{}'",
        env!("CARGO_BIN_EXE_octopus"),
        ended.display()
    );
    let mut terminal = Command::new("script")
        .args(["--quiet", "--flush", "--command", &program])
        .arg(&screen)
        .env("SHELL", "/bin/sh")
        .env("TERM", "xterm")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let text = || fs::read(&screen).unwrap_or_default();
    let opened = wait(|| String::from_utf8_lossy(&text()).contains("Idioma"));
    terminal.kill().unwrap();
    terminal.wait().unwrap();
    let code = || fs::read_to_string(&ended).unwrap_or_default();
    let finished = wait(|| code().ends_with('\n'));
    let code = code();
    if !finished {
        let mine = env!("CARGO_BIN_EXE_octopus");
        let _ = Command::new("pkill").args(["-KILL", "-f", mine]).status();
    }
    fs::remove_dir_all(&dir).unwrap();
    assert!(opened);
    assert_eq!(code.trim(), "0");
}
