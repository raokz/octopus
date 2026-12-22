//! Runs programs. Arguments are always separate: nothing goes through a shell.

use std::io::{self, PipeReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use thiserror::Error;
use zeroize::Zeroizing;

/// Lines of a failed program that go into its error.
const LAST_LINES: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cmd {
    pub program: String,
    pub args: Vec<String>,
    stdin: Option<Input>,
}

/// Wiped when it goes away.
#[derive(Clone, PartialEq, Eq)]
struct Input {
    bytes: Zeroizing<Vec<u8>>,
    secret: bool,
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.secret {
            return f.write_str("(secret)");
        }
        write!(f, "{:?}", String::from_utf8_lossy(&self.bytes))
    }
}

impl Cmd {
    pub fn new(program: &str, args: &[&str]) -> Self {
        Self {
            program: program.into(),
            args: args.iter().map(|arg| (*arg).into()).collect(),
            stdin: None,
        }
    }

    pub fn arg(mut self, arg: &str) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn stdin(mut self, text: &str) -> Self {
        self.stdin = Some(Input {
            bytes: Zeroizing::new(text.into()),
            secret: false,
        });
        self
    }

    /// Input that is not shown anywhere.
    pub fn secret(mut self, parts: &[&str]) -> Self {
        // the whole size at once: growing would leave copies behind
        let size = parts.iter().map(|part| part.len()).sum();
        let mut bytes = Zeroizing::new(Vec::with_capacity(size));
        for part in parts {
            bytes.extend_from_slice(part.as_bytes());
        }
        self.stdin = Some(Input {
            bytes,
            secret: true,
        });
        self
    }

    #[cfg(test)]
    pub fn stdin_text(&self) -> String {
        let bytes = self.stdin.as_ref().map(|input| input.bytes.to_vec());
        String::from_utf8(bytes.unwrap_or_default()).unwrap()
    }
}

impl std::fmt::Display for Cmd {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}", self.program)?;
        self.args.iter().try_for_each(|arg| write!(f, " {arg}"))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum RunError {
    #[error("{0} is not installed")]
    NotFound(String),
    #[error("{0}")]
    Io(String),
    #[error("{cmd} exited with {status}: {stderr}")]
    Failed {
        cmd: String,
        status: i32,
        stderr: String,
    },
    #[error("unexpected output from {cmd}: {reason}")]
    Parse { cmd: String, reason: String },
}

impl RunError {
    /// What the program itself said, when it said something.
    pub fn reason(&self) -> String {
        match self {
            Self::Failed { stderr, .. } if !stderr.is_empty() => stderr.clone(),
            other => other.to_string(),
        }
    }
}

pub trait CommandRunner: Send + Sync {
    /// Any exit status is `Ok`.
    fn run(&self, cmd: &Cmd) -> Result<Output, RunError>;

    /// Gives every line as it comes, errors included. A non-zero exit status
    /// is an error with the last lines.
    fn stream(&self, cmd: &Cmd, line: &mut dyn FnMut(&str)) -> Result<Output, RunError> {
        let output = self.run(cmd)?;
        let lines = output.stdout.lines().chain(output.stderr.lines());
        lines.for_each(line);
        if output.status == 0 {
            return Ok(output);
        }
        Err(RunError::Failed {
            cmd: cmd.to_string(),
            status: output.status,
            stderr: output.stderr.trim().into(),
        })
    }

    /// A non-zero exit status is an error.
    fn check(&self, cmd: &Cmd) -> Result<Output, RunError> {
        let output = self.run(cmd)?;
        if output.status == 0 {
            return Ok(output);
        }
        Err(RunError::Failed {
            cmd: cmd.to_string(),
            status: output.status,
            stderr: output.stderr.trim().into(),
        })
    }
}

pub struct RealRunner;

impl CommandRunner for RealRunner {
    fn run(&self, cmd: &Cmd) -> Result<Output, RunError> {
        let child = start(cmd, Stdio::piped(), Stdio::piped())?;
        let output = child.wait_with_output();
        let output = output.map_err(|e| RunError::Io(format!("{cmd}: {e}")))?;
        Ok(Output {
            // Killed by a signal: no code, but not a success either.
            status: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into(),
            stderr: String::from_utf8_lossy(&output.stderr).into(),
        })
    }

