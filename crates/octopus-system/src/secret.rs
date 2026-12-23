//! A password in memory.

use zeroize::Zeroizing;

/// It is wiped when it goes away and never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(text: String) -> Self {
        Self(Zeroizing::new(text))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::Cmd;

    #[test]
    fn secrets_are_not_printed() {
        let secret = Secret::new("hunter2".into());
        let cmd = Cmd::new("chpasswd", &[]).secret(&["ana:", secret.expose(), "\n"]);
        let bytes = format!("{:?}", b"hunter2");
        let text = format!("{secret:?} {cmd:?} {cmd}");
        assert!(!text.contains("hunter2") && !text.contains(bytes.trim_matches(['[', ']'])));
        assert_eq!(cmd.stdin_text(), "ana:hunter2\n");
    }
}
