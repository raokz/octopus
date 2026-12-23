//! Everything that is chosen outside of the disks, and the keys that choose it.

use crossterm::event::KeyCode;
use octopus_core::component::{Catalog, Component, Kind};
use octopus_core::disk::FsKind;
use octopus_core::draft::Action;
use octopus_core::names::{check_hostname, check_password, check_user};
use octopus_core::plan::{
    CpuLevel, FIRST_USER_ID, InstallPlan, LOCALES, Owner, SystemChoices, UserChoices,
    cache_on_root, keyboards, windows_boot,
};
use octopus_core::size::GIB;
use octopus_system::machine::Machine;
use octopus_system::peek::HomeFolder;
use octopus_system::secret::Secret;
use zeroize::Zeroizing;

use crate::app::{App, Dialog, Effect, Question, Screen};
use crate::text;

/// Longer than any password, so that typing never moves it to another place
/// in memory and leaves a copy behind.
const PASSWORD_ROOM: usize = 1024;
const LONGEST_PASSWORD: usize = 200;
/// Numbers from here on are not of people.
const LAST_USER_ID: u32 = 60_000;

/// What does not change while the program is open.
#[derive(Clone, Debug)]
pub struct Setup {
    pub machine: Machine,
    pub catalog: Catalog,
    pub timezones: Vec<String>,
    /// Layout of the live system, when it says so.
    pub keyboard: Option<String>,
}

impl Setup {
    /// A computer like the one this was made for.
    pub fn example() -> Self {
        let default = SystemChoices::default();
        Self {
            machine: Machine {
                uefi: true,
                x86_64: true,
                cpu: CpuLevel::Znver4,
                amd_cpu: true,
                amd_gpu: true,
                memory_bytes: 32 * GIB,
            },
            catalog: Catalog::embedded().unwrap_or_else(|error| panic!("{error}")),
            timezones: vec![
                "America/Argentina/Buenos_Aires".into(),
                "America/Argentina/Cordoba".into(),
                "America/Montevideo".into(),
                "Europe/Madrid".into(),
            ],
            keyboard: Some(default.keyboard.layout),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    Checking,
    Online,
    Offline,
}

/// The folders of a /home that is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Homes {
    None,
    Reading,
    Known(Vec<HomeFolder>),
    Failed(String),
}

pub struct Wizard {
    pub system: SystemChoices,
    pub compositor: String,
    pub shell: Option<String>,
    pub user_name: String,
    pub autologin: bool,
    /// Accepted for this name.
    pub(crate) reuse: Option<(String, Owner)>,
    pub(crate) password: Zeroizing<String>,
    pub(crate) repeat: Zeroizing<String>,
    pub(crate) visible: bool,
    /// Active line of the current screen.
    pub(crate) field: usize,
    pub(crate) filter: String,
    pub(crate) trial: String,
    pub(crate) network: Network,
    pub(crate) homes: Homes,
}

fn empty_password() -> Zeroizing<String> {
    Zeroizing::new(String::with_capacity(PASSWORD_ROOM))
}

impl Default for Wizard {
    fn default() -> Self {
        Self {
            system: SystemChoices::default(),
            compositor: "mango".into(),
            shell: None,
            user_name: String::new(),
            autologin: false,
            reuse: None,
            password: empty_password(),
            repeat: empty_password(),
            visible: false,
            field: 0,
            filter: String::new(),
            trial: String::new(),
            network: Network::Checking,
            homes: Homes::None,
        }
    }
}

pub(crate) const LANGUAGE: usize = 0;
pub(crate) const KEYBOARD: usize = 1;
pub(crate) const TIMEZONE: usize = 2;
pub(crate) const TRIAL: usize = 3;

pub(crate) const NAME: usize = 0;
pub(crate) const PASSWORD: usize = 1;
pub(crate) const REPEAT: usize = 2;
pub(crate) const HOSTNAME: usize = 3;
pub(crate) const AUTOLOGIN: usize = 4;

/// The next or the previous one, going around.
fn turn<T: PartialEq>(options: &[T], now: &T, step: isize) -> usize {
    let index = options.iter().position(|option| option == now);
    index.map_or(0, |i| {
        (i as isize + step).rem_euclid(options.len().max(1) as isize) as usize
    })
}

/// The letters that also move.
fn arrow(letter: char) -> KeyCode {
    match letter {
        'h' => KeyCode::Left,
        'j' => KeyCode::Down,
        'k' => KeyCode::Up,
        'l' => KeyCode::Right,
        other => KeyCode::Char(other),
    }
}

impl App {
    /// None while something is missing.
    pub fn plan(&self) -> Option<InstallPlan> {
        if let Some(installation) = &self.installation {
            return Some(installation.plan.clone());
        }
        let wizard = &self.wizard;
        let ready = octopus_core::rules::can_continue(self.draft())
            && check_user(&wizard.user_name).is_ok()
            && check_hostname(&wizard.system.hostname).is_ok();
        let accepted = wizard.reuse.as_ref();
        let reuse = accepted.filter(|(name, _)| *name == wizard.user_name);
        ready.then(|| InstallPlan {
            cpu: self.setup.machine.cpu,
            system: wizard.system.clone(),
            user: UserChoices {
                name: wizard.user_name.clone(),
                autologin: wizard.autologin,
                reuse: reuse.map(|(_, owner)| *owner),
                fresh_id: self.free_id(),
                cache_on_root: cache_on_root(self.draft()),
            },
            compositor: wizard.compositor.clone(),
            shell: wizard.shell.clone(),
            windows_boot: windows_boot(self.draft()),
            draft: self.draft().clone(),
        })
    }

