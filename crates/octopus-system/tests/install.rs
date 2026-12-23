//! Whole installations on virtual disks. Run with `vm/install.sh`, never
//! directly: each test expects its own disks.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, chown, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use octopus_core::component::Catalog;
use octopus_core::disk::{FsKind, LockReason};
use octopus_core::draft::Draft;
use octopus_core::fixtures::{new_part, plan_for};
use octopus_core::names::{NameError, check_user};
use octopus_core::plan::{InstallPlan, Owner};
use octopus_core::size::{GIB, SizeSpec};
use octopus_system::apply::Progress;
use octopus_system::journal::{Journal, Outcome, install};
use octopus_system::machine::read_machine;
use octopus_system::peek::detect_locks;
use octopus_system::preflight::{
    PreflightError, Resolved, Sources, check_space, online, prepare_sources, resolve,
};
use octopus_system::probe::probe;
use octopus_system::runner::{Cmd, CommandRunner, RealRunner};
use octopus_system::secret::Secret;
use octopus_system::steps::{Context, Event, STEPS, Step, StepError, unmount};

// not /mnt: in WSL that would hide the DNS settings, which are in /mnt/wsl
const TARGET: &str = "/run/new-system";
const STATE: &str = "/run/octopus";
static NEVER: AtomicBool = AtomicBool::new(false);
const PASSWORD: &str = "Ñu:1'2 x";
const KEPT: [&str; 4] = ["/dev/vda1", "/dev/vda2", "/dev/vda3", "/dev/vda4"];

fn sh(program: &str, args: &[&str]) -> String {
    sh_with(program, args, "")
}
fn sh_with(program: &str, args: &[&str], input: &str) -> String {
    let cmd = Cmd::new(program, args).stdin(input);
    let output = RealRunner.check(&cmd).unwrap_or_else(|e| panic!("{e}"));
    output.stdout
}
fn sfdisk(disk: &str, script: &str) {
    let args = [
        "--quiet",
        "--wipe",
        "always",
        "--wipe-partitions",
        "always",
        disk,
    ];
    sh_with("sfdisk", &args, script);
    sh("udevadm", &["settle"]);
}
fn put(path: &str, text: &str) {
    let path = Path::new(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}
/// Mounts it, and unmounts it at the end.
fn inside<T>(node: &str, kind: &str, options: &str, look: impl FnOnce(&str) -> T) -> T {
    let dir = "/tmp/mounted";
    fs::create_dir_all(dir).unwrap();
    sh("mount", &["-t", kind, "-o", options, node, dir]);
    let result = look(dir);
    sh("umount", &[dir]);
    result
}
fn fingerprints(nodes: &[&str]) -> String {
    sh("sync", &[]);
    sh("sha256sum", nodes)
}

type Tree = BTreeMap<String, (u32, u32, u32, Vec<u8>)>;

/// Every file with its owner, mode and content.
fn tree(root: &str) -> Tree {
    let mut found = Tree::new();
    let mut folders = vec![PathBuf::from(root)];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            let content = if meta.is_symlink() {
                fs::read_link(&path)
                    .unwrap()
                    .into_os_string()
                    .into_encoded_bytes()
            } else if meta.is_dir() {
                folders.push(path.clone());
                Vec::new()
            } else {
                fs::read(&path).unwrap()
            };
            let name = path.strip_prefix(root).unwrap().display().to_string();
            found.insert(name, (meta.uid(), meta.gid(), meta.mode(), content));
        }
    }
    found
}

struct Lab {
    catalog: Catalog,
    password: Secret,
    sources: Sources,
}

