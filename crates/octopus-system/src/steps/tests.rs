use std::io;

use octopus_core::disk::FsKind;
use octopus_core::fixtures::{new_part, plan_for};
use octopus_core::plan::Owner;
use octopus_core::size::{GIB, SizeSpec};
use tempfile::TempDir;

use super::*;
use crate::apply::tests::{after, fixed, formats, happy, sees, virtual_ready};
use crate::runner::Output;
use crate::runner::fake::FakeRunner;

static NEVER: AtomicBool = AtomicBool::new(false);
pub const PASSWORD: &str = "a:b'c ñ";
const WINDOWS: &str = "00000000-0000-4000-8000-000000000001";

/// A pretend computer: what the programs would do to the new system happens in
/// a temporary folder.
pub struct World {
    dir: TempDir,
    pub plan: InstallPlan,
    catalog: Catalog,
    password: Secret,
    sources: Sources,
}

fn good(stdout: impl Into<String>) -> Output {
    Output {
        stdout: stdout.into(),
        ..Output::default()
    }
}
fn bad(stderr: impl Into<String>) -> Output {
    Output {
        status: 1,
        stderr: stderr.into(),
        ..Output::default()
    }
}
fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}
fn add(path: &Path, text: &str) {
    let old = fs::read_to_string(path).unwrap_or_default();
    put(path, &(old + text));
}

impl World {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut plan = plan_for(virtual_ready());
        plan.user.fresh_id = fs::metadata(dir.path()).unwrap().uid();
        let entry = format!(
            "BootCurrent: 0000\nBootOrder: 0000,0007\nBoot0000* Windows Boot Manager\tHD(1,GPT,{WINDOWS},0x800,0x64000)/\\EFI\\Microsoft\\Boot\\bootmgfw.efi\nBoot0007* USB\n"
        );
        let world = Self {
            plan,
            catalog: Catalog::embedded().unwrap(),
            password: Secret::new(PASSWORD.into()),
            sources: Sources {
                config: "/run/octopus/pacman.conf".into(),
                shared_cache: None,
            },
            dir,
        };
        world.fake("efibootmgr", &entry);
        world
    }
    pub fn uid(&self) -> u32 {
        self.plan.user.fresh_id
    }
    pub fn target(&self) -> PathBuf {
        self.dir.path().join("target")
    }
    pub fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }
    /// What a pretend program answers or remembers.
    pub fn fake(&self, name: &str, text: &str) {
        put(&self.dir.path().join("fake").join(name), text);
    }
    pub fn has_fake(&self, name: &str) -> bool {
        self.dir.path().join("fake").join(name).exists()
    }
    pub fn forget(&self, name: &str) {
        fs::remove_file(self.dir.path().join("fake").join(name)).unwrap();
    }
    fn write(&self, inside: &str, text: &str) {
        put(&self.target().join(inside), text);
    }
    fn read(&self, inside: &str) -> String {
        fs::read_to_string(self.target().join(inside)).unwrap_or_else(|e| panic!("{inside}: {e}"))
    }
    fn exists(&self, inside: &str) -> bool {
        self.target().join(inside).exists()
    }
    pub fn every_file(&self) -> Vec<PathBuf> {
        let mut folders = vec![self.target(), self.state()];
        let mut files = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                let kind = entry.file_type().unwrap();
                if kind.is_dir() {
                    folders.push(entry.path());
                } else if kind.is_file() {
                    files.push(entry.path());
                }
            }
        }
        files
    }
    pub fn ctx<'a>(&'a self, runner: &'a dyn CommandRunner) -> Context<'a> {
        // both live as long as the world
        let leak = |path: PathBuf| -> &'static Path { Box::leak(path.into_boxed_path()) };
        Context {
            runner,
            plan: &self.plan,
            catalog: &self.catalog,
            password: &self.password,
            sources: &self.sources,
            target: leak(self.target()),
            state: leak(self.state()),
            retry_wait: Duration::ZERO,
            stop: &NEVER,
        }
    }
    pub fn run(&self, runner: &FakeRunner, step: Step) -> Result<Vec<Failed>, StepError> {
        run_step(&self.ctx(runner), step, &mut |_| {})
    }
    /// Starts from the untouched disks.
    pub fn runner(&self) -> FakeRunner {
        self.programs(happy(&self.plan.draft))
    }
    /// Starts from the disks as the plan leaves them.
    fn later(&self) -> FakeRunner {
        let disks = after(&self.plan.draft);
        self.programs(formats(sees(fixed(0), &disks), 0))
    }
    fn programs(&self, runner: FakeRunner) -> FakeRunner {
        let programs = Programs {
            fake: self.dir.path().join("fake"),
            target: self.target(),
        };
        runner.when(move |cmd| programs.answer(cmd))
    }
    /// A world where every step before `step` is done.
    fn before(step: Step) -> Self {
        Self::new().advance(step)
    }
    fn advance(self, step: Step) -> Self {
        let runner = self.runner();
        for earlier in STEPS.into_iter().filter(|s| *s < step) {
            self.run(&runner, earlier).unwrap();
        }
        self
    }
    fn labels(&self) -> Vec<String> {
        let failed = self.run(&self.later(), Step::Check).unwrap();
        failed.into_iter().map(|f| f.label).collect()
    }
}

struct Programs {
    fake: PathBuf,
    target: PathBuf,
}

