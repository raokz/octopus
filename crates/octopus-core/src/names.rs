//! What a user, a computer and a password can be called.

use thiserror::Error;

/// Users and groups of the system. `useradd` also makes a group with the name
/// of the user, so both count.
const TAKEN: [&str; 57] = [
    "adm",
    "alpm",
    "audio",
    "avahi",
    "bin",
    "clock",
    "daemon",
    "dbus",
    "disk",
    "empower",
    "floppy",
    "ftp",
    "games",
    "git",
    "greeter",
    "http",
    "input",
    "kmem",
    "kvm",
    "lock",
    "log",
    "lp",
    "mail",
    "mem",
    "network",
    "nobody",
    "optical",
    "pcscd",
    "polkitd",
    "power",
    "proc",
    "render",
    "rfkill",
    "root",
    "scanner",
    "seat",
    "sgx",
    "smmsp",
    "storage",
    "sys",
    "tss",
    "tty",
    "users",
    "utmp",
    "uucp",
    "uuidd",
    "video",
    "wheel",
    "wpa_supplicant",
    "nm-openvpn",
    "rtkit",
    "geoclue",
    "sddm",
    "flatpak",
    "colord",
    "cups",
    "localhost",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum NameError {
    #[error("it is empty")]
    Empty,
    #[error("it is too long")]
    TooLong,
    #[error("it has a character that is not allowed")]
    BadCharacter,
    #[error("it cannot start or end like that")]
    BadStart,
    #[error("the system already uses it")]
    Taken,
}

pub fn check_user(name: &str) -> Result<(), NameError> {
    let first = name.chars().next().ok_or(NameError::Empty)?;
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-');
    if !name.chars().all(allowed) {
        return Err(NameError::BadCharacter);
    }
    if first.is_ascii_digit() || first == '-' {
        return Err(NameError::BadStart);
    }
    if name.len() > 32 {
        return Err(NameError::TooLong);
    }
    if TAKEN.contains(&name) || name.starts_with("systemd-") {
        return Err(NameError::Taken);
    }
    Ok(())
}

pub fn check_hostname(name: &str) -> Result<(), NameError> {
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(NameError::BadCharacter);
    }
    if name.starts_with('-') || name.ends_with('-') {
        return Err(NameError::BadStart);
    }
    if name.len() > 63 {
        return Err(NameError::TooLong);
    }
    if name.eq_ignore_ascii_case("localhost") {
        return Err(NameError::Taken);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum PasswordError {
    #[error("it is empty")]
    Empty,
    #[error("the two are different")]
    Mismatch,
    /// It could not be typed at the login screen.
    #[error("it has a control character")]
    ControlCharacter,
}

pub fn check_password(first: &str, second: &str) -> Result<(), PasswordError> {
    if first.is_empty() {
        return Err(PasswordError::Empty);
    }
    if first.chars().any(char::is_control) {
        return Err(PasswordError::ControlCharacter);
    }
    if first != second {
        return Err(PasswordError::Mismatch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::NameError::*;
    use super::*;

    #[test]
    fn user_names() {
        for ok in ["ana", "_x", "a-b9", &"a".repeat(32)] {
            assert_eq!(check_user(ok), Ok(()), "{ok}");
        }
        for (bad, why) in [
            ("", Empty),
            ("9a", BadStart),
            ("-a", BadStart),
            ("Ana", BadCharacter),
            ("ñ", BadCharacter),
            ("a b", BadCharacter),
            ("a:b", BadCharacter),
            ("root", Taken),
            ("http", Taken),
            ("video", Taken),
            ("greeter", Taken),
            ("systemd-network", Taken),
            (&"a".repeat(33), TooLong),
        ] {
            assert_eq!(check_user(bad), Err(why), "{bad}");
        }
    }
    #[test]
    fn computer_names() {
        for ok in ["smooty", "PC-de-Ana", "9"] {
            assert_eq!(check_hostname(ok), Ok(()), "{ok}");
        }
        for (bad, why) in [
            ("", Empty),
            ("-a", BadStart),
            ("a-", BadStart),
            ("a.b", BadCharacter),
            ("a_b", BadCharacter),
            ("ñandú", BadCharacter),
            ("localhost", Taken),
            (&"a".repeat(64), TooLong),
        ] {
            assert_eq!(check_hostname(bad), Err(why), "{bad}");
        }
    }
    #[test]
    fn passwords() {
        assert_eq!(check_password("Ñu:1'2 x", "Ñu:1'2 x"), Ok(()));
        assert_eq!(check_password("", ""), Err(PasswordError::Empty));
        assert_eq!(check_password("a", "b"), Err(PasswordError::Mismatch));
        let line = "a\nroot:b";
        assert_eq!(
            check_password(line, line),
            Err(PasswordError::ControlCharacter)
        );
    }
}
