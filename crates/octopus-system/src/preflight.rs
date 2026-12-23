//! Everything that can fail without having touched a disk.

use std::fs;
use std::path::{Path, PathBuf};

use octopus_core::config::live_pacman_conf;
use octopus_core::plan::{CpuLevel, InstallPlan};
use octopus_core::size::{GIB, MIB};
use thiserror::Error;

use crate::live::keys_ready;
use crate::peek::peek;
use crate::runner::{Cmd, CommandRunner, RunError};

/// Small files that are always there. The front pages answer 404.
const PROBES: [&str; 2] = [
    "https://cdn77.cachyos.org/repo/x86_64/cachyos/cachyos.db",
    "https://geo.mirror.pkgbuild.com/core/os/x86_64/core.db",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sources {
    /// The `pacman.conf` used to install, not the one of the new system.
    pub config: PathBuf,
    /// Packages that are already here. Only for tests.
    pub shared_cache: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// Every package that gets installed, dependencies included.
    pub packages: Vec<String>,
    pub download_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum PreflightError {
    #[error("there is no internet")]
    Offline,
    #[error("the plan writes to a disk that is not virtual")]
    NotVirtual,
    #[error("the keys of the live system are not ready: {0}")]
    Keys(String),
    #[error("the servers do not answer: {0}")]
    Servers(String),
    #[error("packages that do not exist: {}", .0.join(", "))]
    MissingPackages(Vec<String>),
    #[error("{mount} has {free_bytes} bytes free and needs {needed_bytes}")]
    NoSpace {
        mount: String,
        free_bytes: u64,
        needed_bytes: u64,
    },
    #[error("{mount} cannot be opened: {reason}")]
    Closed { mount: String, reason: String },
    #[error("{0}")]
    Run(RunError),
}

pub fn online(runner: &dyn CommandRunner) -> bool {
    PROBES.iter().any(|url| {
        let options = [
            "--silent",
            "--fail",
            "--head",
            "--location",
            "--max-time",
            "8",
        ];
        let curl = Cmd::new("curl", &options).arg(url);
        runner.run(&curl).is_ok_and(|output| output.status == 0)
    })
}

pub fn prepare_sources(dir: &Path, cpu: CpuLevel) -> std::io::Result<Sources> {
    fs::create_dir_all(dir)?;
    let config = dir.join("pacman.conf");
    fs::write(&config, live_pacman_conf(cpu))?;
    Ok(Sources {
        config,
        shared_cache: None,
    })
}

/// Finds every dependency with its own copy of the lists, in `dir`.
pub fn resolve(
    runner: &dyn CommandRunner,
    sources: &Sources,
    packages: &[String],
    dir: &Path,
) -> Result<Resolved, PreflightError> {
    keys_ready(runner).map_err(|e| PreflightError::Keys(e.reason()))?;
    let lists = dir.join("db");
    let nothing = dir.join("no-packages");
    for folder in [&lists, &nothing] {
        let made = fs::create_dir_all(folder);
        made.map_err(|e| PreflightError::Run(RunError::Io(e.to_string())))?;
    }
    let pacman = |action: &[&str]| {
        let mut cmd = Cmd::new("pacman", action);
        for (option, path) in [
            ("--config", &sources.config),
            ("--dbpath", &lists),
            // sizes are what is left to download, so no cache may count
            ("--cachedir", &nothing),
        ] {
            cmd = cmd.arg(option).arg(&path.to_string_lossy());
        }
        cmd.arg("--noconfirm")
    };
    runner
        .check(&pacman(&["-Sy"]))
        .map_err(|e| PreflightError::Servers(e.reason()))?;
    let print = pacman(&["-Sp", "--print-format", "%r/%n %s"]);
    let print = packages.iter().fold(print, |cmd, name| cmd.arg(name));
    let output = runner.run(&print).map_err(PreflightError::Run)?;
    if output.status != 0 {
        let lines = output.stderr.lines();
        let missing: Vec<String> = lines
            .filter_map(|line| line.strip_prefix("error: target not found: "))
            .map(|name| name.trim().into())
            .collect();
        if !missing.is_empty() {
            return Err(PreflightError::MissingPackages(missing));
        }
        return Err(PreflightError::Run(RunError::Failed {
            cmd: "pacman -Sp".into(),
            status: output.status,
            stderr: output.stderr.trim().into(),
        }));
    }
    let mut resolved = Resolved {
        packages: Vec::new(),
        download_bytes: 0,
    };
    for line in output.stdout.lines() {
        let package = line.split_once(' ').and_then(|(name, size)| {
            let (_, name) = name.split_once('/')?;
            Some((name, size.parse::<u64>().ok()?))
        });
        if let Some((name, size)) = package {
            resolved.packages.push(name.into());
            resolved.download_bytes += size;
        }
    }
    resolved.packages.sort();
    Ok(resolved)
}

/// New partitions already have a minimum size, so this is about kept ones.
pub fn check_space(
    runner: &dyn CommandRunner,
    plan: &InstallPlan,
    mount_dir: &Path,
) -> Result<(), PreflightError> {
    for mount in plan.mounts().iter().filter(|m| !m.fresh) {
        let needed_bytes = match mount.path.as_str() {
            // two kernels with their images
            "/boot" => 512 * MIB,
            _ if mount.required => GIB,
            _ => continue,
        };
        let closed = |reason: String| PreflightError::Closed {
            mount: mount.path.clone(),
            reason,
        };
        let found = peek(runner, &mount.node, &mount.fs, mount_dir);
        let free_bytes = found.map_err(|e| closed(e.to_string()))?.free_bytes;
        if free_bytes < needed_bytes {
            return Err(PreflightError::NoSpace {
                mount: mount.path.clone(),
                free_bytes,
                needed_bytes,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use octopus_core::draft::Action;
    use octopus_core::fixtures::plan;

    use super::*;
    use crate::runner::Output;
    use crate::runner::fake::FakeRunner;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).into()).collect()
    }
    fn answer(
        start: &'static str,
        status: i32,
        stdout: &'static str,
        stderr: &'static str,
    ) -> FakeRunner {
        FakeRunner::default()
            .when(move |cmd| {
                cmd.to_string().starts_with(start).then(|| Output {
                    status,
                    stdout: stdout.into(),
                    stderr: stderr.into(),
                })
            })
            .accept("pacman")
            .when(|cmd| {
                // as in an installed system
                let missing = Output {
                    status: 1,
                    ..Output::default()
                };
                (cmd.to_string() == "systemctl cat pacman-init.service").then_some(missing)
            })
    }
    fn check_all(runner: &FakeRunner) -> Result<Resolved, PreflightError> {
        let dir = tempfile::tempdir().unwrap();
        let sources = prepare_sources(dir.path(), CpuLevel::Znver4).unwrap();
        resolve(runner, &sources, &names(&["base"]), dir.path())
    }
    fn try_resolve(runner: &FakeRunner) -> Result<Resolved, PreflightError> {
        let dir = tempfile::tempdir().unwrap();
        let sources = prepare_sources(dir.path(), CpuLevel::Znver4).unwrap();
        let result = resolve(runner, &sources, &names(&["kitty", "base"]), dir.path());
        for call in runner.calls().iter().filter(|c| c.program == "pacman") {
            for option in ["--config", "--dbpath", "--cachedir"] {
                let at = call.args.iter().position(|a| a == option).unwrap();
                assert!(
                    Path::new(&call.args[at + 1]).starts_with(dir.path()),
                    "{call}"
                );
            }
        }
        result
    }

    #[test]
    fn all_missing_packages_are_named() {
        let runner = answer(
            "pacman -Sp",
            1,
            "",
            "error: target not found: x\nerror: target not found: y\n",
        );
        assert_eq!(
            try_resolve(&runner),
            Err(PreflightError::MissingPackages(names(&["x", "y"])))
        );
    }
    #[test]
    fn adds_up_the_download() {
        let runner = answer("pacman -Sp", 0, "extra/kitty 100\ncore/base 50\n", "");
        assert_eq!(
            try_resolve(&runner),
            Ok(Resolved {
                packages: names(&["base", "kitty"]),
                download_bytes: 150
            })
        );
        let last = runner.calls().pop().unwrap();
        assert_eq!(last.args[last.args.len() - 2..], ["kitty", "base"]);
    }
    #[test]
    fn broken_servers_are_not_missing_packages() {
        let why = "error: failed to synchronize all databases (could not resolve host)";
        let runner = answer("pacman -Sy", 1, "", why);
        assert_eq!(
            try_resolve(&runner),
            Err(PreflightError::Servers(why.into()))
        );
        let runner = answer("pacman -Sp", 1, "", "error: something else");
        assert!(matches!(try_resolve(&runner), Err(PreflightError::Run(_))));
    }
    #[test]
    fn waits_for_the_keys_of_the_live_system() {
        let runner = answer("pacman -Sp", 0, "core/base 5\n", "")
            .on("systemctl cat pacman-init.service", 0, "[Unit]", "")
            .on("systemctl start pacman-init.service", 0, "", "");
        check_all(&runner).unwrap();
        let lines = runner.lines();
        let at = |start: &str| lines.iter().position(|l| l.starts_with(start)).unwrap();
        assert!(at("systemctl start") < at("pacman -Sy"), "{lines:?}");

        let runner = answer("pacman -Sp", 0, "", "")
            .on("systemctl cat pacman-init.service", 0, "[Unit]", "")
            .on("systemctl start pacman-init.service", 1, "", "no entropy");
        assert_eq!(
            check_all(&runner),
            Err(PreflightError::Keys("no entropy".into()))
        );
    }
    #[test]
    fn a_system_without_that_unit_goes_on() {
        let runner = answer("pacman -Sp", 0, "core/base 5\n", "").on(
            "systemctl cat pacman-init.service",
            1,
            "",
            "No files found",
        );
        check_all(&runner).unwrap();
        assert!(
            !runner
                .lines()
                .iter()
                .any(|l| l.starts_with("systemctl start"))
        );
    }
    #[test]
    fn a_second_server_is_asked_before_giving_up() {
        let runner = FakeRunner::default().when(|cmd| {
            let status = if cmd.to_string().contains("cdn77") {
                6
            } else {
                0
            };
            Some(Output {
                status,
                ..Output::default()
            })
        });
        assert!(online(&runner));
        assert_eq!(runner.lines().len(), 2);
        assert!(!online(&answer("curl", 6, "", "")));
    }

    fn with_free(megabytes: u64) -> FakeRunner {
        FakeRunner::default()
            .on("blockdev --getro /dev/sda1", 0, "0", "")
            .on("blockdev --getro /dev/nvme0n1p5", 0, "0", "")
            .when(move |cmd| {
                let text = cmd.to_string();
                let (status, stdout) = match cmd.program.as_str() {
                    "findmnt" => (1, String::new()),
                    "df" => (
                        0,
                        format!("Used 1B-blocks Avail\n1 2 {}\n", megabytes * MIB),
                    ),
                    _ => (0, String::new()),
                };
                assert!(!text.contains("nvme0n1p6"), "{text}"); // a new one
                Some(Output {
                    status,
                    stdout,
                    stderr: String::new(),
                })
            })
    }

    #[test]
    fn a_full_home_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            check_space(&with_free(200), &plan(), dir.path()),
            Err(PreflightError::NoSpace {
                mount: "/home".into(),
                free_bytes: 200 * MIB,
                needed_bytes: GIB
            })
        );
        assert_eq!(check_space(&with_free(1024), &plan(), dir.path()), Ok(()));
    }
    #[test]
    fn a_kept_boot_needs_room_for_two_kernels() {
        let mut plan = plan();
        plan.draft.disks[0].parts[4].action = Action::Keep;
        plan.draft.disks[1].set_mount(1, None).unwrap();
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            check_space(&with_free(300), &plan, dir.path()),
            Err(PreflightError::NoSpace {
                mount: "/boot".into(),
                free_bytes: 300 * MIB,
                needed_bytes: 512 * MIB
            })
        );
        assert_eq!(check_space(&with_free(512), &plan, dir.path()), Ok(()));
    }
}