impl Programs {
    fn remembered(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.fake.join(name)).ok()
    }
    fn answer(&self, cmd: &Cmd) -> Option<Output> {
        let args: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
        let mounted = self.fake.join("mounted");
        Some(match (cmd.program.as_str(), args.as_slice()) {
            ("findmnt", [_, "--mountpoint", _]) => match mounted.exists() {
                true => good("yes"),
                false => bad(""),
            },
            ("findmnt", ["--json", ..]) => {
                let text = fs::read_to_string(&mounted).unwrap_or_default();
                let list = text.lines().map(|line| {
                    let (source, target) = line.split_once(' ').unwrap();
                    serde_json::json!({ "target": target, "source": source })
                });
                let list: Vec<_> = list.collect();
                good(serde_json::json!({ "filesystems": list }).to_string())
            }
            ("mount", [.., node, folder]) => {
                add(&mounted, &format!("{node} {folder}\n"));
                good("")
            }
            ("pkill", _) => bad(""), // nothing was running
            ("umount", _) => match self.remembered("umount-fails") {
                Some(why) => {
                    if let Some(rest) = why.strip_prefix("once: ") {
                        fs::remove_file(self.fake.join("umount-fails")).unwrap();
                        return Some(bad(rest));
                    }
                    bad(why)
                }
                None => {
                    fs::remove_file(mounted).unwrap();
                    good("")
                }
            },
            ("btrfs" | "sync", _) => good(""),
            ("date", _) => good("20261222-193000\n"),
            ("blkid", [_, _, tag, .., node]) => {
                let name = node.rsplit('/').next().unwrap();
                good(format!("{}-of-{name}\n", tag.to_lowercase()))
            }
            ("efibootmgr", []) => good(self.remembered("efibootmgr")?),
            ("systemctl", [_, "enable", ..]) => good(""),
            ("systemctl", [_, "is-enabled", service]) => match self.remembered("disabled") {
                Some(name) if name == *service => bad("disabled"),
                _ => good("enabled\n"),
            },
            ("pacstrap", _) => match self.remembered("pacstrap-fails") {
                Some(why) => {
                    if let Some(rest) = why.strip_prefix("once: ") {
                        fs::remove_file(self.fake.join("pacstrap-fails")).unwrap();
                        return Some(bad(rest));
                    }
                    bad(why)
                }
                None => {
                    self.unpack();
                    good("installing base\n")
                }
            },
            ("arch-chroot", ["-u", "ana", _, rest @ ..]) => self.inside_as_user(cmd, rest),
            ("arch-chroot", [_, rest @ ..]) => self.inside(cmd, rest),
            _ => return None,
        })
    }
    fn unpack(&self) {
        let write = |path: &str, text: &str| put(&self.target.join(path), text);
        write(
            "etc/pacman.conf",
            "[options]\nArchitecture = auto\n[core]\nInclude = x\n[extra]\nInclude = x\n",
        );
        write("etc/pacman.d/mirrorlist", "#Server = https://a\n");
        write("etc/locale.gen", "#es_AR.UTF-8 UTF-8\n#en_US.UTF-8 UTF-8\n");
        write("usr/share/zoneinfo/America/Argentina/Buenos_Aires", "TZ");
        write("etc/passwd", "root:x:0:0::/root:/usr/bin/bash\n");
        write("etc/group", "root:x:0:root\nwheel:x:998:\n");
        write("etc/shadow", "root:*:1::::::\n");
        write("var/cache/pacman/pkg/base-1.pkg.tar.zst", "x");
        write("usr/share/limine/BOOTX64.EFI", "limine");
        write("usr/bin/mango", "x");
        write("usr/bin/tuigreet", "x");
        for kernel in octopus_core::config::KERNELS {
            write(&format!("boot/vmlinuz-{kernel}"), "kernel");
            write(&format!("boot/initramfs-{kernel}.img"), "image");
        }
    }
    fn inside(&self, cmd: &Cmd, args: &[&str]) -> Output {
        let at = |path: &str| self.target.join(path);
        match args {
            ["efibootmgr"] => match self.remembered("efibootmgr") {
                Some(text) => good(text),
                None => bad("not supported"),
            },
            ["efibootmgr", "--create", ..] => {
                let old = self.remembered("efibootmgr").unwrap();
                let new = old.replace("BootOrder: ", "BootOrder: 0003,");
                let entry = "Boot0003* Limine\tHD(5,GPT,PART_ENTRY_UUID-OF-VDA5,0x1)/\\EFI\\limine\\limine_x64.efi\n";
                put(&self.fake.join("efibootmgr"), &(new + entry));
                good("")
            }
            ["efibootmgr", "--bootorder", order] => {
                let old = self.remembered("efibootmgr").unwrap();
                let lines = old.lines().map(|line| match line.starts_with("BootOrder") {
                    true => format!("BootOrder: {order}\n"),
                    false => format!("{line}\n"),
                });
                put(&self.fake.join("efibootmgr"), &lines.collect::<String>());
                good("")
            }
            ["groupadd", _, gid, name] => {
                add(&at("etc/group"), &format!("{name}:x:{gid}:\n"));
                good("")
            }
            ["useradd", home, _, uid, _, gid, .., name] => {
                let line = format!("{name}:x:{uid}:{gid}::/home/{name}:/bin/bash\n");
                add(&at("etc/passwd"), &line);
                if *home == "--create-home" {
                    fs::create_dir_all(at(&format!("home/{name}"))).unwrap();
                }
                good("")
            }
            ["chpasswd"] => {
                let text = cmd.stdin_text();
                let lines = text.lines().map(|l| l.split_once(':').unwrap().0);
                let lines = lines.map(|name| format!("{name}:$y$hash:1::::::\n"));
                put(&at("etc/shadow"), &lines.collect::<String>());
                good("")
            }
            ["pacman-conf", _] => {
                let text = fs::read_to_string(at("etc/pacman.conf")).unwrap();
                let names = text
                    .lines()
                    .filter_map(|l| l.strip_prefix('[')?.strip_suffix(']'));
                let names = names.filter(|n| *n != "options").map(|n| format!("{n}\n"));
                good(names.collect::<String>())
            }
            ["pacman", "--deptest", ..] => match self.remembered("missing") {
                Some(name) => Output {
                    status: 127,
                    ..good(name)
                },
                None => good(""),
            },
            ["pacman", "-Dkq"] => match self.remembered("half-installed") {
                Some(name) => bad(name),
                None => good(""),
            },
            ["locale-gen"] | ["usermod", ..] => good(""),
            other => panic!("no answer inside for {other:?}"),
        }
    }
    fn inside_as_user(&self, cmd: &Cmd, args: &[&str]) -> Output {
        let at = |path: &str| self.target.join(path.trim_start_matches('/'));
        let done = |result: io::Result<()>| match result {
            Ok(()) => good(""),
            Err(e) => bad(e.to_string()),
        };
        match args {
            ["test", "-L", path] => match at(path).is_symlink() {
                true => good(""),
                false => bad(""),
            },
            ["test", "-e", path] => match at(path).exists() {
                true => good(""),
                false => bad(""),
            },
            ["cat", path] => match fs::read_to_string(at(path)) {
                Ok(text) => good(text),
                Err(e) => bad(e.to_string()),
            },
            ["mv", _, from, to] => done(fs::rename(at(from), at(to))),
            ["mkdir", _, path] => done(fs::create_dir_all(at(path))),
            ["tee", path] => done(fs::write(at(path), cmd.stdin_text())),
            ["ln", .., to, link] => {
                let _ = fs::remove_file(at(link));
                done(std::os::unix::fs::symlink(to, at(link)))
            }
            ["cp", ..] => good(""),
            ["mango", _, path, _] => match fs::read_to_string(at(path)) {
                Ok(text) if text.starts_with("# Octopus") => good(""),
                _ => bad("\u{1b}[1m\u{1b}[31m[ERROR]:\u{1b}[0m bad config"),
            },
            other => panic!("no answer as user for {other:?}"),
        }
    }
}

