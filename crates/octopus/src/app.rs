//! What the screens show and how they answer. It neither reads disks nor
//! draws: what takes time leaves as an `Effect` and comes back as a `Msg`.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use octopus_core::confirm::confirmation_phrase;
use octopus_core::draft::{
    Action, DiskDraft, Draft, EditError, FreeSpace, PartDraft, UNLOCK_PHRASE,
};
use octopus_core::history::History;
use octopus_core::plan::Owner;
use octopus_core::rules::can_continue;
use octopus_system::apply::Backup;
use octopus_system::apply::is_virtual_disk;
use octopus_system::journal::{Outcome, Unfinished};
use octopus_system::peek::{HomeFolder, PeekError, PeekResult};
use octopus_system::preflight::{PreflightError, Resolved};
use octopus_system::probe::{Probe, Unreadable};
use octopus_system::runner::RunError;
use octopus_system::steps::{Event, Step};

use crate::form::Form;
use crate::installing::{Installation, installing_key};
use crate::screens::{disks, install, locale, network, software, summary, user};
use crate::text;
use crate::theme::Theme;
use crate::wizard::{Homes, Network, Setup, Wizard};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Screen {
    Locale,
    Network,
    Disks,
    Software,
    User,
    Summary,
    Installing,
    Finished,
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
    CheckNetwork,
    OpenNmtui,
    ReadHomes,
    ListSubvolumes {
        disk: usize,
        number: u32,
    },
    /// Everything that can fail without having touched a disk.
    Check,
    Install {
        from: Step,
    },
    Restore,
    OpenShell,
    Reboot,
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
    Online(bool),
    Homes(Result<Vec<HomeFolder>, PeekError>),
    Subvolumes(Result<Vec<String>, PeekError>),
    Checked(Result<Resolved, PreflightError>),
    Installing(Event),
    Ended(Outcome),
    /// How it went on every disk that could go back.
    Restored(Vec<(String, Result<(), RunError>)>),
    /// The answer to what was asked at that moment; late ones do not count.
    Answer(u32, Box<Msg>),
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
    Release {
        number: u32,
    },
    /// The folder of the chosen name already exists.
    UseHome {
        owner: Owner,
    },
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
    Subvolume {
        number: u32,
        /// The first one is the root of the filesystem.
        options: Vec<String>,
        chosen: usize,
    },
    Unfinished(Unfinished),
    Help,
}

/// How far it can go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Real,
    /// Real disks, but it stops after the checks.
    DryRun,
    /// The same, because it does not install on such a computer yet.
    Preview,
    /// Nothing is real.
    Demo,
}

impl Mode {
    pub fn choose(demo: bool, dry_run: bool, virtual_machine: bool, disks: &[&str]) -> Self {
        match (demo, dry_run) {
            (true, _) => Self::Demo,
            (_, true) => Self::DryRun,
            _ if virtual_machine && disks.iter().any(|disk| is_virtual_disk(disk)) => Self::Real,
            _ => Self::Preview,
        }
    }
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

/// A line of the partition table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// Index into `parts`.
    Part(usize),
    Free(FreeSpace),
}

pub struct App {
    history: History,
    pub(crate) screen: Screen,
    pub(crate) setup: Setup,
    pub(crate) wizard: Wizard,
    pub(crate) focus: Focus,
    pub(crate) dialog: Option<Dialog>,
    pub(crate) disk: usize,
    pub(crate) row: usize,
    pub(crate) message: Option<String>,
    pub(crate) phrase: String,
    pub(crate) scroll: usize,
    /// What the last check said; None while it runs.
    pub(crate) checked: Option<Result<Resolved, PreflightError>>,
    /// The phrase was accepted: only the check is missing.
    confirmed: bool,
    pub(crate) installation: Option<Installation>,
    pub(crate) theme: Theme,
    pub(crate) size: (u16, u16),
    unreadable: Vec<Unreadable>,
    /// The stick of the live system may be among the disks.
    pub(crate) unknown_stick: bool,
    pub(crate) mode: Mode,
    ticket: u32,
}

impl App {
    pub fn new(probe: Probe, setup: Setup) -> Self {
        Self {
            unreadable: probe.unreadable,
            unknown_stick: probe.boot.unknown,
            screen: Screen::Locale,
            setup,
            ..Self::for_draft(Draft::from_disks(probe.disks))
        }
    }