impl Lab {
    fn new() -> Self {
        let vm = Command::new("systemd-detect-virt").arg("--vm").output();
        assert!(
            vm.unwrap().status.success() && Path::new("/dev/vda").exists(),
            "run vm/install.sh"
        );
        let cache = std::env::var("OCTOPUS_CACHE").expect("run vm/install.sh");
        let efivars = "/sys/firmware/efi/efivars";
        if fs::read_dir(efivars).unwrap().next().is_none() {
            sh("mount", &["-t", "efivarfs", "efivarfs", efivars]);
        }
        keyring(&cache);
        let level = read_machine(Path::new("/")).cpu;
        let mut sources = prepare_sources(Path::new(STATE), level).unwrap();
        let options = format!("[options]\nGPGDir = /tmp/gnupg\nCacheDir = {cache}/packages\n");
        fs::create_dir_all(format!("{cache}/packages")).unwrap();
        let config = fs::read_to_string(&sources.config).unwrap();
        fs::write(&sources.config, config.replace("[options]\n", &options)).unwrap();
        sources.shared_cache = Some(format!("{cache}/packages").into());
        Self {
            catalog: Catalog::embedded().unwrap(),
            password: Secret::new(PASSWORD.into()),
            sources,
        }
    }
    fn context<'a>(&'a self, plan: &'a InstallPlan) -> Context<'a> {
        Context {
            runner: &RealRunner,
            plan,
            catalog: &self.catalog,
            password: &self.password,
            sources: &self.sources,
            target: Path::new(TARGET),
            state: Path::new(STATE),
            retry_wait: Duration::from_secs(1),
            stop: &NEVER,
        }
    }
    fn resolve(&self, packages: &[String]) -> Result<Resolved, PreflightError> {
        resolve(
            &RealRunner,
            &self.sources,
            packages,
            Path::new("/tmp/resolve"),
        )
    }
    fn install(&self, plan: &InstallPlan, from: Step, tell: &mut dyn FnMut(Event)) -> Outcome {
        self.stoppable(plan, from, &AtomicBool::new(false), tell)
    }
    fn stoppable(
        &self,
        plan: &InstallPlan,
        from: Step,
        stop: &AtomicBool,
        tell: &mut dyn FnMut(Event),
    ) -> Outcome {
        let mut journal = Journal::open(Path::new(STATE)).unwrap();
        install(&self.context(plan), from, &mut journal, stop, tell)
    }
}

/// What the live system of CachyOS already has.
fn keyring(cache: &str) {
    let saved = format!("{cache}/gnupg");
    if !Path::new(&saved).exists() {
        let key = |args: &[&str]| sh("pacman-key", &[&["--gpgdir", "/tmp/gnupg"], args].concat());
        key(&["--init"]);
        key(&["--populate", "archlinux"]);
        let server = "keyserver.ubuntu.com";
        key(&["--keyserver", server, "--recv-keys", "F3B607488DB35A47"]);
        key(&["--lsign-key", "F3B607488DB35A47"]);
        fs::create_dir_all(&saved).unwrap();
        for file in ["pubring.gpg", "trustdb.gpg", "gpg.conf"] {
            fs::copy(format!("/tmp/gnupg/{file}"), format!("{saved}/{file}")).unwrap();
        }
        return;
    }
    fs::create_dir_all("/tmp/gnupg").unwrap();
    for file in fs::read_dir(saved).unwrap().flatten() {
        if file.file_type().unwrap().is_file() {
            fs::copy(file.path(), Path::new("/tmp/gnupg").join(file.file_name())).unwrap();
        }
    }
}

/// The disks as the installer sees them.
fn draft() -> Draft {
    sh("udevadm", &["settle"]);
    let mut disks = probe(&RealRunner).unwrap().disks;
    disks.retain(|d| d.path.starts_with("/dev/vd"));
    detect_locks(&RealRunner, &mut disks, Path::new("/tmp/peek"));
    Draft::from_disks(disks)
}
fn add(draft: &mut Draft, disk: usize, size: SizeSpec, fs: FsKind, mount: &str) {
    let disk = &mut draft.disks[disk];
    let gap = disk.free_spaces().pop().unwrap();
    disk.create(&gap, new_part(size, fs, Some(mount))).unwrap();
}
/// Empty disks: / on ext4 and the other one for files.
fn one_disk() -> InstallPlan {
    let mut draft = draft();
    for disk in &mut draft.disks {
        disk.replace_table().unwrap();
    }
    add(
        &mut draft,
        0,
        SizeSpec::Bytes(4 * GIB),
        FsKind::Vfat,
        "/boot",
    );
    add(&mut draft, 0, SizeSpec::Rest, FsKind::Ext4, "/");
    add(&mut draft, 1, SizeSpec::Rest, FsKind::Xfs, "/mnt/datos");
    let mut plan = plan_for(draft);
    plan.cpu = read_machine(Path::new("/")).cpu;
    plan.user.autologin = true;
    plan
}
fn contains_password(folder: &str) -> Vec<String> {
    let secret = PASSWORD.as_bytes();
    let files = tree(folder).into_iter();
    let found = files.filter(|(_, (.., text))| text.windows(secret.len()).any(|w| w == secret));
    found.map(|(name, _)| name).collect()
}
fn show(event: Event) {
    match event {
        Event::Started(step) => println!("== {step:?} {}", sh("date", &["+%T"]).trim()),
        Event::Finished(_) | Event::Line(_) | Event::Disk(_) | Event::Again => {}
    }
}