fn starting<'a>(lines: &'a [String], start: &str) -> Vec<&'a str> {
    let lines = lines.iter().map(String::as_str);
    lines.filter(|line| line.starts_with(start)).collect()
}

#[test]
fn every_step_refuses_outside_a_vm() {
    for step in STEPS {
        let runner = fixed(1);
        assert_eq!(World::new().run(&runner, step), Err(StepError::NotVirtual));
        assert_eq!(runner.lines(), ["systemd-detect-virt --vm"]);
    }
}
#[test]
fn no_later_step_writes_without_the_new_system_mounted() {
    for step in STEPS.into_iter().filter(|s| *s > Step::Mount) {
        let world = World::new();
        let error = world.run(&world.later(), step).unwrap_err();
        assert!(error.to_string().ends_with("is not mounted"), "{error}");
        assert!(!world.target().exists());
    }
}
#[test]
fn no_later_step_goes_on_with_a_partition_missing() {
    // the kernels would stay in the disk of /, where nothing starts them
    for (gone, step) in [
        ("boot", Step::Boot),
        ("home", Step::User),
        ("boot", Step::Check),
    ] {
        let world = World::before(step);
        let folder = world.target().join(gone).display().to_string();
        let mounted = world.dir.path().join("fake/mounted");
        let text = fs::read_to_string(&mounted).unwrap();
        let left = text.lines().filter(|l| !l.ends_with(&folder));
        let left: String = left.map(|l| format!("{l}\n")).collect();
        assert_ne!(left, text);
        fs::write(&mounted, left).unwrap();
        let error = world.run(&world.later(), step).unwrap_err();
        assert_eq!(error.to_string(), format!("{folder} is not mounted"));
        // another one in its place
        add(&mounted, &format!("/dev/vda9 {folder}\n"));
        assert!(world.run(&world.later(), step).is_err());
    }
}
#[test]
fn what_is_mounted_there_is_closed_before_writing_tables() {
    let world = World::new();
    world.fake("mounted", "/dev/vdc1 /somewhere\n");
    world.fake("umount-fails", "target is busy");
    let runner = world.runner();
    let error = world.run(&runner, Step::Partitions).unwrap_err();
    assert!(error.to_string().contains("busy"), "{error}");
    assert!(starting(&runner.lines(), "sfdisk --no").is_empty());
    assert!(!runner.lines().iter().any(|l| l.contains("--wipe")));
}
#[test]
fn mounts_this_pc_in_order() {
    let world = World::before(Step::Mount);
    let runner = world.later();
    world.run(&runner, Step::Mount).unwrap();
    let target = world.target().display().to_string();
    let lines: Vec<String> = runner
        .lines()
        .iter()
        .map(|line| line.replace(&target, "T"))
        .filter(|line| {
            ["mount", "umount", "btrfs", "mkfs"]
                .iter()
                .any(|p| line.starts_with(p))
        })
        .collect();
    let btrfs = |folder: &str, name: &str| {
        format!("mount -t btrfs -o noatime,compress=zstd,subvol=/{name} /dev/vda6 T/{folder}")
    };
    let mut wanted: Vec<String> = [
        "mkfs.fat -F 32 /dev/vda5",
        "mkfs.btrfs -q -f /dev/vda6",
        "mount -t btrfs -o noatime,compress=zstd /dev/vda6 T",
        "btrfs subvolume create T/@",
        "btrfs subvolume create T/@root",
        "btrfs subvolume create T/@srv",
        "btrfs subvolume create T/@cache",
        "btrfs subvolume create T/@log",
        "btrfs subvolume create T/@tmp",
        "umount --recursive T",
    ]
    .map(String::from)
    .into();
    wanted.extend([
        btrfs("", "@"),
        "mount -t vfat -o umask=0077 /dev/vda5 T/boot".into(),
        "mount -t ext4 -o noatime /dev/vdb1 T/home".into(),
        btrfs("root", "@root"),
        btrfs("srv", "@srv"),
        btrfs("var/cache", "@cache"),
        btrfs("var/log", "@log"),
        btrfs("var/tmp", "@tmp"),
    ]);
    assert_eq!(lines, wanted);
    let mode = |path: &str| {
        let found = fs::metadata(world.target().join(path)).unwrap();
        found.permissions().mode() & 0o7777
    };
    assert_eq!((mode("root"), mode("var/tmp")), (0o750, 0o1777));
}
#[test]
fn mounting_again_starts_clean() {
    let world = World::before(Step::Mount);
    world.fake("mounted", "");
    let runner = world.later();
    world.run(&runner, Step::Mount).unwrap();
    let lines = runner.lines();
    let first = |start: &str| lines.iter().position(|l| l.starts_with(start)).unwrap();
    assert!(first("umount --recursive") < first("wipefs"));
    assert!(first("wipefs") < first("mount"));
}
#[test]
fn an_optional_kept_partition_is_not_opened() {
    let mut world = World::new();
    let windows = Some("/mnt/windows".to_string());
    world.plan.draft.disks[0].set_mount(3, windows).unwrap();
    let world = world.advance(Step::Mount);
    let runner = world.later();
    world.run(&runner, Step::Mount).unwrap();
    assert!(!runner.lines().iter().any(|l| l.contains("/dev/vda3")));
    assert!(world.exists("mnt/windows"));
}
#[test]
fn table_backups_reach_the_new_disk() {
    let world = World::before(Step::Base);
    let saved = world.read("var/log/octopus/tables/vda-1.sfdisk");
    assert_eq!(saved, "dump of /dev/vda\n");
}
#[test]
fn base_uses_only_our_servers() {
    let mut world = World::before(Step::Base);
    let line = |world: &World| {
        let runner = world.later();
        world.run(&runner, Step::Base).unwrap();
        starting(&runner.lines(), "pacstrap")[0].to_string()
    };
    let target = world.target().display().to_string();
    let first = line(&world);
    // on what an earlier try or a kept /boot has
    let start =
        format!("pacstrap -K -C /run/octopus/pacman.conf {target} --overwrite=* amd-ucode base ");
    assert!(first.starts_with(&start), "{first}");
    assert!(first.contains(" mangowm "));
    assert!(!world.exists("var/cache/pacman/pkg/base-1.pkg.tar.zst"));
    world.sources.shared_cache = Some("/cache".into());
    assert!(line(&world).starts_with("pacstrap -K -C /run/octopus/pacman.conf -c "));
}
#[test]
fn the_console_keyboard_exists_before_pacstrap() {
    let world = World::before(Step::Base);
    let target = world.target();
    let runner = world.later().when(|_| None);
    world.fake("pacstrap-fails", "no network");
    world.run(&runner, Step::Base).unwrap_err();
    assert_eq!(world.read("etc/vconsole.conf"), "KEYMAP=la-latin1\n");
    assert_eq!(world.read("etc/locale.conf"), "LANG=es_AR.UTF-8\n");
    assert!(!target.join("etc/fstab").exists());
}
#[test]
fn base_can_be_repeated() {
    let world = World::before(Step::Base);
    world.write("var/lib/pacman/db.lck", "");
    // What an earlier try had unpacked would count as installed, without the
    // programs that run at the end of an installation.
    world.write("var/lib/pacman/local/half-1/files", "");
    world.write("etc/passwd.pacnew", "");
    world.write("var/cache/pacman/pkg/saved", "");
    world.write("home/ana/x", "");
    let seen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (told, target) = (seen.clone(), world.target());
    let disks = formats(sees(fixed(0), &after(&world.plan.draft)), 0);
    let runner = disks.when(move |cmd| {
        if cmd.program == "pacstrap" {
            let saved = target.join("var/cache/pacman/pkg/saved").exists();
            told.store(saved, std::sync::atomic::Ordering::Relaxed);
        }
        None
    });
    world.run(&world.programs(runner), Step::Base).unwrap();
    assert!(seen.load(std::sync::atomic::Ordering::Relaxed)); // what was downloaded is still there
    assert!(!world.exists("var/lib/pacman/db.lck"));
    assert!(!world.exists("var/lib/pacman/local/half-1"));
    assert!(!world.exists("etc/passwd.pacnew"));
    assert!(world.exists("home/ana/x") && world.exists("etc/vconsole.conf"));
    world.run(&world.later(), Step::Base).unwrap();
}