    /// An example that is already choosing disks.
    pub fn for_draft(draft: Draft) -> Self {
        Self {
            history: History::new(draft),
            screen: Screen::Disks,
            setup: Setup::example(),
            wizard: Wizard::default(),
            focus: Focus::Disks,
            dialog: None,
            disk: 0,
            row: 0,
            message: None,
            phrase: String::new(),
            scroll: 0,
            checked: None,
            confirmed: false,
            installation: None,
            theme: Theme::basic(),
            size: (80, 24),
            unreadable: Vec::new(),
            unknown_stick: false,
            mode: Mode::Real,
            ticket: 0,
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    /// Told before anything else.
    pub fn tell_unfinished(&mut self, unfinished: Unfinished) {
        self.dialog = Some(Dialog::Unfinished(unfinished));
    }

    /// After `Effect::OpenNmtui`.
    pub fn back_from_nmtui(&mut self) -> Option<Effect> {
        self.go_to(Screen::Network)
    }

    pub fn has_started(&self) -> bool {
        self.installation.is_some()
    }

    pub fn draft(&self) -> &Draft {
        self.history.current()
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// Goes back with the answer, in `Msg::Answer`.
    pub fn ticket(&self) -> u32 {
        self.ticket
    }

    /// The saved tables of the disks that were changed.
    pub fn to_restore(&self) -> Vec<Backup> {
        let installation = self.installation.as_ref();
        installation
            .map(Installation::to_restore)
            .unwrap_or_default()
    }

    /// There is no way to install here.
    pub(crate) fn unsupported(&self) -> bool {
        !self.setup.machine.uefi || !self.setup.machine.x86_64
    }

    pub(crate) fn unreadable(&self) -> &[Unreadable] {
        &self.unreadable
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
            Msg::Answer(ticket, _) if ticket != self.ticket => {}
            Msg::Answer(_, msg) => return self.update(*msg),
            Msg::Key(key) => {
                let effect = self.key(key);
                if effect == Some(Effect::Quit) {
                    self.wizard.wipe();
                }
                return effect;
            }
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
                self.unknown_stick = probe.boot.unknown;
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
            Msg::Online(yes) => {
                self.wizard.network = if yes {
                    Network::Online
                } else {
                    Network::Offline
                };
            }
            Msg::Homes(found) => {
                self.wizard.homes = match found {
                    Ok(homes) => Homes::Known(homes),
                    Err(error) => Homes::Failed(text::peek_error(&error)),
                };
            }
            Msg::Subvolumes(found) => self.offer_subvolumes(found),
            Msg::Checked(result) => return self.checked(result),
            Msg::Installing(event) => {
                if let Some(installation) = &mut self.installation {
                    installation.note(event);
                }
            }
            Msg::Ended(outcome) => {
                let good = !matches!(
                    outcome,
                    Outcome::Stopped { .. } | Outcome::Interrupted { .. }
                );
                if let Some(installation) = &mut self.installation {
                    installation.end(outcome);
                }
                if good {
                    self.screen = Screen::Finished;
                }
            }
            Msg::Restored(disks) => {
                if let Some(installation) = &mut self.installation {
                    installation.restored(disks);
                }
            }
        }
        None
    }

    /// Nothing may interrupt a write, nor leave a partition mounted.
    fn is_busy(&self) -> bool {
        matches!(self.dialog, Some(Dialog::Busy(_)))
            || self
                .installation
                .as_ref()
                .is_some_and(Installation::is_running)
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
        if self.unsupported() {
            let leave = matches!(key.code, KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q'));
            return leave.then_some(Effect::Quit);
        }
        self.message = None;
        if let Some(dialog) = self.dialog.take() {
            return self.dialog_key(dialog, key.code);
        }
        match self.screen {
            Screen::Locale => self.locale_key(key.code),
            Screen::Network => self.network_key(key.code),
            Screen::Disks => self.disks_key(key.code),
            Screen::Software => self.software_key(key.code),
            Screen::User => self.user_key(key.code),
            Screen::Summary => self.summary_key(key.code),
            Screen::Installing => installing_key(self, key.code),
            Screen::Finished => match key.code {
                KeyCode::Enter => Some(Effect::Reboot),
                KeyCode::Char('q') | KeyCode::Esc => Some(Effect::Quit),
                KeyCode::Down => {
                    self.scroll_by(1);
                    None
                }
                KeyCode::Up => {
                    self.scroll_by(-1);
                    None
                }
                _ => None,
            },
        }
    }

    fn checked(&mut self, result: Result<Resolved, PreflightError>) -> Option<Effect> {
        let good = result.is_ok();
        self.checked = Some(result);
        if !std::mem::take(&mut self.confirmed) {
            return None;
        }
        self.dialog = None;
        if !good {
            self.phrase.clear();
            self.scroll = usize::MAX;
            self.scroll_by(0);
            self.say("No se tocó ningún disco. Con F5 se prueba de nuevo.");
            return None;
        }
        let why = match self.mode {
            Mode::Real | Mode::Demo => None,
            Mode::DryRun => Some("Es una prueba: no escribe en ningún disco. Hasta acá llega."),
            Mode::Preview => {
                Some("Por ahora instala solo en máquinas virtuales, en discos VirtIO (/dev/vda).")
            }
        };
        if let Some(why) = why {
            self.say(why);
            return None;
        }
        let from = Step::Partitions;
        self.installation = Some(Installation::new(self.plan()?));
        self.screen = Screen::Installing;
        self.scroll = 0;
        self.phrase.clear();
        Some(Effect::Install { from })
    }

    /// Asks again for what is needed before writing.
    pub(crate) fn check(&mut self) -> Effect {
        self.ticket += 1;
        self.checked = None;
        Effect::Check
    }

    pub(crate) fn next_ticket(&mut self) {
        self.ticket += 1;
    }

    fn offer_subvolumes(&mut self, found: Result<Vec<String>, PeekError>) {
        self.dialog = None;
        let Some(number) = self.selected_part().map(|p| p.part.number) else {
            return;
        };
        match found {
            Err(error) => self.message = Some(text::peek_error(&error)),
            Ok(found) if found.is_empty() => {}
            Ok(found) => {
                let now = self.selected_part().and_then(|p| p.subvol.clone());
                let mut options = vec![String::new()];
                options.extend(found);
                let now = now.unwrap_or_default();
                let chosen = options.iter().position(|o| *o == now).unwrap_or(0);
                self.dialog = Some(Dialog::Subvolume {
                    number,
                    options,
                    chosen,
                });
            }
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
                    return self.go_to(Screen::Software);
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
            KeyCode::Esc => return self.go_to(Screen::Network),
            KeyCode::Char('q') => self.dialog = Some(Dialog::Ask(Question::Quit)),
            _ => {}
        }
        None
    }

    fn summary_key(&mut self, code: KeyCode) -> Option<Effect> {
        match code {
            KeyCode::Esc => return self.go_to(Screen::User),
            KeyCode::F(5) => return Some(self.check()),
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
            KeyCode::Enter => {
                self.confirmed = true;
                self.dialog = Some(Dialog::Busy("Comprobando internet, paquetes y espacio…"));
                // the one that is running will do
                if self.checked.is_some() {
                    return Some(self.check());
                }
            }
            _ => {}
        }
        None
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
                } else if let Some(number) = form.number().filter(|n| self.asks_subvolume(*n)) {
                    self.dialog = Some(Dialog::Busy("Mirando los subvolúmenes, sin escribir…"));
                    let disk = self.disk;
                    return Some(Effect::ListSubvolumes { disk, number });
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
                Question::UseHome { owner } => return self.use_home(owner),
                Question::Quit => return Some(Effect::Quit),
            },
            Dialog::Ask(_) => self.dialog = Some(dialog),
            Dialog::Subvolume {
                number,
                options,
                mut chosen,
            } => {
                match code {
                    KeyCode::Enter => {
                        let name = options.into_iter().nth(chosen);
                        let name = name.filter(|name| !name.is_empty());
                        self.edit(|disk| disk.set_subvol(number, name));
                        return None;
                    }
                    KeyCode::Up | KeyCode::Char('k') => chosen = chosen.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => {
                        chosen = (chosen + 1).min(options.len() - 1);
                    }
                    _ => {}
                }
                self.dialog = Some(Dialog::Subvolume {
                    number,
                    options,
                    chosen,
                });
            }
            Dialog::Busy(_) | Dialog::Contents(_) | Dialog::Unfinished(_) | Dialog::Help => {}
        }
        None
    }

    pub(crate) fn say(&mut self, message: &str) {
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

    pub(crate) fn scroll_by(&mut self, step: isize) {
        let max = match self.screen {
            Screen::Summary => summary::max_scroll(self, self.size.into()),
            _ => install::max_scroll(self, self.size.into()),
        };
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
            Screen::Summary | Screen::Installing | Screen::Finished => self.scroll_by(step),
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
            screen if step == 0 => {
                let page = match screen {
                    Screen::Locale => locale::page(self),
                    Screen::Network => network::page(self),
                    Screen::Software => software::page(self),
                    _ => user::page(self),
                };
                if let Some(field) = page.hit(self.size.into(), mouse.column, mouse.row) {
                    self.wizard.field = field;
                }
            }
            _ => {}
        }
    }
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