fn windows() {
    sfdisk(
        "/dev/vda",
        "label: gpt\n\
         size=200MiB, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name=\"EFI system partition\"\n\
         size=16MiB, type=E3C9E316-0B5C-4DB8-817D-F92DF00215AE, name=\"Microsoft reserved partition\"\n\
         size=1GiB, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, name=\"Basic data partition\"\n\
         size=300MiB, type=DE94BBA4-06D1-4D40-A16A-BFD50179D6AC, attrs=\"RequiredPartition GUID:63\"\n",
    );
    sh("mkfs.fat", &["-F", "32", "/dev/vda1"]);
    for node in ["/dev/vda3", "/dev/vda4"] {
        sh("mkfs.ntfs", &["--quick", "--quiet", node]);
    }
    // the UEFI shell says its name when it starts, which is all that is needed
    let shell = std::env::var("OCTOPUS_SHELL").expect("run vm/install.sh");
    inside("/dev/vda1", "vfat", "rw", |dir| {
        let folder = format!("{dir}/EFI/Microsoft/Boot");
        fs::create_dir_all(&folder).unwrap();
        fs::copy(shell, format!("{folder}/bootmgfw.efi")).unwrap();
        put(&format!("{dir}/startup.nsh"), "echo WINDOWS-STARTED\r\n");
    });
    let loader = r"\EFI\Microsoft\Boot\bootmgfw.efi";
    let label = "Windows Boot Manager";
    let place = ["--create", "--disk", "/dev/vda", "--part", "1"];
    let name = ["--label", label, "--loader", loader];
    sh("efibootmgr", &[place.as_slice(), &name].concat());
}

/// The disk for /home, with two people and an earlier desktop.
fn old_home() {
    sfdisk(
        "/dev/vdb",
        "label: gpt\ntype=933AC7E1-2EB4-4F13-B844-0E14E2AEF915\n",
    );
    sh("mkfs.ext4", &["-q", "/dev/vdb1"]);
    inside("/dev/vdb1", "ext4", "rw", |dir| {
        for (path, text) in [
            ("ana/notas/uno.txt", "uno"),
            ("ana/.bashrc", "# mine\n"),
            ("ana/.config/mango/config.conf", "# old\n"),
            ("ana/.config/mango/extra.conf", "# old too\n"),
            ("beto/fotos/a.jpg", "jpg"),
        ] {
            put(&format!("{dir}/{path}"), text);
        }
        symlink("/var/cache/home-ana", format!("{dir}/ana/.cache")).unwrap();
        sh("chown", &["-Rh", "1234:1234", &format!("{dir}/ana")]);
        sh("chown", &["-R", "1000:1000", &format!("{dir}/beto")]);
        chown(format!("{dir}/ana/notas/uno.txt"), Some(1234), Some(998)).unwrap();
        let mode = fs::Permissions::from_mode(0o700);
        fs::set_permissions(format!("{dir}/ana"), mode).unwrap();
    });
}

/// For `vm/keyboard.sh`, which does the rest with the real program.
#[test]
#[ignore = "needs a virtual machine"]
fn only_the_disks_of_this_pc() {
    Lab::new();
    windows();
    old_home();
}