const NOT_THERE: &str = "error: failed to commit transaction (failed to retrieve some files)";

/// How many times it asked for the packages, and what happened.
fn install_failing(why: &str) -> (usize, usize, Result<Vec<Failed>, StepError>) {
    let world = World::before(Step::Base);
    world.fake("pacstrap-fails", why);
    let runner = world.later();
    let mut again = 0;
    let result = run_step(&world.ctx(&runner), Step::Base, &mut |event| {
        again += usize::from(event == Event::Again);
    });
    (starting(&runner.lines(), "pacstrap").len(), again, result)
}
#[test]
fn a_download_that_fails_is_tried_again() {
    let (tries, again, result) = install_failing(&format!("once: {NOT_THERE}"));
    assert_eq!((tries, again), (2, 1));
    result.unwrap();
}
#[test]
fn it_gives_up_after_three_tries() {
    let (tries, again, result) = install_failing(NOT_THERE);
    assert_eq!((tries, again), (3, 2));
    assert!(matches!(result, Err(StepError::Run(_))));
}
#[test]
fn other_failures_are_not_repeated() {
    let (tries, again, result) =
        install_failing("error: failed to commit transaction (conflicting files)");
    assert_eq!((tries, again), (1, 0));
    assert!(result.is_err());
}
#[test]
fn asking_to_stop_ends_the_wait() {
    let world = World::before(Step::Base);
    world.fake("pacstrap-fails", NOT_THERE);
    let (runner, stop) = (world.later(), AtomicBool::new(false));
    let ctx = Context {
        retry_wait: Duration::from_secs(60),
        stop: &stop,
        ..world.ctx(&runner)
    };
    let start = std::time::Instant::now();
    let result = run_step(&ctx, Step::Base, &mut |event| {
        stop.fetch_or(event == Event::Again, std::sync::atomic::Ordering::Relaxed);
    });
    assert!(result.is_err() && start.elapsed() < Duration::from_secs(1));
    assert_eq!(starting(&runner.lines(), "pacstrap").len(), 1);
}
#[test]
fn nothing_is_left_open_in_the_new_system() {
    let world = World::before(Step::Configure);
    let runner = world.later();
    let target = world.target();
    let agent = format!(
        "pkill --full ^(gpg-agent|keyboxd|dirmngr|scdaemon) .*--homedir {}/+etc/pacman\\.d/gnupg",
        target.display().to_string().replace('.', "\\.")
    );
    unmount(&runner, &target).unwrap();
    let lines = runner.lines();
    let end = lines.iter().position(|l| *l == agent);
    let umount = lines.iter().position(|l| l.starts_with("umount"));
    assert!(end.unwrap() < umount.unwrap(), "{lines:#?}");
}
#[test]
fn a_program_that_is_ending_does_not_stop_the_unmounting() {
    let world = World::before(Step::Configure);
    world.fake("umount-fails", "once: umount: /mnt: target is busy.");
    let runner = world.later();
    unmount(&runner, &world.target()).unwrap();
    assert_eq!(starting(&runner.lines(), "umount").len(), 2);
}