    /// The password, which is no longer here afterwards.
    pub fn take_password(&mut self) -> Secret {
        let secret = Secret::new(std::mem::take(&mut *self.wizard.password));
        self.wizard.wipe();
        secret
    }

    pub fn has_password(&self) -> bool {
        !self.wizard.password.is_empty() || !self.wizard.repeat.is_empty()
    }

    /// The files of everyone in a kept /home stay theirs.
    fn free_id(&self) -> u32 {
        let Homes::Known(homes) = &self.wizard.homes else {
            return FIRST_USER_ID;
        };
        let ids = homes
            .iter()
            .flat_map(|home| [home.owner.uid, home.owner.gid]);
        let people = ids.filter(|id| (FIRST_USER_ID..LAST_USER_ID).contains(id));
        people.max().map_or(FIRST_USER_ID, |last| last + 1)
    }

    pub(crate) fn go_to(&mut self, screen: Screen) -> Option<Effect> {
        self.screen = screen;
        self.scroll = 0;
        self.wizard.field = 0;
        self.wizard.visible = false;
        self.next_ticket();
        match screen {
            Screen::Network => {
                self.wizard.network = Network::Checking;
                Some(Effect::CheckNetwork)
            }
            Screen::User => {
                let kept = self.draft().disks.iter().flat_map(|d| &d.parts);
                let mut kept = kept.filter(|p| p.action == Action::Keep);
                let has_home = kept.any(|p| p.mount.as_deref() == Some("/home"));
                self.wizard.homes = if has_home {
                    Homes::Reading
                } else {
                    Homes::None
                };
                has_home.then_some(Effect::ReadHomes)
            }
            Screen::Summary => {
                self.phrase.clear();
                Some(self.check())
            }
            _ => None,
        }
    }

    pub(crate) fn locale_key(&mut self, code: KeyCode) -> Option<Effect> {
        let field = self.wizard.field;
        let code = match code {
            KeyCode::Char(c) if field < TIMEZONE => arrow(c),
            other => other,
        };
        match code {
            KeyCode::Up | KeyCode::BackTab => self.wizard.field = field.saturating_sub(1),
            KeyCode::Down | KeyCode::Tab => self.wizard.field = (field + 1).min(TRIAL),
            KeyCode::Left => self.locale_turn(-1),
            KeyCode::Right => self.locale_turn(1),
            KeyCode::Char(c) if field == TIMEZONE => {
                self.wizard.filter.push(c);
                self.choose_found_timezone();
            }
            KeyCode::Backspace if field == TIMEZONE => {
                self.wizard.filter.pop();
                self.choose_found_timezone();
            }
            KeyCode::Char(c) if field == TRIAL => self.wizard.trial.push(c),
            KeyCode::Backspace if field == TRIAL => {
                self.wizard.trial.pop();
            }
            KeyCode::Enter => return self.go_to(Screen::Network),
            KeyCode::Esc => self.dialog = Some(Dialog::Ask(Question::Quit)),
            KeyCode::F(1) => self.dialog = Some(Dialog::Help),
            _ => {}
        }
        None
    }