    fn stream(&self, cmd: &Cmd, line: &mut dyn FnMut(&str)) -> Result<Output, RunError> {
        let io = |e: io::Error| RunError::Io(format!("{cmd}: {e}"));
        let (reader, writer) = io::pipe().map_err(io)?;
        let copy = writer.try_clone().map_err(io)?;
        let mut child = start(cmd, copy.into(), writer.into())?;
        let (sender, receiver) = channel();
        thread::spawn(move || split_lines(reader, &sender));

        let mut last = Vec::new();
        let status = wait(&mut child, &receiver, &mut |text| {
            line(&text);
            if last.len() == LAST_LINES {
                last.remove(0);
            }
            last.push(text);
        });
        let status = status.map_err(io)?;
        let text = last.join("\n");
        if status == 0 {
            return Ok(Output {
                status,
                stdout: text,
                stderr: String::new(),
            });
        }
        Err(RunError::Failed {
            cmd: cmd.to_string(),
            status,
            stderr: text,
        })
    }
}

fn start(cmd: &Cmd, stdout: Stdio, stderr: Stdio) -> Result<Child, RunError> {
    let mut child = Command::new(&cmd.program)
        .args(&cmd.args)
        .env("LC_ALL", "C")
        // closing the terminal must not kill a program that is writing
        .process_group(0)
        .stdin(match cmd.stdin {
            Some(_) => Stdio::piped(),
            None => Stdio::null(),
        })
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
        .map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => RunError::NotFound(cmd.program.clone()),
            _ => RunError::Io(format!("{cmd}: {e}")),
        })?;
    if let (Some(input), Some(mut pipe)) = (&cmd.stdin, child.stdin.take()) {
        // A program that stops reading reports its own error on exit.
        let _ = pipe.write_all(&input.bytes);
    }
    Ok(child)
}

/// A program can leave something running that keeps the pipe open, so its end
/// is what counts and not the end of the text.
fn wait(
    child: &mut Child,
    lines: &Receiver<String>,
    line: &mut dyn FnMut(String),
) -> io::Result<i32> {
    let mut ended: Option<(i32, Instant)> = None;
    loop {
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok(text) => line(text),
            Err(RecvTimeoutError::Disconnected) => {
                let status = child.wait()?;
                return Ok(status.code().unwrap_or(-1));
            }
            Err(RecvTimeoutError::Timeout) => match &ended {
                Some((status, when)) if when.elapsed() > Duration::from_millis(500) => {
                    return Ok(*status);
                }
                Some(_) => {}
                None => {
                    let status = child.try_wait()?;
                    ended = status.map(|s| (s.code().unwrap_or(-1), Instant::now()));
                }
            },
        }
    }
}

/// `\r` also ends a line: that is how progress is written.
fn split_lines(mut reader: PipeReader, sender: &Sender<String>) {
    let mut buffer = [0; 4096];
    let mut line = Vec::new();
    let send = |line: &mut Vec<u8>| {
        let text: String = String::from_utf8_lossy(line)
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        line.clear();
        text.is_empty() || sender.send(text).is_ok()
    };
    while let Ok(count) = reader.read(&mut buffer)
        && count > 0
    {
        for byte in &buffer[..count] {
            if !matches!(byte, b'\n' | b'\r') {
                line.push(*byte);
            } else if !send(&mut line) {
                return;
            }
        }
    }
    send(&mut line);
}

#[cfg(test)]
pub mod fake {
    use std::collections::{HashMap, VecDeque};
    use std::sync::Mutex;

    use super::*;

    type Rule = Box<dyn Fn(&Cmd) -> Option<Output> + Send + Sync>;

    /// Scripted answers by exact command line. The last answer repeats.
    #[derive(Default)]
    pub struct FakeRunner {
        answers: Mutex<HashMap<String, VecDeque<Result<Output, RunError>>>>,
        calls: Mutex<Vec<Cmd>>,
        rules: Vec<Rule>,
        fallback: Option<Box<FakeRunner>>,
    }

    impl FakeRunner {
        pub fn on(self, line: &str, status: i32, stdout: &str, stderr: &str) -> Self {
            self.answer(
                line,
                Ok(Output {
                    status,
                    stdout: stdout.into(),
                    stderr: stderr.into(),
                }),
            )
        }

        /// For commands without an exact answer; the first rule that knows wins.
        pub fn when(
            mut self,
            rule: impl Fn(&Cmd) -> Option<Output> + Send + Sync + 'static,
        ) -> Self {
            self.rules.push(Box::new(rule));
            self
        }

        /// Any command that starts like this works and prints nothing.
        pub fn accept(self, start: &'static str) -> Self {
            self.when(move |cmd| cmd.to_string().starts_with(start).then(Output::default))
        }