#[test]
fn configures_the_new_system() {
    let world = World::before(Step::Configure);
    let runner = world.later();
    world.run(&runner, Step::Configure).unwrap();
    assert!(
        world
            .read("etc/fstab")
            .contains("UUID=uuid-of-vdb1 /home ext4 ")
    );
    assert!(world.read("etc/pacman.conf").contains("[cachyos-znver4]\n"));
    assert!(
        world
            .read("etc/pacman.d/mirrorlist")
            .starts_with("Server = https://")
    );
    assert_eq!(world.read("etc/hostname"), "smooty\n");
    assert!(
        world
            .read("etc/locale.gen")
            .starts_with("es_AR.UTF-8 UTF-8\n")
    );
    assert_eq!(
        fs::read_link(world.target().join("etc/localtime")).unwrap(),
        Path::new("../usr/share/zoneinfo/America/Argentina/Buenos_Aires")
    );
    let sudoers = world.target().join("etc/sudoers.d/10-wheel");
    assert_eq!(
        fs::metadata(sudoers).unwrap().permissions().mode() & 0o777,
        0o440
    );
    assert!(world.read("etc/greetd/config.toml").contains("--cmd mango"));
    let lines = runner.lines();
    assert!(lines.iter().any(|l| l.ends_with(" locale-gen")));
    let enable = format!(
        "systemctl --root={} enable NetworkManager systemd-timesyncd fstrim.timer greetd",
        world.target().display()
    );
    assert_eq!(starting(&lines, "systemctl"), [enable]);
}
#[test]
fn local_clock_only_with_windows() {
    let mut world = World::before(Step::Configure);
    world.plan.windows_boot = None;
    world.run(&world.later(), Step::Configure).unwrap();
    assert!(!world.exists("etc/adjtime"));
    world.plan.windows_boot = Some(WINDOWS.into());
    world.run(&world.later(), Step::Configure).unwrap();
    assert!(world.read("etc/adjtime").ends_with("LOCAL\n"));
}
#[test]
fn configuring_twice_gives_the_same_files() {
    let world = World::before(Step::Configure);
    let files = || {
        world.run(&world.later(), Step::Configure).unwrap();
        let files = world.every_file().into_iter();
        let mut files: Vec<_> = files.map(|f| (f.clone(), fs::read(f).unwrap())).collect();
        files.sort();
        files
    };
    assert_eq!(files(), files());
}
#[test]
fn a_time_zone_that_does_not_exist_is_an_error() {
    let mut world = World::before(Step::Configure);
    world.plan.system.timezone = "America/Nowhere".into();
    let error = world.run(&world.later(), Step::Configure).unwrap_err();
    assert!(error.to_string().contains("America/Nowhere"));
}

/// Lines of the user step, without the part that is always the same.
fn user_step(world: &World) -> Vec<String> {
    let runner = world.later();
    world.run(&runner, Step::User).unwrap();
    let target = world.target().display().to_string();
    let lines = runner.lines().into_iter();
    let lines = lines.filter(|line| line.starts_with("arch-chroot"));
    lines
        .map(|l| l.replace(&target, "T").replace("arch-chroot ", ""))
        .collect()
}