    fn locale_turn(&mut self, step: isize) {
        let system = &mut self.wizard.system;
        match self.wizard.field {
            LANGUAGE => {
                let next = turn(&LOCALES.map(String::from), &system.locale, step);
                system.locale = LOCALES[next].into();
            }
            KEYBOARD => {
                let mut options = keyboards();
                let next = turn(&options, &system.keyboard, step);
                system.keyboard = options.swap_remove(next);
            }
            TIMEZONE => {
                let found = self.found_timezones();
                let next = turn(&found, &self.wizard.system.timezone, step);
                if let Some(zone) = found.get(next) {
                    self.wizard.system.timezone.clone_from(zone);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn found_timezones(&self) -> Vec<String> {
        let wanted = self.wizard.filter.to_lowercase().replace(' ', "_");
        let zones = self.setup.timezones.iter();
        let found = zones.filter(|zone| zone.to_lowercase().contains(&wanted));
        found.cloned().collect()
    }

    fn choose_found_timezone(&mut self) {
        let found = self.found_timezones();
        if !found.contains(&self.wizard.system.timezone)
            && let Some(first) = found.first()
        {
            self.wizard.system.timezone.clone_from(first);
        }
    }

    pub(crate) fn network_key(&mut self, code: KeyCode) -> Option<Effect> {
        match code {
            KeyCode::Enter if self.wizard.network == Network::Online => {
                return self.go_to(Screen::Disks);
            }
            KeyCode::Enter => self.say("Sin internet no se puede seguir."),
            KeyCode::F(5) => return self.go_to(Screen::Network),
            KeyCode::Char('w') => return Some(Effect::OpenNmtui),
            KeyCode::Esc => return self.go_to(Screen::Locale),
            KeyCode::F(1) => self.dialog = Some(Dialog::Help),
            _ => {}
        }
        None
    }

    /// Lines that can be chosen: what it is, or None for going without a shell.
    pub(crate) fn software(&self) -> Vec<Option<&Component>> {
        let of = |kind| {
            let all = self.setup.catalog.components.iter();
            all.filter(move |c| c.kind == kind)
        };
        let shells = of(Kind::Shell).filter(|c| c.compositors.contains(&self.wizard.compositor));
        let compositors = of(Kind::Compositor).map(Some);
        compositors.chain([None]).chain(shells.map(Some)).collect()
    }

    pub(crate) fn software_key(&mut self, code: KeyCode) -> Option<Effect> {
        let field = self.wizard.field;
        let last = self.software().len() - 1;
        let code = match code {
            KeyCode::Char(c) => arrow(c),
            other => other,
        };
        match code {
            KeyCode::Up | KeyCode::BackTab => self.wizard.field = field.saturating_sub(1),
            KeyCode::Down | KeyCode::Tab => self.wizard.field = (field + 1).min(last),
            KeyCode::Char(' ') => {
                let chosen = self.software()[field].cloned();
                match chosen {
                    None => self.wizard.shell = None,
                    Some(one) if !one.available => {
                        self.say(&format!("{} todavía no está disponible.", one.name));
                    }
                    Some(one) if one.kind == Kind::Shell => self.wizard.shell = Some(one.id),
                    Some(one) => {
                        self.wizard.compositor = one.id;
                        self.wizard.shell = None;
                    }
                }
            }
            KeyCode::Enter => return self.go_to(Screen::User),
            KeyCode::Esc => return self.go_to(Screen::Disks),
            KeyCode::F(1) => self.dialog = Some(Dialog::Help),
            _ => {}
        }
        None
    }

    pub(crate) fn user_key(&mut self, code: KeyCode) -> Option<Effect> {
        let wizard = &mut self.wizard;
        let secret = matches!(wizard.field, PASSWORD | REPEAT);
        match code {
            KeyCode::Up | KeyCode::BackTab => wizard.field = wizard.field.saturating_sub(1),
            KeyCode::Down | KeyCode::Tab => wizard.field = (wizard.field + 1).min(AUTOLOGIN),
            KeyCode::F(2) => wizard.visible = !wizard.visible,
            KeyCode::F(1) => self.dialog = Some(Dialog::Help),
            KeyCode::Esc => return self.go_to(Screen::Software),
            KeyCode::Enter => return self.finish_user(),
            KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right if wizard.field == AUTOLOGIN => {
                wizard.autologin = !wizard.autologin;
            }
            KeyCode::Char(c) => {
                if let Some(text) = wizard.field_text()
                    && (!secret || text.len() + c.len_utf8() <= LONGEST_PASSWORD)
                {
                    text.push(c);
                }
            }
            KeyCode::Backspace => {
                if let Some(text) = wizard.field_text() {
                    text.pop();
                }
            }
            _ => {}
        }
        None
    }

    fn finish_user(&mut self) -> Option<Effect> {
        let wizard = &self.wizard;
        let name = check_user(&wizard.user_name).err();
        let password = check_password(&wizard.password, &wizard.repeat).err();
        let host = check_hostname(&wizard.system.hostname).err();
        let wrong = (name.map(|e| (NAME, text::user_error(e))))
            .or(password.map(|e| (PASSWORD, text::password_error(e))))
            .or(host.map(|e| (HOSTNAME, text::hostname_error(e))));
        if let Some((field, message)) = wrong {
            self.wizard.field = field;
            self.say(message);
            return None;
        }
        let homes = match &self.wizard.homes {
            Homes::None => &[],
            Homes::Known(homes) => homes.as_slice(),
            Homes::Reading => {
                self.say("Todavía se está mirando /home.");
                return None;
            }
            Homes::Failed(why) => {
                self.message = Some(format!("No se pudo mirar /home: {why}"));
                return None;
            }
        };
        let name = &self.wizard.user_name;
        let owner = homes.iter().find(|h| h.name == *name).map(|h| h.owner);
        let Some(owner) = owner else {
            self.wizard.reuse = None;
            return self.go_to(Screen::Summary);
        };
        let of_a_person = |id: u32| (FIRST_USER_ID..LAST_USER_ID).contains(&id);
        if !of_a_person(owner.uid) || owner.gid == 0 {
            self.message = Some(format!(
                "En /home ya hay una carpeta “{name}” que es del sistema: elegí otro nombre."
            ));
            self.wizard.field = NAME;
            return None;
        }
        if self.wizard.reuse == Some((name.clone(), owner)) {
            return self.go_to(Screen::Summary);
        }
        self.dialog = Some(Dialog::Ask(Question::UseHome { owner }));
        None
    }

    pub(crate) fn use_home(&mut self, owner: Owner) -> Option<Effect> {
        self.wizard.reuse = Some((self.wizard.user_name.clone(), owner));
        self.go_to(Screen::Summary)
    }

    /// Mounting a kept BTRFS needs to know which part of it.
    pub(crate) fn asks_subvolume(&self, number: u32) -> bool {
        let parts = self.current_disk().map(|d| d.parts.iter());
        let part = parts.and_then(|mut parts| parts.find(|p| p.part.number == number));
        part.is_some_and(|p| {
            p.action == Action::Keep && p.mount.is_some() && p.fs == Some(FsKind::Btrfs)
        })
    }
}

impl Wizard {
    fn field_text(&mut self) -> Option<&mut String> {
        match self.field {
            NAME => Some(&mut self.user_name),
            PASSWORD => Some(&mut self.password),
            REPEAT => Some(&mut self.repeat),
            HOSTNAME => Some(&mut self.system.hostname),
            _ => None,
        }
    }

    pub(crate) fn wipe(&mut self) {
        self.password = empty_password();
        self.repeat = empty_password();
    }
}