#[test]
#[ignore = "needs a virtual machine"]
fn this_pc() {
    let lab = Lab::new();
    windows();
    old_home();
    let kept = fingerprints(&KEPT);
    let home = |options| inside("/dev/vdb1", "ext4", options, tree);
    let before = home("ro");

    let mut draft = draft();
    assert_eq!(
        draft.disks[0].parts[0].part.lock,
        Some(LockReason::WindowsBoot)
    );
    add(
        &mut draft,
        0,
        SizeSpec::Bytes(4 * GIB),
        FsKind::Vfat,
        "/boot",
    );
    add(&mut draft, 0, SizeSpec::Rest, FsKind::Btrfs, "/");
    draft.disks[1].set_mount(1, Some("/home".into())).unwrap();
    let mut plan = plan_for(draft);
    assert!(plan.windows_boot.is_some());
    plan.cpu = read_machine(Path::new("/")).cpu;
    plan.user.reuse = Some(Owner {
        uid: 1234,
        gid: 1234,
    });
    plan.user.cache_on_root = true;

    assert!(online(&RealRunner));
    check_space(&RealRunner, &plan, Path::new("/tmp/peek")).unwrap();
    let resolved = lab.resolve(&plan.packages(&lab.catalog)).unwrap();
    println!(
        "{} packages, {} bytes",
        resolved.packages.len(),
        resolved.download_bytes
    );

    let outcome = lab.install(&plan, Step::Partitions, &mut show);
    if outcome != Outcome::Installed {
        let log = fs::read_to_string(format!("{STATE}/install.log")).unwrap();
        let lines: Vec<_> = log.lines().collect();
        println!("{}", lines[lines.len().saturating_sub(40)..].join("\n"));
    }
    assert_eq!(outcome, Outcome::Installed);
    assert_eq!(fingerprints(&KEPT), kept);
    assert_eq!(Journal::unfinished(Path::new(STATE)), None);
    assert_eq!(contains_password(STATE), [""; 0]);

    let mut after = home("ro");
    let moved: Vec<_> = after
        .keys()
        .filter(|k| k.contains("mango.bak-"))
        .cloned()
        .collect();
    assert_eq!(moved.len(), 3, "{moved:?}");
    let written = after.remove("ana/.config/mango/config.conf").unwrap();
    assert_eq!((written.0, written.1), (1234, 1234));
    assert!(
        String::from_utf8(written.3)
            .unwrap()
            .contains("xkb_rules_layout=latam\n")
    );
    after.remove("ana/.config/mango");
    for name in moved {
        let start = name.find(".bak-").unwrap();
        let old = format!(
            "{}{}",
            &name[..start],
            &name[start + ".bak-20261222-193000".len()..]
        );
        let file = after.remove(&name).unwrap();
        after.insert(old, file);
    }
    // what a new account has and this one did not
    for name in ["ana/.bash_logout", "ana/.bash_profile"] {
        let added = after.remove(name).unwrap();
        assert_eq!((added.0, added.1), (1234, 1234));
    }
    assert_eq!(after, before);

    let options = "ro,subvol=/@";
    inside("/dev/vda6", "btrfs", options, |root| {
        for file in ["passwd", "group"] {
            let text = fs::read_to_string(format!("{root}/etc/{file}")).unwrap();
            for name in text.lines().map(|l| l.split(':').next().unwrap()) {
                let taken = check_user(name);
                assert!(
                    name == "ana" || taken == Err(NameError::Taken),
                    "{name}: {taken:?}"
                );
            }
        }
        let installed = sh(
            "pacman",
            &[
                "--root",
                root,
                "--dbpath",
                &format!("{root}/var/lib/pacman"),
                "-Qq",
            ],
        );
        let installed: Vec<_> = installed.lines().collect();
        assert_eq!(installed, resolved.packages);
        assert_eq!(contains_password(&format!("{root}/etc")), [""; 0]);
        let shells = ["fish", "zsh", "snapper"];
        assert!(
            !installed
                .iter()
                .any(|p| shells.iter().any(|s| p.contains(s)))
        );
    });
    inside("/dev/vda6", "btrfs", "ro,subvol=/@log", |log| {
        assert_eq!(contains_password(log), [""; 0]);
        assert!(Path::new(log).join("octopus/tables/vda-1.sfdisk").exists());
    });
    let entries = sh("efibootmgr", &[]);
    println!("{entries}");
    assert!(entries.contains("Windows Boot Manager"));
}

