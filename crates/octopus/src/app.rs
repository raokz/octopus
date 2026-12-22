//! What the screens show and how they answer. It neither reads disks nor
//! draws: what takes time leaves as an `Effect` and comes back as a `Msg`.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use octopus_core::confirm::confirmation_phrase;
use octopus_core::draft::{
    Action, DiskDraft, Draft, EditError, FreeSpace, PartDraft, UNLOCK_PHRASE,
};
use octopus_core::history::History;
use octopus_core::rules::can_continue;
use octopus_system::apply::{Applied, ApplyError, Backup, Progress};
use octopus_system::peek::{PeekError, PeekResult};
use octopus_system::probe::{Probe, Unreadable};
use octopus_system::runner::RunError;

use crate::form::Form;
use crate::screens::{disks, summary};
use crate::text;
use crate::theme::Theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Disks,
    Summary,
    Applying,
    Done,
    Failed,
}

/// Something the caller has to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Number 0 is the whole disk, here and in `Release`.
    Peek {
        disk: usize,
        number: u32,
    },
    /// Unmount it.
    Release {
        disk: usize,
        number: u32,
    },
    Rescan,
    Apply,
    Restore,
    OpenShell,
    Quit,
}

#[derive(Debug)]
pub enum Msg {
    Key(KeyEvent),
    Mouse(MouseEvent),
    Resize(u16, u16),
    Peeked(Result<PeekResult, PeekError>),
    Released(Result<(), RunError>),
    Rescanned(Result<Probe, RunError>),
    Progress(Progress),
    Applied(Result<Applied, ApplyError>),
    /// How it went on every disk that could go back.
    Restored(Vec<(String, Result<(), RunError>)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Disks,
    Table,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    NewTable,
    Reread,
    Release { number: u32 },
    Quit,
}

#[derive(Clone, Debug)]
pub enum Dialog {
    Form(Form),
    Unlock {
        number: u32,
        input: String,
        wrong: bool,
    },
    Ask(Question),
    /// Something is running; nothing can be done until it ends.
    Busy(&'static str),
    Contents(PeekResult),
    Help,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restore {
    NotPossible,
    Offered,
    Running,
    Finished(Vec<(String, Result<(), String>)>),
}

impl Restore {
    pub(crate) fn can_start(&self) -> bool {
        match self {
            Self::Offered => true,
            Self::Finished(disks) => disks.iter().any(|(_, result)| result.is_err()),
            Self::NotPossible | Self::Running => false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Failure {
    pub error: ApplyError,
    pub restore: Restore,
    /// Changed disks that had no table to save.
    pub lost: Vec<String>,
}

/// A line of the partition table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// Index into `parts`.
    Part(usize),
    Free(FreeSpace),
}

pub struct App {
    history: History,
    screen: Screen,
    pub(crate) focus: Focus,
    pub(crate) dialog: Option<Dialog>,
    pub(crate) disk: usize,
    pub(crate) row: usize,
    pub(crate) message: Option<String>,
    pub(crate) phrase: String,
    pub(crate) scroll: usize,
    pub(crate) log: Vec<String>,
    pub(crate) failure: Option<Failure>,
    pub(crate) theme: Theme,
    size: (u16, u16),
    backups: Vec<Backup>,
    unreadable: Vec<Unreadable>,
    only_trying: bool,
}

impl App {
    pub fn new(probe: Probe) -> Self {
        Self {
            unreadable: probe.unreadable,
            ..Self::for_draft(Draft::from_disks(probe.disks))
        }
    }

    pub fn for_draft(draft: Draft) -> Self {
        Self {
            history: History::new(draft),
            screen: Screen::Disks,
            focus: Focus::Disks,
            dialog: None,
            disk: 0,
            row: 0,
            message: None,
            phrase: String::new(),
            scroll: 0,
            log: Vec::new(),
            failure: None,
            theme: Theme::basic(),
            size: (80, 24),
            backups: Vec::new(),
            unreadable: Vec::new(),
            only_trying: false,
        }
    }

    /// Stops at the summary, whatever is typed there.
    pub fn never_apply(&mut self) {
        self.only_trying = true;
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    pub fn draft(&self) -> &Draft {
        self.history.current()
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// The tables saved before writing, by disk.
    pub fn backups(&self) -> &[Backup] {
        &self.backups
    }

    /// The saved tables of the disks that were changed.
    pub fn to_restore(&self) -> Vec<Backup> {
        let touched = self.failure.as_ref().map(|f| f.error.touched());
        let touched = touched.unwrap_or_default();
        let backups = self.backups.iter();
        backups
            .filter(|backup| touched.contains(&backup.path))
            .cloned()
            .collect()
    }

    pub(crate) fn unreadable(&self) -> &[Unreadable] {
        &self.unreadable
    }

    pub(crate) fn only_trying(&self) -> bool {
        self.only_trying
    }

    pub(crate) fn current_disk(&self) -> Option<&DiskDraft> {
        self.draft().disks.get(self.disk)
    }

    pub(crate) fn rows(&self) -> Vec<Row> {
        self.current_disk().map(rows).unwrap_or_default()
    }

    fn selected_part(&self) -> Option<&PartDraft> {
        match self.rows().get(self.row)? {
            Row::Part(index) => self.current_disk()?.parts.get(*index),
            Row::Free(_) => None,
        }
    }

    pub fn update(&mut self, msg: Msg) -> Option<Effect> {
        match msg {
            Msg::Key(key) => return self.key(key),
            Msg::Mouse(mouse) => self.mouse(mouse),
            Msg::Resize(width, height) => self.size = (width, height),
            Msg::Peeked(Ok(found)) => self.dialog = Some(Dialog::Contents(found)),
            Msg::Peeked(Err(error)) => {
                self.dialog = None;
                self.message = Some(text::peek_error(&error));
            }
            Msg::Released(Ok(())) => return Some(self.reread()),
            Msg::Released(Err(error)) => {
                self.dialog = None;
                self.message = Some(format!("No se pudo desmontar: {}", error.reason()));
            }
            Msg::Rescanned(Ok(probe)) => {
                self.unreadable = probe.unreadable;
                self.history = History::new(Draft::from_disks(probe.disks));
                self.dialog = None;
                self.focus = Focus::Disks;
                self.disk = 0;
                self.row = 0;
                self.message = Some("Discos leídos de nuevo.".into());
            }
            Msg::Rescanned(Err(error)) => {
                self.dialog = None;
                self.message = Some(format!("No se pudieron leer los discos: {error}"));
            }
            Msg::Progress(progress) => {
                self.log.push(text::progress(&progress));
                if let Progress::BackedUp(backup) = progress {
                    self.backups.push(backup);
                }
            }
            Msg::Applied(Ok(applied)) => {
                self.backups = applied.backups;
                self.screen = Screen::Done;
            }
            Msg::Applied(Err(error)) => {
                let mut lost = error.touched();
                lost.retain(|disk| self.backups.iter().all(|b| b.path != *disk));
                self.failure = Some(Failure {
                    error,
                    restore: Restore::NotPossible,
                    lost,
                });
                if !self.to_restore().is_empty()
                    && let Some(failure) = &mut self.failure
                {
                    failure.restore = Restore::Offered;
                }
                self.screen = Screen::Failed;
            }
            Msg::Restored(disks) => {
                if let Some(failure) = &mut self.failure {
                    let disks = disks.into_iter();
                    let disks = disks.map(|(path, r)| (path, r.map_err(|e| e.to_string())));
                    failure.restore = Restore::Finished(disks.collect());
                }
            }
        }
        None
    }

    /// Nothing may interrupt a write, nor leave a partition mounted.
    fn is_busy(&self) -> bool {
        let restoring = self
            .failure
            .as_ref()
            .is_some_and(|f| f.restore == Restore::Running);
        self.screen == Screen::Applying
            || matches!(self.dialog, Some(Dialog::Busy(_)))
            || self.screen == Screen::Failed && restoring
    }

    fn key(&mut self, key: KeyEvent) -> Option<Effect> {
        if self.is_busy() {
            return None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return (key.code == KeyCode::Char('c')).then_some(Effect::Quit);
        }
        if key.modifiers.contains(KeyModifiers::ALT) {
            return None;
        }
        self.message = None;
        if let Some(dialog) = self.dialog.take() {
            return self.dialog_key(dialog, key.code);
        }
        match self.screen {
            Screen::Disks => self.disks_key(key.code),
            Screen::Summary => self.summary_key(key.code),
            Screen::Applying => None,
            Screen::Done => {
                let leave = matches!(key.code, KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q'));
                leave.then_some(Effect::Quit)
            }
            Screen::Failed => self.failed_key(key.code),
        }
    }

    fn disks_key(&mut self, code: KeyCode) -> Option<Effect> {
        let part = self.selected_part().map(|p| (p.part.number, p.action));
        let in_table = self.focus == Focus::Table;
        match code {
            KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
            KeyCode::Home => self.select(0),
            KeyCode::End => self.select(usize::MAX),
            KeyCode::Tab | KeyCode::BackTab => {
                self.focus = if in_table { Focus::Disks } else { Focus::Table };
            }
            KeyCode::Left | KeyCode::Char('h') => self.focus = Focus::Disks,
            KeyCode::Right | KeyCode::Char('l') if !in_table => self.focus = Focus::Table,
            KeyCode::Right | KeyCode::Char('l') => {
                if can_continue(self.draft()) {
                    self.screen = Screen::Summary;
                    self.phrase.clear();
                    self.scroll = 0;
                }
            }
            KeyCode::Enter if !in_table => self.focus = Focus::Table,
            KeyCode::Enter if part.is_some() => self.open_edit(),
            KeyCode::Enter | KeyCode::Char('n') => self.open_new(),
            KeyCode::Char('e') => self.open_edit(),
            KeyCode::Char('d') => match part {
                Some((number, _)) => self.edit(|disk| disk.delete(number)),
                None => self.say("Elegí una partición para borrar."),
            },
            KeyCode::Char('v') => match part {
                Some((_, Action::Create)) => self.say("Todavía no existe: no hay nada para mirar."),
                Some((number, _)) => {
                    self.dialog = Some(Dialog::Busy("Mirando adentro, sin escribir…"));
                    let disk = self.disk;
                    return Some(Effect::Peek { disk, number });
                }
                None if self.whole_content() => {
                    self.dialog = Some(Dialog::Busy("Mirando adentro, sin escribir…"));
                    let disk = self.disk;
                    return Some(Effect::Peek { disk, number: 0 });
                }
                None => self.say("Elegí una partición para mirar."),
            },
            KeyCode::Char('m') => self.ask_release(),
            KeyCode::Char('t') => self.ask_new_table(),
            KeyCode::Char('L') => self.open_unlock(),
            KeyCode::Char('u') => {
                if !self.history.undo() {
                    self.say("No hay nada para deshacer.");
                }
                self.clamp();
            }
            KeyCode::Char('r') => {
                if !self.history.redo() {
                    self.say("No hay nada para rehacer.");
                }
                self.clamp();
            }
            KeyCode::F(5) if self.has_edits() => self.dialog = Some(Dialog::Ask(Question::Reread)),
            KeyCode::F(5) => return Some(self.reread()),
            KeyCode::F(1) => self.dialog = Some(Dialog::Help),
            KeyCode::Esc | KeyCode::Char('q') => self.dialog = Some(Dialog::Ask(Question::Quit)),
            _ => {}
        }
        None
    }

    fn summary_key(&mut self, code: KeyCode) -> Option<Effect> {
        match code {
            KeyCode::Esc => self.screen = Screen::Disks,
            KeyCode::Down => self.scroll_by(1),
            KeyCode::Up => self.scroll_by(-1),
            KeyCode::PageDown => self.scroll_by(10),
            KeyCode::PageUp => self.scroll_by(-10),
            KeyCode::Backspace => {
                self.phrase.pop();
            }
            KeyCode::Char(c) => self.phrase.push(c),
            KeyCode::Enter if self.phrase.is_empty() => {}
            KeyCode::Enter if self.phrase.trim() != confirmation_phrase(self.draft()) => {
                self.say("No coincide. Va igual que arriba, con mayúsculas.");
            }
            KeyCode::Enter if self.only_trying => {
                self.say("Es una prueba: no escribe en ningún disco. Hasta acá llega.");
            }
            KeyCode::Enter => {
                self.screen = Screen::Applying;
                self.log.clear();
                self.backups.clear();
                self.failure = None;
                return Some(Effect::Apply);
            }
            _ => {}
        }
        None
    }

    fn failed_key(&mut self, code: KeyCode) -> Option<Effect> {
        let failure = self.failure.as_mut()?;
        match code {
            KeyCode::Char('r') if failure.restore.can_start() => {
                failure.restore = Restore::Running;
                Some(Effect::Restore)
            }
            KeyCode::Char('s') => Some(Effect::OpenShell),
            KeyCode::Char('q') => Some(Effect::Quit),
            KeyCode::Esc if nothing_written(&failure.error) => {
                self.screen = Screen::Disks;
                None
            }
            _ => None,
        }
    }

    /// `dialog` was taken out: whatever stays open has to be put back.
    fn dialog_key(&mut self, dialog: Dialog, code: KeyCode) -> Option<Effect> {
        if code == KeyCode::Esc {
            return None;
        }
        match dialog {
            Dialog::Form(mut form) => {
                if code != KeyCode::Enter {
                    form.key(code);
                    self.dialog = Some(Dialog::Form(form));
                } else if let Err(error) = self.submit(&form) {
                    form.error = Some(error);
                    self.dialog = Some(Dialog::Form(form));
                }
                self.clamp();
            }
            Dialog::Unlock {
                number,
                mut input,
                mut wrong,
            } => {
                match code {
                    KeyCode::Enter => {
                        let disk = self.disk;
                        let unlocked = self
                            .history
                            .edit(|draft| draft.disks[disk].unlock(number, input.trim()));
                        if unlocked.is_ok() {
                            return None;
                        }
                        wrong = true;
                        input.clear();
                    }
                    KeyCode::Char(c) => {
                        wrong = false;
                        input.push(c);
                    }
                    KeyCode::Backspace => {
                        input.pop();
                    }
                    _ => {}
                }
                self.dialog = Some(Dialog::Unlock {
                    number,
                    input,
                    wrong,
                });
            }
            Dialog::Ask(question) if code == KeyCode::Enter => match question {
                Question::NewTable => self.edit(DiskDraft::replace_table),
                Question::Reread => return Some(self.reread()),
                Question::Release { number } => {
                    self.dialog = Some(Dialog::Busy("Desmontando…"));
                    let disk = self.disk;
                    return Some(Effect::Release { disk, number });
                }
                Question::Quit => return Some(Effect::Quit),
            },
            Dialog::Ask(_) => self.dialog = Some(dialog),
            Dialog::Busy(_) | Dialog::Contents(_) | Dialog::Help => {}
        }
        None
    }

    fn say(&mut self, message: &str) {
        self.message = Some(message.into());
    }

    fn edit(&mut self, change: impl FnOnce(&mut DiskDraft) -> Result<(), EditError>) {
        let disk = self.disk;
        if disk < self.draft().disks.len()
            && let Err(error) = self.history.edit(|draft| change(&mut draft.disks[disk]))
        {
            self.say(text::edit_error(error));
        }
        self.clamp();
    }

    fn submit(&mut self, form: &Form) -> Result<(), String> {
        let mut changed = self.draft().clone();
        let disk = changed.disks.get_mut(self.disk);
        form.apply(disk.ok_or("Ese disco ya no está.")?)?;
        let result = self.history.edit(|draft| {
            *draft = changed;
            Ok(())
        });
        result.map_err(|e| text::edit_error(e).into())
    }

    fn open_new(&mut self) {
        match self.rows().get(self.row) {
            Some(Row::Free(space)) => self.dialog = Some(Dialog::Form(Form::create(space.clone()))),
            _ => self.say("Elegí un espacio libre para crear una partición."),
        }
    }

    fn open_edit(&mut self) {
        match (self.current_disk(), self.selected_part()) {
            (Some(disk), Some(part)) => {
                self.dialog = Some(Dialog::Form(Form::edit(disk, part)));
            }
            _ => self.say("Elegí una partición para editar."),
        }
    }

    fn open_unlock(&mut self) {
        let number = self.selected_part().map(|p| p.part.number);
        match number.filter(|n| self.current_disk().is_some_and(|d| d.is_locked(*n))) {
            Some(number) => {
                self.dialog = Some(Dialog::Unlock {
                    number,
                    input: String::new(),
                    wrong: false,
                });
            }
            None => self.say("Ahí no hay ningún candado."),
        }
    }

    fn ask_new_table(&mut self) {
        let Some(disk) = self.current_disk() else {
            return;
        };
        if disk.parts.iter().any(|p| disk.is_locked(p.part.number)) {
            self.say("Hay particiones con candado: no se puede vaciar este disco.");
        } else {
            self.dialog = Some(Dialog::Ask(Question::NewTable));
        }
    }

    /// The chosen line is a filesystem that fills the disk.
    fn whole_content(&self) -> bool {
        let free = matches!(self.rows().get(self.row), Some(Row::Free(_)));
        let mut disk = self.current_disk().into_iter();
        free && disk.any(|d| d.disk.content.is_some() && !d.new_table)
    }

    /// What holds the chosen line, and its number.
    pub(crate) fn chosen_use(&self) -> Option<(u32, &str)> {
        let disk = &self.current_disk()?.disk;
        let number = match self.selected_part() {
            Some(part) => part.part.number,
            None if self.whole_content() => 0,
            None => return None,
        };
        let mut parts = disk.table.partitions.iter();
        let by = match number {
            0 => disk.in_use.as_deref(),
            _ => parts.find(|p| p.number == number)?.in_use.as_deref(),
        };
        Some((number, by?))
    }

    /// Only what a file manager mounts: the rest belongs to the live system.
    fn ask_release(&mut self) {
        let external = |by: &str| {
            let mut places = ["/run/media", "/media", "/mnt"].iter();
            places.any(|place| {
                by.strip_prefix(place)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
        };
        match self.chosen_use() {
            None => self.say("Eso no está montado."),
            Some((number, by)) if external(by) => {
                self.dialog = Some(Dialog::Ask(Question::Release { number }));
            }
            Some(_) => self.say("Eso lo está usando el sistema: no se puede desmontar desde acá."),
        }
    }

    fn has_edits(&self) -> bool {
        let disks = self.draft().disks.iter().map(|d| d.disk.clone()).collect();
        *self.draft() != Draft::from_disks(disks)
    }

    fn reread(&mut self) -> Effect {
        self.dialog = Some(Dialog::Busy("Leyendo los discos…"));
        Effect::Rescan
    }

    fn move_by(&mut self, step: isize) {
        let now = match self.focus {
            Focus::Disks => self.disk,
            Focus::Table => self.row,
        };
        self.select(now.saturating_add_signed(step));
    }

    fn select(&mut self, index: usize) {
        match self.focus {
            Focus::Disks => self.select_disk(index),
            Focus::Table => self.row = index,
        }
        self.clamp();
    }

    fn select_disk(&mut self, index: usize) {
        let index = index.min(self.draft().disks.len().saturating_sub(1));
        if index != self.disk {
            self.disk = index;
            self.row = 0;
        }
    }

    fn clamp(&mut self) {
        self.row = self.row.min(self.rows().len().saturating_sub(1));
    }

    fn scroll_by(&mut self, step: isize) {
        let max = summary::max_scroll(self, self.size.into());
        self.scroll = self.scroll.saturating_add_signed(step).min(max);
    }

    fn mouse(&mut self, mouse: MouseEvent) {
        if self.is_busy() || self.dialog.is_some() {
            return;
        }
        let step = match mouse.kind {
            MouseEventKind::ScrollDown => 1,
            MouseEventKind::ScrollUp => -1,
            MouseEventKind::Down(MouseButton::Left) => 0,
            _ => return,
        };
        match self.screen {
            Screen::Summary => self.scroll_by(step),
            Screen::Disks if step != 0 => self.move_by(step),
            Screen::Disks => match disks::hit(self, self.size.into(), mouse.column, mouse.row) {
                Some(disks::Hit::Disk(index)) => {
                    self.focus = Focus::Disks;
                    self.select_disk(index);
                }
                Some(disks::Hit::Row(index)) => {
                    self.focus = Focus::Table;
                    self.row = index;
                    self.clamp();
                }
                None => {}
            },
            _ => {}
        }
    }
}

pub(crate) fn nothing_written(error: &ApplyError) -> bool {
    error.touched().is_empty() && !matches!(error, ApplyError::Format { .. })
}

/// Partitions and free spaces in the order they have on the disk.
pub(crate) fn rows(disk: &DiskDraft) -> Vec<Row> {
    let parts = disk.parts.iter().enumerate();
    let mut rows: Vec<(u64, Row)> = parts
        .map(|(index, p)| (p.part.start, Row::Part(index)))
        .collect();
    let free = disk.free_spaces().into_iter();
    rows.extend(free.map(|space| (space.start, Row::Free(space))));
    rows.sort_by_key(|(start, _)| *start);
    rows.into_iter().map(|(_, row)| row).collect()
}

/// What the unlock dialog asks for.
pub(crate) const PHRASE: &str = UNLOCK_PHRASE;