#[test]
fn a_new_user() {
    let world = World::before(Step::User);
    let id = world.uid();
    let lines = user_step(&world);
    assert_eq!(
        lines[..3],
        [
            format!("T groupadd --gid {id} ana"),
            format!(
                "T useradd --create-home --uid {id} --gid {id} --groups wheel --shell /bin/bash ana"
            ),
            "T chpasswd".into()
        ]
    );
}
#[test]
fn an_existing_folder_keeps_its_owner() {
    let mut world = World::before(Step::User);
    let (uid, gid) = (world.uid(), 1234);
    world.plan.user.reuse = Some(Owner { uid, gid });
    world.plan.user.fresh_id = 1777;
    world.plan.user.cache_on_root = false;
    world.write("home/ana/notes", "mine");
    let lines = user_step(&world);
    assert_eq!(lines[0], "T groupadd --gid 1234 ana");
    assert!(lines[1].starts_with(&format!(
        "T useradd --no-create-home --uid {uid} --gid 1234 "
    )));
    assert!(!lines.iter().any(|l| l.contains("chown")));
    let copy = "-u ana T cp --recursive --update=none /etc/skel/. /home/ana";
    assert_eq!(lines[2], copy);
}
#[test]
fn the_folder_of_someone_else_is_not_taken() {
    let mut world = World::before(Step::User);
    world.write("home/ana/notes", "of another person");
    world.plan.user.fresh_id += 1;
    let error = world.run(&world.later(), Step::User).unwrap_err();
    assert!(
        error.to_string().contains("/home/ana already exists"),
        "{error}"
    );
    fs::remove_dir_all(world.target().join("home/ana")).unwrap();
    std::os::unix::fs::symlink("/etc", world.target().join("home/ana")).unwrap();
    let error = world.run(&world.later(), Step::User).unwrap_err();
    assert!(error.to_string().contains("is not a folder"), "{error}");
}
#[test]
fn a_user_left_by_a_failed_try_is_reused() {
    let world = World::before(Step::User);
    user_step(&world);
    let lines = user_step(&world);
    assert_eq!(lines[0], "T usermod --append --groups wheel ana");
    assert!(
        !lines
            .iter()
            .any(|l| l.contains("useradd") || l.contains("groupadd"))
    );
}
#[test]
fn the_password_only_travels_by_stdin() {
    let world = World::before(Step::User);
    let runner = world.later();
    world.run(&runner, Step::User).unwrap();
    let calls = runner.calls();
    let chpasswd = calls.iter().find(|c| c.args.contains(&"chpasswd".into()));
    let text = chpasswd.unwrap().stdin_text();
    assert_eq!(text, format!("ana:{PASSWORD}\nroot:{PASSWORD}\n"));
    assert!(
        calls
            .iter()
            .all(|c| !format!("{c} {c:?}").contains(PASSWORD))
    );
}
#[test]
fn cache_moves_to_the_fast_disk() {
    let world = World::before(Step::User);
    let link = world.target().join("home/ana/.cache");
    user_step(&world);
    assert_eq!(
        fs::read_link(&link).unwrap(),
        Path::new("/var/cache/home-ana")
    );
    let folder = fs::metadata(world.target().join("var/cache/home-ana")).unwrap();
    assert_eq!(
        (folder.permissions().mode() & 0o777, folder.uid()),
        (0o700, world.uid())
    );
    // an earlier installation may have left it pointing nowhere
    let links = |world: &World| {
        user_step(world)
            .iter()
            .filter(|l| l.contains(" ln "))
            .count()
    };
    assert_eq!(links(&world), 0);
    fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink("/var/cache/home-old", &link).unwrap();
    assert_eq!(links(&world), 1);
    // somewhere the user chose
    fs::remove_file(&link).unwrap();
    world.write("home/ana/other/x", "");
    std::os::unix::fs::symlink("other", &link).unwrap();
    assert_eq!(links(&world), 0);
    // with files
    fs::remove_file(&link).unwrap();
    world.write("home/ana/.cache/x", "");
    assert_eq!(links(&world), 0);

    let mut world = World::before(Step::User);
    world.plan.user.cache_on_root = false;
    user_step(&world);
    assert!(!world.exists("var/cache/home-ana"));
}
#[test]
fn a_cache_link_of_an_earlier_installation_is_repaired() {
    // no program opens a window while it leads nowhere
    let mut world = World::before(Step::User);
    world.plan.user.cache_on_root = false;
    user_step(&world);
    let link = world.target().join("home/ana/.cache");
    std::os::unix::fs::symlink("/var/cache/home-old", &link).unwrap();
    user_step(&world);
    assert_eq!(
        fs::read_link(&link).unwrap(),
        Path::new("/var/cache/home-ana")
    );
    assert!(world.exists("var/cache/home-ana"));
    // a place of the user, perhaps a disk that is not connected now
    fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink("/mnt/fast/cache", &link).unwrap();
    user_step(&world);
    assert_eq!(fs::read_link(&link).unwrap(), Path::new("/mnt/fast/cache"));
}
#[test]
fn a_partition_inside_the_home_does_not_leave_it_to_root() {
    let mut world = World::new();
    let nvme = &mut world.plan.draft.disks[0];
    let root = new_part(SizeSpec::Bytes(100 * GIB), FsKind::Btrfs, Some("/"));
    nvme.edit_new(6, root).unwrap();
    let gap = nvme.free_spaces()[0].clone();
    let games = new_part(SizeSpec::Rest, FsKind::Ext4, Some("/home/ana/Juegos"));
    nvme.create(&gap, games).unwrap();
    let disks = after(&world.plan.draft);
    let runner = || {
        let runner = formats(sees(fixed(0), &disks), 0)
            .accept("wipefs")
            .accept("mkfs");
        world.programs(runner)
    };
    world.run(&runner(), Step::Mount).unwrap();
    world.run(&runner(), Step::Base).unwrap();
    let ours = runner();
    world.run(&ours, Step::User).unwrap();
    assert!(
        ours.lines()
            .iter()
            .any(|l| l.contains("cp --recursive --update=none /etc/skel/."))
    );
    let home = fs::metadata(world.target().join("home/ana")).unwrap();
    assert_eq!(home.permissions().mode() & 0o777, 0o700);
}