/// Takes away what turns on the system `this_pc` installed, and lets `pacman`
/// put it back.
#[test]
#[ignore = "needs a virtual machine"]
fn renew_boot() {
    let _lab = Lab::new();
    fs::create_dir_all(TARGET).unwrap();
    let options = "noatime,compress=zstd,subvol=/@";
    sh(
        "mount",
        &["-t", "btrfs", "-o", options, "/dev/vda6", TARGET],
    );
    sh(
        "mount",
        &["-t", "vfat", "/dev/vda5", &format!("{TARGET}/boot")],
    );
    let boot = [
        "vmlinuz-linux-cachyos",
        "vmlinuz-linux-cachyos-lts",
        "initramfs-linux-cachyos.img",
        "initramfs-linux-cachyos-lts.img",
        "EFI/limine/limine_x64.efi",
    ];
    for file in boot {
        fs::remove_file(format!("{TARGET}/boot/{file}")).unwrap();
    }
    let cache = std::env::var("OCTOPUS_CACHE").unwrap();
    let folder = format!("{TARGET}/root/renew");
    fs::create_dir_all(&folder).unwrap();
    let mut args = vec![TARGET.to_string()];
    args.extend(["pacman", "-U", "--noconfirm"].map(String::from));
    for file in fs::read_dir(format!("{cache}/packages")).unwrap().flatten() {
        let name = file.file_name().into_string().unwrap();
        let ours = ["linux-cachyos-lts-", "linux-cachyos-", "limine-"]
            .iter()
            .any(|p| {
                name.strip_prefix(p)
                    .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
            });
        if ours && name.ends_with(".zst") {
            fs::copy(file.path(), format!("{folder}/{name}")).unwrap();
            args.push(format!("/root/renew/{name}"));
        }
    }
    assert_eq!(args.len(), 7, "{args:?}");
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    sh("arch-chroot", &args);
    fs::remove_dir_all(&folder).unwrap();
    for file in boot {
        let found = fs::metadata(format!("{TARGET}/boot/{file}")).unwrap();
        assert!(found.len() > 0, "{file}");
    }
    sh("umount", &["--recursive", TARGET]);
}

#[test]
#[ignore = "needs a virtual machine"]
fn on_two_empty_disks() {
    let lab = Lab::new();
    let plan = one_disk();
    let outcome = lab.install(&plan, Step::Partitions, &mut show);
    assert_eq!(outcome, Outcome::Installed);
}

/// Over another Arch: its /boot stays, and so does a home whose settings are
/// in a disk that is not here. And `pacman` is cut while it unpacks.
#[test]
#[ignore = "needs a virtual machine"]
fn over_an_old_system() {
    let lab = Lab::new();
    sfdisk(
        "/dev/vda",
        "label: gpt\nsize=4GiB, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B\n\
         type=0FC63DAF-8483-4772-8E79-3D69D8477DE4\n",
    );
    sh("mkfs.fat", &["-F", "32", "/dev/vda1"]);
    sh("mkfs.ext4", &["-q", "/dev/vda2"]);
    let old = [
        "amd-ucode.img",
        "vmlinuz-linux-cachyos",
        "initramfs-linux-cachyos.img",
        "photo.jpg",
    ];
    inside("/dev/vda1", "vfat", "rw", |dir| {
        for name in old {
            put(&format!("{dir}/{name}"), "old");
        }
        put(&format!("{dir}/limine.conf"), "/Old\n");
    });
    old_home();
    let elsewhere = Path::new("/mnt/another/config");
    inside("/dev/vdb1", "ext4", "rw", |dir| {
        let settings = format!("{dir}/ana/.config");
        fs::remove_dir_all(&settings).unwrap();
        symlink(elsewhere, &settings).unwrap();
        sh("chown", &["-h", "1234:1234", &settings]);
    });

    let mut draft = draft();
    let disk = &mut draft.disks[0];
    disk.set_mount(1, Some("/boot".into())).unwrap();
    disk.format(2, FsKind::Btrfs, None).unwrap();
    disk.set_mount(2, Some("/".into())).unwrap();
    draft.disks[1].set_mount(1, Some("/home".into())).unwrap();
    let mut plan = plan_for(draft);
    plan.cpu = read_machine(Path::new("/")).cpu;
    plan.user.reuse = Some(Owner {
        uid: 1234,
        gid: 1234,
    });
    let mut cut = false;
    let outcome = lab.install(&plan, Step::Partitions, &mut |event| {
        if let Event::Line(line) = &event
            && line.contains("installing linux-firmware")
            && !cut
        {
            cut = true;
            sh("pkill", &["-KILL", "-x", "pacman"]);
        }
        show(event);
    });
    println!("{outcome:?}");
    assert!(cut);
    assert!(matches!(
        outcome,
        Outcome::Stopped {
            step: Step::Base,
            ..
        }
    ));
    assert_eq!(
        lab.install(&plan, Step::Base, &mut show),
        Outcome::Installed
    );
    inside("/dev/vda2", "btrfs", "ro,subvol=/@", |root| {
        // made by a program that runs when everything is unpacked
        let certificates = format!("{root}/etc/ssl/certs/ca-certificates.crt");
        assert!(fs::metadata(certificates).unwrap().len() > 100_000);
        let database = format!("{root}/var/lib/pacman");
        sh("pacman", &["--root", root, "--dbpath", &database, "-Dkq"]);
        let extra = sh("find", &[&format!("{root}/etc"), "-name", "*.pacnew"]);
        assert_eq!(extra, "");
    });
    inside("/dev/vda1", "vfat", "ro", |dir| {
        let read = |name: &str| fs::read(format!("{dir}/{name}")).unwrap();
        assert_eq!(read("photo.jpg"), b"old");
        assert!(old[..3].iter().all(|name| read(name) != b"old"));
    });
    inside("/dev/vdb1", "ext4", "ro", |dir| {
        let names = fs::read_dir(format!("{dir}/ana")).unwrap().flatten();
        let aside = names.filter(|f| f.file_name().to_string_lossy().starts_with(".config.bak-"));
        let aside: Vec<_> = aside.map(|f| fs::read_link(f.path()).unwrap()).collect();
        assert_eq!(aside, [elsewhere]);
    });
}

