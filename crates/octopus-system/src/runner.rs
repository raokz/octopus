//! Runs programs. Arguments are always separate: nothing goes through a shell.

use std::io::Write;
use std::process::{Command, Stdio};

use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cmd {
    pub program: String,
    pub args: Vec<String>,
    pub stdin: Option<Vec<u8>>,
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
        self.stdin = Some(text.into());
        self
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
        let io = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::NotFound => RunError::NotFound(cmd.program.clone()),
            _ => RunError::Io(format!("{cmd}: {e}")),
        };
        let mut child = Command::new(&cmd.program)
            .args(&cmd.args)
            .env("LC_ALL", "C")
            .stdin(match cmd.stdin {
                Some(_) => Stdio::piped(),
                None => Stdio::null(),
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(io)?;
        if let (Some(input), Some(mut pipe)) = (&cmd.stdin, child.stdin.take()) {
            // A program that stops reading reports its own error on exit.
            let _ = pipe.write_all(input);
        }
        let output = child.wait_with_output().map_err(io)?;
        Ok(Output {
            // Killed by a signal: no code, but not a success either.
            status: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into(),
            stderr: String::from_utf8_lossy(&output.stderr).into(),
        })
    }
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
}