#[test]
fn boot_writes_the_menu() {
    let world = World::before(Step::Boot);
    let runner = world.later();
    world.run(&runner, Step::Boot).unwrap();
    let menu = world.read("boot/limine.conf");
    assert_eq!(
        menu.matches("root=UUID=uuid-of-vda6 rootflags=subvol=/@")
            .count(),
        2
    );
    assert!(menu.contains(&format!("guid({WINDOWS})")));
    assert_eq!(world.read("boot/EFI/limine/limine_x64.efi"), "limine");
    assert_eq!(world.read("boot/EFI/BOOT/BOOTX64.EFI"), "limine");
    assert!(
        world
            .read("etc/pacman.d/hooks/90-limine.hook")
            .contains("Target = limine")
    );
    let last = runner.lines().pop().unwrap();
    assert!(
        last.ends_with(
            r"efibootmgr --create --disk /dev/vda --part 5 --label Limine --loader \EFI\limine\limine_x64.efi"
        ),
        "{last}"
    );
}
#[test]
fn boot_twice_has_one_firmware_entry() {
    let world = World::before(Step::Boot);
    let step = || {
        let runner = world.later();
        world.run(&runner, Step::Boot).unwrap();
        let lines = runner.lines().into_iter();
        let writes = |line: &String| line.contains("efibootmgr --");
        lines.filter(writes).collect::<Vec<_>>()
    };
    assert_eq!(step().len(), 1);
    assert_eq!(step().len(), 0);
    // Windows put itself first
    let entries = fs::read_to_string(world.dir.path().join("fake/efibootmgr")).unwrap();
    world.fake(
        "efibootmgr",
        &entries.replace("0003,0000,0007", "0000,0003,0007"),
    );
    assert!(step()[0].ends_with("efibootmgr --bootorder 0003,0000,0007"));
    assert!(!world.exists("boot/limine.conf.before-octopus"));
    assert!(!world.exists("boot/EFI/BOOT/BOOTX64.EFI.before-octopus"));
}
#[test]
fn an_old_menu_is_set_aside() {
    let world = World::before(Step::Boot);
    world.write("boot/limine.conf", "of another system");
    world.write("boot/limine.conf.before-octopus", "even older");
    world.write("boot/boot/limine/limine.conf", "read first");
    world.write("boot/EFI/BOOT/BOOTX64.EFI", "of another system");
    world.run(&world.later(), Step::Boot).unwrap();
    assert_eq!(world.read("boot/limine.conf.before-octopus"), "even older");
    assert_eq!(
        world.read("boot/limine.conf.before-octopus-2"),
        "of another system"
    );
    assert!(!world.exists("boot/boot/limine/limine.conf"));
    assert_eq!(
        world.read("boot/EFI/BOOT/BOOTX64.EFI.before-octopus"),
        "of another system"
    );
    assert!(world.read("boot/limine.conf").starts_with("timeout: 5"));
}
#[test]
fn boot_fails_if_a_kernel_file_is_missing() {
    let world = World::before(Step::Boot);
    world.write("boot/initramfs-linux-cachyos-lts.img", "");
    let error = world.run(&world.later(), Step::Boot).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("initramfs-linux-cachyos-lts.img")
    );
    assert!(!world.exists("boot/limine.conf"));
}

const CONFIG: &str = "home/ana/.config/mango/config.conf";

