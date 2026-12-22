//! What this computer is, as far as the installer cares.

use std::fs;
use std::path::Path;

use octopus_core::plan::CpuLevel;

const V3: [&str; 7] = ["avx2", "bmi1", "bmi2", "fma", "f16c", "movbe", "abm"];
const V4: [&str; 5] = ["avx512f", "avx512bw", "avx512cd", "avx512dq", "avx512vl"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    pub uefi: bool,
    pub x86_64: bool,
    pub cpu: CpuLevel,
    pub amd_cpu: bool,
    pub amd_gpu: bool,
    pub memory_bytes: u64,
}

/// Reads `sys` and `proc` inside `root`, which is "/" except in tests.
pub fn read_machine(root: &Path) -> Machine {
    let read = |path: &str| fs::read_to_string(root.join(path)).unwrap_or_default();
    let cpuinfo = read("proc/cpuinfo");
    let flags: Vec<&str> = value(&cpuinfo, "flags").split_whitespace().collect();
    let amd_cpu = value(&cpuinfo, "vendor_id") == "AuthenticAMD";
    let family = value(&cpuinfo, "cpu family").parse().unwrap_or(0);
    let memory = value(&read("proc/meminfo"), "MemTotal").to_string();
    let kilobytes: u64 = memory
        .split(' ')
        .next()
        .and_then(|number| number.parse().ok())
        .unwrap_or(0);
    Machine {
        uefi: root.join("sys/firmware/efi").is_dir(),
        x86_64: flags.contains(&"lm"),
        cpu: level(&flags, amd_cpu, family),
        amd_cpu,
        amd_gpu: has_amd_card(&root.join("sys/bus/pci/devices")),
        memory_bytes: kilobytes * 1024,
    }
}

fn value<'a>(text: &'a str, name: &str) -> &'a str {
    let mut pairs = text.lines().filter_map(|line| line.split_once(':'));
    let found = pairs.find(|(key, _)| key.trim() == name);
    found.map_or("", |(_, value)| value.trim())
}

fn level(flags: &[&str], amd: bool, family: u32) -> CpuLevel {
    let all = |wanted: &[&str]| wanted.iter().all(|flag| flags.contains(flag));
    if !all(&V3) {
        CpuLevel::Base
    } else if !all(&V4) {
        CpuLevel::V3
    } else if amd && matches!(family, 25 | 26) {
        // Zen 4 and Zen 5. Zen 3 is also 25, but does not have AVX-512.
        CpuLevel::Znver4
    } else {
        CpuLevel::V4
    }
}

fn has_amd_card(devices: &Path) -> bool {
    let Ok(entries) = fs::read_dir(devices) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let read = |name| fs::read_to_string(entry.path().join(name)).unwrap_or_default();
        read("class").starts_with("0x03") && read("vendor").trim() == "0x1002"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_V4: &str = "avx512f avx512bw avx512cd avx512dq avx512vl";
    const FULL_V3: &str = "lm avx2 bmi1 bmi2 fma f16c movbe abm";

    fn cpu(vendor: &str, family: u32, flags: &str) -> Machine {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("proc")).unwrap();
        let text = format!(
            "processor\t: 0\nvendor_id\t: {vendor}\ncpu family\t: {family}\nflags\t\t: fpu {flags}\n\n\
             processor\t: 1\nvendor_id\t: {vendor}\n"
        );
        fs::write(root.path().join("proc/cpuinfo"), text).unwrap();
        let memory = "MemTotal:       32000000 kB\nMemFree: 5 kB\n";
        fs::write(root.path().join("proc/meminfo"), memory).unwrap();
        read_machine(root.path())
    }

    #[test]
    fn knows_the_cpu_level() {
        let v4 = format!("{FULL_V3} {FULL_V4}");
        for (vendor, family, flags, level) in [
            ("AuthenticAMD", 26, v4.as_str(), CpuLevel::Znver4),
            ("AuthenticAMD", 25, v4.as_str(), CpuLevel::Znver4),
            ("AuthenticAMD", 25, FULL_V3, CpuLevel::V3),
            ("GenuineIntel", 6, v4.as_str(), CpuLevel::V4),
            ("GenuineIntel", 6, FULL_V3, CpuLevel::V3),
            ("GenuineIntel", 6, "lm avx2", CpuLevel::Base),
            ("GenuineIntel", 6, "lm", CpuLevel::Base),
        ] {
            let machine = cpu(vendor, family, flags);
            assert_eq!(machine.cpu, level, "{vendor} {family} {flags}");
            assert_eq!(machine.amd_cpu, vendor == "AuthenticAMD");
            assert!(machine.x86_64 && !machine.uefi);
            assert_eq!(machine.memory_bytes, 32_000_000 * 1024);
        }
    }
    #[test]
    fn finds_an_amd_card() {
        let root = tempfile::tempdir().unwrap();
        let devices = root.path().join("sys/bus/pci/devices");
        let add = |name: &str, class: &str, vendor: &str| {
            let device = devices.join(name);
            fs::create_dir_all(&device).unwrap();
            fs::write(device.join("class"), format!("{class}\n")).unwrap();
            fs::write(device.join("vendor"), format!("{vendor}\n")).unwrap();
        };
        add("0000:00:00.0", "0x060000", "0x1022");
        add("0000:01:00.0", "0x030000", "0x10de");
        add("0000:02:00.1", "0x040300", "0x1002"); // its sound
        assert!(!read_machine(root.path()).amd_gpu);
        add("0000:02:00.0", "0x030000", "0x1002");
        assert!(read_machine(root.path()).amd_gpu);
        fs::create_dir_all(root.path().join("sys/firmware/efi")).unwrap();
        assert!(read_machine(root.path()).uefi);
    }
    #[test]
    fn an_empty_computer_is_not_a_crash() {
        let machine = read_machine(Path::new("/does-not-exist"));
        assert_eq!((machine.cpu, machine.x86_64), (CpuLevel::Base, false));
    }
}
