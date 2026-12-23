//! What is known about the installation while it runs and when it stops.

use std::collections::VecDeque;

use crossterm::event::KeyCode;
use octopus_core::plan::InstallPlan;
use octopus_system::apply::{Backup, Progress};
use octopus_system::journal::Outcome;
use octopus_system::runner::RunError;
use octopus_system::steps::{Event, Failed, Step, StepError};

use crate::app::{App, Effect, Restore, Screen};
use crate::text;

/// The whole log is in a file; these are for the screen.
const KEPT_LINES: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    Stopped(StepError),
    Interrupted,
    /// With the checks that did not pass.
    Finished(Vec<Failed>),
}

/// An answer to a step that stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Retry,
    /// Go on without the shell.
    NoShell,
    Restore,
    /// To the disks: nothing was written.
    Back,
    Shell,
    Log,
    Quit,
}

pub struct Installation {
    pub plan: InstallPlan,
    pub step: Step,
    pub state: State,
    pub log: VecDeque<String>,
    /// The whole screen is the log.
    pub show_log: bool,
    pub restore: Restore,
    /// Changed disks that had no table to save.
    pub lost: Vec<String>,
    backups: Vec<Backup>,
    /// Disks whose table was changed.
    touched: Vec<String>,
    formatted: bool,
}

impl Installation {
    pub fn new(plan: InstallPlan) -> Self {
        Self {
            plan,
            step: Step::Partitions,
            state: State::Running,
            log: VecDeque::new(),
            show_log: false,
            restore: Restore::NotPossible,
            lost: Vec::new(),
            backups: Vec::new(),
            touched: Vec::new(),
            formatted: false,
        }
    }

    pub fn backups(&self) -> &[Backup] {
        &self.backups
    }

    pub fn touched(&self) -> &[String] {
        &self.touched
    }

    pub fn formatted(&self) -> bool {
        self.formatted
    }

    pub fn is_running(&self) -> bool {
        self.state == State::Running || self.restore == Restore::Running
    }

    pub fn nothing_written(&self) -> bool {
        self.touched.is_empty() && !self.formatted
    }

    pub fn note(&mut self, event: Event) {
        let line = match event {
            Event::Started(step) => {
                self.step = step;
                format!("── {}", text::step(step))
            }
            Event::Finished(_) => return,
            Event::Line(line) => line,
            Event::Again => text::AGAIN.into(),
            Event::Disk(progress) => {
                let line = text::progress(&progress);
                match progress {
                    Progress::BackedUp(backup) => {
                        self.backups.retain(|b| b.path != backup.path);
                        self.backups.push(backup);
                    }
                    Progress::WritingTable { path } if !self.touched.contains(&path) => {
                        self.touched.push(path);
                    }
                    Progress::Formatting { .. } => self.formatted = true,
                    _ => {}
                }
                line
            }
        };
        self.log.push_back(line);
        if self.log.len() > KEPT_LINES {
            self.log.pop_front();
        }
    }

    pub fn end(&mut self, outcome: Outcome) {
        self.state = match outcome {
            Outcome::Installed => State::Finished(Vec::new()),
            Outcome::WithProblems(failed) => State::Finished(failed),
            Outcome::Interrupted { step } => {
                self.step = step;
                State::Interrupted
            }
            Outcome::Stopped { step, error } => {
                self.step = step;
                if let StepError::Disk(error) = &error
                    && step == Step::Partitions
                {
                    // it says which ones it really got to write
                    self.touched = error.touched();
                }
                State::Stopped(error)
            }
        };
        let saved = |disk: &String| self.backups.iter().any(|b| b.path == *disk);
        self.lost = self.touched.iter().filter(|d| !saved(d)).cloned().collect();
        self.restore = match !self.formatted && !self.to_restore().is_empty() {
            true => Restore::Offered,
            false => Restore::NotPossible,
        };
    }

    pub fn to_restore(&self) -> Vec<Backup> {
        let backups = self.backups.iter();
        let mine = backups.filter(|backup| self.touched.contains(&backup.path));
        mine.cloned().collect()
    }

    pub fn restored(&mut self, disks: Vec<(String, Result<(), RunError>)>) {
        for (path, result) in &disks {
            if result.is_ok() {
                self.touched.retain(|touched| touched != path);
            }
        }
        if self.nothing_written() {
            self.step = Step::Partitions; // from the start
        }
        let disks = disks.into_iter();
        let disks = disks.map(|(path, r)| (path, r.map_err(|e| e.to_string())));
        self.restore = Restore::Finished(disks.collect());
    }

    pub fn ways(&self) -> Vec<Way> {
        let mut ways = Vec::new();
        if !matches!(self.state, State::Stopped(_)) {
            return vec![Way::Log, Way::Quit];
        }
        // with a new table half made, the disks are no longer the ones shown
        if self.step > Step::Partitions || self.nothing_written() {
            ways.push(Way::Retry);
        }
        if self.step == Step::Shell {
            ways.push(Way::NoShell);
        }
        if self.restore.can_start() {
            ways.push(Way::Restore);
        }
        if self.nothing_written() {
            ways.push(Way::Back);
        }
        ways.extend([Way::Shell, Way::Log, Way::Quit]);
        ways
    }

    fn start(&mut self, from: Step) -> Effect {
        self.state = State::Running;
        self.restore = Restore::NotPossible;
        self.step = from;
        Effect::Install { from }
    }
}

pub(crate) fn key(way: Way) -> KeyCode {
    match way {
        Way::Retry => KeyCode::Enter,
        Way::NoShell => KeyCode::Char('t'),
        Way::Restore => KeyCode::Char('r'),
        Way::Back => KeyCode::Esc,
        Way::Shell => KeyCode::Char('s'),
        Way::Log => KeyCode::Char('l'),
        Way::Quit => KeyCode::Char('q'),
    }
}

pub(crate) fn installing_key(app: &mut App, code: KeyCode) -> Option<Effect> {
    match code {
        KeyCode::Down => app.scroll_by(1),
        KeyCode::Up => app.scroll_by(-1),
        KeyCode::PageDown => app.scroll_by(10),
        KeyCode::PageUp => app.scroll_by(-10),
        _ => {}
    }
    let installation = app.installation.as_mut()?;
    if installation.show_log && code == KeyCode::Esc {
        installation.show_log = false;
        app.scroll = 0;
        return None;
    }
    let way = installation.ways().into_iter().find(|w| key(*w) == code)?;
    match way {
        Way::Retry => return Some(installation.start(installation.step)),
        Way::NoShell => {
            installation.plan.shell = None;
            return Some(installation.start(Step::Shell));
        }
        Way::Restore => {
            installation.restore = Restore::Running;
            return Some(Effect::Restore);
        }
        Way::Back => {
            app.installation = None;
            app.scroll = 0;
            app.screen = Screen::Disks;
        }
        Way::Shell => return Some(Effect::OpenShell),
        Way::Log => {
            installation.show_log = !installation.show_log;
            app.scroll = if installation.show_log { usize::MAX } else { 0 };
            app.scroll_by(0);
        }
        Way::Quit => return Some(Effect::Quit),
    }
    None
}