#[test]
fn the_compositor_config_is_the_users() {
    let world = World::before(Step::Compositor);
    let runner = world.later();
    world.run(&runner, Step::Compositor).unwrap();
    assert!(world.read(CONFIG).contains("xkb_rules_layout=latam\n"));
    let lines = runner.lines();
    let chroot = starting(&lines, "arch-chroot");
    assert!(!chroot.is_empty() && chroot.iter().all(|l| l.starts_with("arch-chroot -u ana ")));
}
#[test]
fn an_earlier_mango_config_is_renamed() {
    let world = World::before(Step::Compositor);
    world.write(CONFIG, "# Octopus\nmine now\n");
    world.write("home/ana/.config/mango/other.conf", "x");
    world.run(&world.later(), Step::Compositor).unwrap();
    let aside = "home/ana/.config/mango.bak-20261222-193000";
    assert_eq!(
        world.read(&format!("{aside}/config.conf")),
        "# Octopus\nmine now\n"
    );
    assert!(world.exists(&format!("{aside}/other.conf")));
    // a second try finds what it wrote, not something to keep
    let runner = world.later();
    world.run(&runner, Step::Compositor).unwrap();
    assert!(!runner.lines().iter().any(|line| line.contains(" mv ")));
}
#[test]
fn links_that_lead_nowhere_do_not_stop_it() {
    // like one to a disk that is not connected
    for (link, aside) in [
        (".config", ".config.bak-20261222-193000"),
        (".config/mango", ".config/mango.bak-20261222-193000"),
        (
            ".config/mango/config.conf",
            ".config/mango/config.conf.bak-20261222-193000",
        ),
    ] {
        let world = World::before(Step::Compositor);
        let home = world.target().join("home/ana");
        let place = home.join(link);
        fs::create_dir_all(place.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("/nowhere/at/all", &place).unwrap();
        world.run(&world.later(), Step::Compositor).unwrap();
        assert!(world.read(CONFIG).starts_with("# Octopus"), "{link}");
        assert_eq!(
            fs::read_link(home.join(aside)).unwrap(),
            Path::new("/nowhere/at/all")
        );
    }
}
#[test]
fn a_linked_config_folder_cannot_escape() {
    let world = World::before(Step::Compositor);
    let outside = tempfile::tempdir().unwrap();
    let link = world.target().join("home/ana/.config");
    std::os::unix::fs::symlink(outside.path(), link).unwrap();
    // outside of a pretend chroot the link leads nowhere
    let programs = Programs {
        fake: world.dir.path().join("fake"),
        target: world.target(),
    };
    let runner = formats(sees(fixed(0), &after(&world.plan.draft)), 0)
        .when(move |cmd| (cmd.program == "findmnt").then(|| programs.answer(cmd))?)
        .when(|cmd| {
            cmd.args
                .contains(&"cat".into())
                .then(|| bad("no such file"))
        })
        .accept("arch-chroot -u ana");
    world.run(&runner, Step::Compositor).unwrap();
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}
#[test]
fn without_shell_the_step_does_nothing() {
    let world = World::before(Step::Shell);
    let runner = world.later();
    world.run(&runner, Step::Shell).unwrap();
    assert_eq!(runner.lines().len(), 2); // where it runs, and whether it is mounted
}

#[test]
fn a_good_installation_passes() {
    assert_eq!(World::before(Step::Check).labels(), [""; 0]);
}
#[test]
fn each_check_can_fail() {
    fn change(world: &World, inside: &str, from: &str, to: &str) {
        let old = world.read(inside);
        assert!(old.contains(from), "{inside} has no {from}");
        world.write(inside, &old.replace(from, to));
    }
    fn firmware(world: &World, from: &str, to: &str) {
        let path = world.dir.path().join("fake/efibootmgr");
        let old = fs::read_to_string(path).unwrap();
        assert!(old.contains(from));
        world.fake("efibootmgr", &old.replace(from, to));
    }
    type Break = fn(&World);
    let breaks: [(Break, &str); 20] = [
        (
            |w| change(w, "etc/fstab", "UUID=uuid-of-vdb1", "UUID=x"),
            "fstab",
        ),
        (
            |w| change(w, "boot/limine.conf", "vmlinuz-linux-cachyos-lts", "x"),
            "kernels",
        ),
        (
            |w| w.write("boot/initramfs-linux-cachyos-lts.img", ""),
            "kernels",
        ),
        (
            |w| change(w, "boot/limine.conf", "UUID=uuid-of-vda6", "UUID=x"),
            "boot options",
        ),
        (|w| firmware(w, "limine_x64.efi", "x"), "firmware"),
        (|w| firmware(w, "0003,0000", "0000,0003"), "firmware"),
        (|w| firmware(w, "bootmgfw.efi", "x"), "windows"),
        (|w| change(w, "boot/limine.conf", WINDOWS, "x"), "windows"),
        (
            |w| change(w, "etc/pacman.conf", "[cachyos]", "#"),
            "repositories",
        ),
        (
            |w| w.write("etc/pacman.d/mirrorlist", "#Server"),
            "repositories",
        ),
        (|w| w.fake("missing", "kitty\n"), "packages"),
        (|w| change(w, "etc/shadow", "ana:$y$hash", "ana:!"), "user"),
        (
            |w| change(w, "etc/shadow", "root:$y$hash", "root:*"),
            "user",
        ),
        (|w| change(w, "etc/passwd", "ana:x:", "ana:x:9"), "user"),
        (|w| w.fake("disabled", "greetd"), "services"),
        (
            |w| change(w, "etc/greetd/config.toml", "mango", "x"),
            "login",
        ),
        (
            |w| fs::remove_file(w.target().join("usr/bin/tuigreet")).unwrap(),
            "login",
        ),
        (|w| w.write(CONFIG, "bad"), "mango"),
        (|w| w.forget("efibootmgr"), "firmware"),
        (|w| w.fake("half-installed", "error: x"), "packages"),
    ];
    for (index, (break_it, label)) in breaks.into_iter().enumerate() {
        let world = World::before(Step::Check);
        break_it(&world);
        let labels = world.labels();
        // without that program nobody can say how Windows is either
        let labels: Vec<_> = labels
            .iter()
            .filter(|l| index != 18 || *l != "windows")
            .collect();
        assert!(
            labels.len() == 1 && labels[0].starts_with(label),
            "{index}: {labels:?}"
        );
    }
}
#[test]
fn a_kept_partition_that_moved_is_noticed() {
    let world = World::before(Step::Check);
    let mut disks = after(&world.plan.draft);
    disks[0].table.partitions[2].start += 2048;
    let runner = world.programs(sees(fixed(0), &disks));
    let failed = world.run(&runner, Step::Check).unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].label, "kept partitions");
}
#[test]
fn the_owner_check_looks_at_the_folder() {
    let mut world = World::before(Step::Check);
    // as if everything was made for someone else
    world.plan.user.fresh_id += 1;
    assert_eq!(world.labels(), ["user"]);
}
#[test]
fn what_mango_says_has_no_colors() {
    let world = World::before(Step::Check);
    world.write(CONFIG, "bad");
    let failed = world.run(&world.runner(), Step::Check).unwrap();
    assert_eq!(failed[0].detail, "[ERROR]: bad config");
}