#[test]
#[ignore = "needs a virtual machine"]
fn a_cut_network_can_be_retried() {
    let mut lab = Lab::new();
    lab.sources.shared_cache = None;
    let plan = one_disk();
    // Packages that are already here would not notice the cut.
    let config = fs::read_to_string(&lab.sources.config).unwrap();
    let no_cache = config.lines().filter(|l| !l.starts_with("CacheDir"));
    let no_cache: String = no_cache.map(|l| l.to_string() + "\n").collect();
    fs::write(&lab.sources.config, no_cache).unwrap();
    let device = sh("ip", &["-o", "route", "show", "default"]);
    let device = device
        .split_whitespace()
        .skip_while(|w| *w != "dev")
        .nth(1)
        .unwrap();
    let route = sh("ip", &["-o", "route", "show", "default"]);
    let outcome = lab.install(&plan, Step::Partitions, &mut |event| {
        if let Event::Line(line) = &event
            && line.contains("downloading")
            && Path::new(&format!("/sys/class/net/{device}")).exists()
        {
            let _ = RealRunner.run(&Cmd::new("ip", &["link", "set", device, "down"]));
        }
        show(event);
    });
    let Outcome::Stopped { step, error } = outcome else {
        panic!("{outcome:?}");
    };
    println!("{error}");
    assert_eq!(step, Step::Base);
    assert!(!online(&RealRunner));
    sh("ip", &["link", "set", device, "up"]);
    let route: Vec<&str> = route.split_whitespace().take(5).collect();
    let _ = RealRunner.run(&Cmd::new(
        "ip",
        &[&["route", "add"], route.as_slice()].concat(),
    ));
    let ids = || {
        sh(
            "blkid",
            &["--probe", "--match-tag", "UUID", "/dev/vda1", "/dev/vda2"],
        )
    };
    let before = ids();
    // The second time from the packages that are here, so it does not take long.
    fs::write(&lab.sources.config, config).unwrap();
    lab.sources.shared_cache = Some("/".into());
    assert_eq!(
        lab.install(&plan, Step::Base, &mut show),
        Outcome::Installed
    );
    assert_eq!(ids(), before);
}

