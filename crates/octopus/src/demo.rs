//! Made-up answers, to see the whole way without disks nor internet.

use std::thread::sleep;
use std::time::Duration;

use octopus_core::fixtures::{home_hdd, windows_nvme};
use octopus_core::plan::Owner;
use octopus_core::size::GIB;
use octopus_system::journal::Outcome;
use octopus_system::live::BootDisks;
use octopus_system::peek::{HomeFolder, PeekResult};
use octopus_system::preflight::Resolved;
use octopus_system::probe::Probe;
use octopus_system::steps::{Event, STEPS, Step};

use crate::app::{Effect, Msg};

pub fn disks() -> Probe {
    Probe {
        disks: vec![windows_nvme(), home_hdd()],
        boot: BootDisks::default(),
        unreadable: Vec::new(),
    }
}

pub fn answer(effect: &Effect, send: &dyn Fn(Msg)) {
    sleep(Duration::from_millis(400));
    send(match effect {
        Effect::Peek { .. } => Msg::Peeked(Ok(contents())),
        Effect::Release { .. } => Msg::Released(Ok(())),
        Effect::Rescan => Msg::Rescanned(Ok(disks())),
        Effect::CheckNetwork => Msg::Online(true),
        Effect::ReadHomes => Msg::Homes(Ok(vec![HomeFolder {
            name: "ana".into(),
            owner: Owner {
                uid: 1000,
                gid: 1000,
            },
        }])),
        Effect::ListSubvolumes { .. } => Msg::Subvolumes(Ok(vec!["@home".into()])),
        Effect::Check => Msg::Checked(Ok(packages())),
        Effect::Install { from } => {
            for step in STEPS.into_iter().filter(|step| step >= from) {
                run(step, send);
            }
            Msg::Ended(Outcome::Installed)
        }
        Effect::Restore => Msg::Restored(Vec::new()),
        Effect::OpenNmtui | Effect::OpenShell | Effect::Reboot | Effect::Quit => return,
    });
}

fn run(step: Step, send: &dyn Fn(Msg)) {
    send(Msg::Installing(Event::Started(step)));
    let lines = if step == Step::Base { 40 } else { 4 };
    for number in 1..=lines {
        sleep(Duration::from_millis(80));
        let line = format!("({number}/{lines}) demostración");
        send(Msg::Installing(Event::Line(line)));
    }
    send(Msg::Installing(Event::Finished(step)));
}

pub fn packages() -> Resolved {
    Resolved {
        packages: (0..377).map(|n| format!("package-{n}")).collect(),
        download_bytes: 11 * GIB / 10,
    }
}

fn contents() -> PeekResult {
    PeekResult {
        entries: vec!["Documentos/".into(), "Fotos/".into(), "Música/".into()],
        used_bytes: 420 * GIB,
        total_bytes: 916 * GIB,
        free_bytes: 450 * GIB,
        is_windows: false,
        has_microsoft_boot: false,
    }
}