        /// Answers of another script, for commands this one does not know.
        pub fn fallback(mut self, other: FakeRunner) -> Self {
            self.fallback = Some(Box::new(other));
            self
        }

        pub fn missing(self, line: &str) -> Self {
            let program = line.split(' ').next().unwrap().into();
            self.answer(line, Err(RunError::NotFound(program)))
        }

        fn answer(self, line: &str, answer: Result<Output, RunError>) -> Self {
            let mut answers = self.answers.lock().unwrap();
            answers.entry(line.into()).or_default().push_back(answer);
            drop(answers);
            self
        }

        /// Forgets the answers to one command.
        pub fn only_drop(self, line: &str) -> Self {
            self.answers.lock().unwrap().remove(line);
            self
        }

        /// Forgets every answer but this one, so the rest comes from the fallback.
        pub fn only(self, line: &str) -> Self {
            self.answers
                .lock()
                .unwrap()
                .retain(|known, _| known == line);
            self
        }

        pub fn calls(&self) -> Vec<Cmd> {
            self.calls.lock().unwrap().clone()
        }

        pub fn lines(&self) -> Vec<String> {
            self.calls().iter().map(Cmd::to_string).collect()
        }
    }

    impl CommandRunner for FakeRunner {
        fn run(&self, cmd: &Cmd) -> Result<Output, RunError> {
            self.calls.lock().unwrap().push(cmd.clone());
            let mut answers = self.answers.lock().unwrap();
            let line = cmd.to_string();
            let Some(queue) = answers.get_mut(&line) else {
                if let Some(output) = self.rules.iter().find_map(|rule| rule(cmd)) {
                    return Ok(output);
                }
                if let Some(other) = &self.fallback {
                    return other.run(cmd);
                }
                panic!("no answer for: {line}");
            };
            if queue.len() > 1 {
                queue.pop_front().unwrap()
            } else {
                queue[0].clone()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_programs_get_their_input_and_report_their_status() {
        let cat = Cmd::new("cat", &[]).stdin("a 'b' $c\n");
        assert_eq!(RealRunner.check(&cat).unwrap().stdout, "a 'b' $c\n");
        assert_eq!(RealRunner.run(&Cmd::new("false", &[])).unwrap().status, 1);
        assert!(matches!(
            RealRunner.check(&Cmd::new("ls", &["/does-not-exist"])),
            Err(RunError::Failed { stderr, .. }) if stderr.contains("No such file")
        ));
        assert_eq!(
            RealRunner.run(&Cmd::new("does-not-exist", &[])),
            Err(RunError::NotFound("does-not-exist".into()))
        );
    }

    #[test]
    fn stream_gives_lines_as_they_come() {
        let stream = |program: &str, args: &[&str]| {
            let mut lines = Vec::new();
            let result = RealRunner.stream(&Cmd::new(program, args), &mut |l| lines.push(l.into()));
            (result, lines)
        };
        let (result, lines): (_, Vec<String>) = stream("printf", &["a\\nb\\r\\nc"]);
        assert_eq!(
            (result.unwrap().status, lines),
            (0, vec!["a".into(), "b".into(), "c".into()])
        );
        // both outputs; the error keeps the last lines
        let (result, lines) = stream("ls", &["/dev/null", "/does-not-exist"]);
        assert!(lines.iter().any(|l| l == "/dev/null"));
        let Err(RunError::Failed { status, stderr, .. }) = result else {
            panic!("{result:?}");
        };
        assert!(status != 0 && stderr.contains("does-not-exist"));
        let (result, lines) = stream("seq", &["1000"]);
        assert_eq!(lines.len(), 1000);
        assert_eq!(result.unwrap().stdout.lines().count(), LAST_LINES);
        let (result, _) = stream("does-not-exist", &[]);
        assert_eq!(result, Err(RunError::NotFound("does-not-exist".into())));
    }
    #[test]
    fn something_left_running_does_not_block() {
        // `sleep` keeps the pipe open after `setsid` is gone
        let cmd = Cmd::new("setsid", &["--fork", "sleep", "8"]);
        let start = Instant::now();
        RealRunner.stream(&cmd, &mut |_| {}).unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
    }
    #[test]
    fn children_survive_the_closing_terminal() {
        let group = |stat: &str| stat.split(' ').nth(4).unwrap().to_string();
        let ours = std::fs::read_to_string("/proc/self/stat").unwrap();
        let cat = Cmd::new("cat", &["/proc/self/stat"]);
        let child = RealRunner.check(&cat).unwrap().stdout;
        assert_ne!(group(&child), group(&ours));
    }
}