#[test]
#[ignore = "needs a virtual machine"]
fn a_full_disk_says_so() {
    let lab = Lab::new();
    let plan = one_disk();
    let outcome = lab.install(&plan, Step::Partitions, &mut |event| {
        if event == Event::Started(Step::Base) {
            let free = sh("df", &["--output=avail", "--block-size=1M", TARGET]);
            let free: u64 = free.lines().last().unwrap().trim().parse().unwrap();
            let size = format!("{}M", free - 500);
            sh(
                "fallocate",
                &["--length", &size, &format!("{TARGET}/filler")],
            );
        }
        show(event);
    });
    let Outcome::Stopped { step, error } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(step, Step::Base);
    let error = error.to_string();
    assert!(
        error.contains("not enough free disk space") || error.contains("No space left"),
        "{error}"
    );
    unmount(&RealRunner, Path::new(TARGET)).unwrap();
    assert!(!fs::read_to_string("/proc/mounts").unwrap().contains(TARGET));
}

#[test]
#[ignore = "needs a virtual machine"]
fn a_missing_package_touches_nothing() {
    let lab = Lab::new();
    let before = fingerprints(&["/dev/vdb"]);
    let packages = ["base", "does-not-exist", "nor-this-one"].map(String::from);
    let missing = packages[1..].to_vec();
    assert_eq!(
        lab.resolve(&packages),
        Err(PreflightError::MissingPackages(missing))
    );
    assert_eq!(fingerprints(&["/dev/vdb"]), before);
}

/// Runs in its own process, which gets killed.
#[test]
#[ignore = "started by killed_at_every_step"]
fn child_that_gets_killed() {
    let Ok(step) = std::env::var("OCTOPUS_KILL_AT") else {
        return;
    };
    let at = STEPS[step.parse::<usize>().unwrap()];
    let lab = Lab::new();
    let text = fs::read_to_string("/tmp/plan.json").unwrap();
    let plan: InstallPlan = serde_json::from_str(&text).unwrap();
    let from = Journal::unfinished(Path::new(STATE)).map_or(Step::Partitions, |u| u.step);
    lab.install(&plan, from, &mut |event| {
        show(event.clone());
        if event == Event::Started(at) {
            let me = std::process::id().to_string();
            sh("kill", &["-KILL", &me]);
        }
    });
}

#[test]
#[ignore = "needs a virtual machine"]
fn killed_at_every_step() {
    let lab = Lab::new();
    let plan = one_disk();
    fs::write("/tmp/plan.json", serde_json::to_string(&plan).unwrap()).unwrap();
    for (index, step) in STEPS.into_iter().enumerate() {
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "child_that_gets_killed",
                "--nocapture",
            ])
            .env("OCTOPUS_KILL_AT", index.to_string())
            .status()
            .unwrap();
        assert!(!child.success(), "{step:?}");
        let unfinished = Journal::unfinished(Path::new(STATE)).map(|u| u.step);
        // before the first one there is nothing to tell
        assert_eq!(unfinished, (index > 0).then_some(step));
    }
    assert_eq!(
        lab.install(&plan, Step::Check, &mut show),
        Outcome::Installed
    );
}

#[test]
#[ignore = "needs a virtual machine"]
fn a_closed_terminal_leaves_whole_tables() {
    let lab = Lab::new();
    sfdisk("/dev/vda", "label: gpt\nsize=1GiB, name=\"old\"\n");
    let plan = one_disk();
    let stop = AtomicBool::new(false);
    let outcome = lab.stoppable(&plan, Step::Partitions, &stop, &mut |event| {
        if matches!(event, Event::Disk(Progress::WritingTable { .. })) {
            stop.store(true, Ordering::Relaxed);
        }
    });
    assert_eq!(outcome, Outcome::Interrupted { step: Step::Mount });
    let table = sh("sfdisk", &["--dump", "/dev/vda"]);
    assert_eq!(table.matches("/dev/vda").count(), 3, "{table}"); // its name and both
    let unfinished = Journal::unfinished(Path::new(STATE)).unwrap();
    assert_eq!(unfinished.touched, ["/dev/vda", "/dev/vdb"]);
    let saved = fs::read_to_string(&unfinished.backups[0].dump).unwrap();
    assert!(saved.contains("name=\"old\""));
    // and nothing can go on in a system that is not mounted
    let outcome = lab.install(&plan, Step::Configure, &mut show);
    assert!(matches!(
        outcome,
        Outcome::Stopped {
            error: StepError::Unexpected(_),
            ..
        }
    ));
}
