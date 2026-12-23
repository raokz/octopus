//! What can be installed, read from the files in `components/`.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

const SYSTEM: &str = include_str!("../../../components/system.toml");
const COMPONENTS: [(&str, &str); 2] = [
    ("mango.toml", include_str!("../../../components/mango.toml")),
    (
        "smooty.toml",
        include_str!("../../../components/smooty.toml"),
    ),
];
const FILES: [(&str, &str); 1] = [(
    "mango/config.conf",
    include_str!("../../../components/mango/config.conf"),
)];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Compositor,
    Shell,
}

/// The formats are for when some mounted partition has them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum When {
    #[default]
    Always,
    Btrfs,
    Ext4,
    Xfs,
    Exfat,
    Ntfs,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub name: String,
    #[serde(default)]
    pub when: When,
    pub packages: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileCopy {
    pub source: String,
    /// Inside the user's home.
    pub target: String,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub description: String,
    #[serde(default = "yes")]
    pub available: bool,
    pub packages: Vec<String>,
    /// The ones a shell works with.
    #[serde(default)]
    pub compositors: Vec<String>,
    #[serde(default)]
    pub user_services: Vec<String>,
    pub session_command: Option<String>,
    pub session_target: Option<String>,
    #[serde(default)]
    pub files: Vec<FileCopy>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct System {
    services: Vec<String>,
    groups: Vec<Group>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalog {
    pub groups: Vec<Group>,
    pub services: Vec<String>,
    pub components: Vec<Component>,
    files: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum CatalogError {
    #[error("{file}: {reason}")]
    Syntax { file: String, reason: String },
    #[error("there are two components called {0}")]
    Duplicate(String),
    #[error("{0} is not in the components folder")]
    MissingFile(String),
    #[error("{0} is not a path inside a home folder")]
    BadTarget(String),
    #[error("{shell} asks for {compositor}, which does not exist")]
    UnknownCompositor { shell: String, compositor: String },
    #[error("{0} does not say how to start its session")]
    NoSession(String),
}

impl Catalog {
    /// The files this program was built with.
    pub fn embedded() -> Result<Self, CatalogError> {
        Self::parse(SYSTEM, &COMPONENTS, &FILES)
    }

    pub fn parse(
        system: &str,
        components: &[(&str, &str)],
        files: &[(&str, &str)],
    ) -> Result<Self, CatalogError> {
        let system: System = read("system.toml", system)?;
        let components = components.iter().map(|(name, text)| read(name, text));
        let catalog = Self {
            groups: system.groups,
            services: system.services,
            components: components.collect::<Result<_, _>>()?,
            files: files
                .iter()
                .map(|(name, text)| ((*name).into(), (*text).into()))
                .collect(),
        };
        catalog.validate()?;
        Ok(catalog)
    }

    pub fn component(&self, id: &str) -> Option<&Component> {
        self.components.iter().find(|c| c.id == id)
    }

    /// The contents of a `FileCopy::source`.
    pub fn file(&self, source: &str) -> Option<&str> {
        let mut files = self.files.iter();
        files.find(|(name, _)| name == source).map(|(_, t)| &**t)
    }

    fn validate(&self) -> Result<(), CatalogError> {
        let mut seen = BTreeSet::new();
        for component in &self.components {
            let id = &component.id;
            if !seen.insert(id) {
                return Err(CatalogError::Duplicate(id.clone()));
            }
            for file in &component.files {
                if self.file(&file.source).is_none() {
                    return Err(CatalogError::MissingFile(file.source.clone()));
                }
                if !is_inside_home(&file.target) {
                    return Err(CatalogError::BadTarget(file.target.clone()));
                }
            }
            let is_compositor = |id: &String| {
                self.component(id)
                    .is_some_and(|c| c.kind == Kind::Compositor)
            };
            if let Some(other) = component.compositors.iter().find(|c| !is_compositor(c)) {
                return Err(CatalogError::UnknownCompositor {
                    shell: id.clone(),
                    compositor: other.clone(),
                });
            }
            if component.kind == Kind::Compositor && component.session_command.is_none() {
                return Err(CatalogError::NoSession(id.clone()));
            }
        }
        Ok(())
    }
}

fn read<T: serde::de::DeserializeOwned>(file: &str, text: &str) -> Result<T, CatalogError> {
    toml::from_str(text).map_err(|e| CatalogError::Syntax {
        file: file.into(),
        reason: e.message().into(),
    })
}

fn is_inside_home(path: &str) -> bool {
    let mut parts = path.split('/');
    parts.all(|part| !matches!(part, "" | "." | ".."))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEM: &str = "services = []\ngroups = []\n";
    const MANGO: &str = "id = 'mango'\nkind = 'compositor'\nname = 'M'\ndescription = ''\n\
                         packages = []\nsession_command = 'mango'\n";
    const SHELL: &str = "id = 'smooty'\nkind = 'shell'\nname = 'S'\ndescription = ''\n\
                         packages = []\ncompositors = ['mango']\n";

    fn parse(components: &[&str]) -> Result<Catalog, CatalogError> {
        let components: Vec<_> = components.iter().map(|text| ("x.toml", *text)).collect();
        Catalog::parse(SYSTEM, &components, &[("a.conf", "text")])
    }
    fn with_file(source: &str, target: &str) -> String {
        format!("{MANGO}[[files]]\nsource = '{source}'\ntarget = '{target}'\n")
    }

    #[test]
    fn the_shipped_files_are_valid() {
        let catalog = Catalog::embedded().unwrap();
        let mango = catalog.component("mango").unwrap();
        assert_eq!(mango.session_command.as_deref(), Some("mango"));
        assert!(mango.available);
        assert!(!catalog.component("smooty").unwrap().available);
        assert!(catalog.file("mango/config.conf").is_some());
    }
    #[test]
    fn mistakes_are_named() {
        assert!(
            parse(&[
                MANGO,
                SHELL,
                &with_file("a.conf", ".config/a").replace("mango", "b")
            ])
            .is_ok()
        );
        let misspelt = format!("{MANGO}sesion_target = 'x'\n");
        let error = parse(&[&misspelt]).unwrap_err();
        assert!(
            matches!(&error, CatalogError::Syntax { file, reason } if file == "x.toml" && reason.contains("sesion_target")),
            "{error}"
        );
        assert_eq!(
            parse(&[MANGO, MANGO]).unwrap_err(),
            CatalogError::Duplicate("mango".into())
        );
        assert_eq!(
            parse(&[&with_file("b.conf", "x")]).unwrap_err(),
            CatalogError::MissingFile("b.conf".into())
        );
        for target in ["../x", "/etc/x", "a//b", ".config/../../x", ""] {
            assert_eq!(
                parse(&[&with_file("a.conf", target)]).unwrap_err(),
                CatalogError::BadTarget(target.into())
            );
        }
        assert_eq!(
            parse(&[SHELL]).unwrap_err(),
            CatalogError::UnknownCompositor {
                shell: "smooty".into(),
                compositor: "mango".into()
            }
        );
        let silent = MANGO.replace("session_command = 'mango'\n", "");
        assert_eq!(
            parse(&[&silent]).unwrap_err(),
            CatalogError::NoSession("mango".into())
        );
    }
    /// The owner asked for a minimal system: any change here has to be asked.
    #[test]
    fn nothing_extra_gets_in() {
        let catalog = Catalog::embedded().unwrap();
        let groups = catalog.groups.iter();
        let groups = groups.map(|g| format!("{} ({:?}): {}", g.name, g.when, g.packages.join(" ")));
        let components = catalog.components.iter();
        let components = components.map(|c| format!("{}: {}", c.id, c.packages.join(" ")));
        let services = format!("services: {}", catalog.services.join(" "));
        let all: Vec<_> = groups.chain(components).chain([services]).collect();
        insta::assert_snapshot!(all.join("\n"));
    }
    #[test]
    fn every_program_in_the_mango_config_is_installed() {
        let catalog = Catalog::embedded().unwrap();
        let config = catalog.file("mango/config.conf").unwrap();
        let programs: Vec<_> = config
            .lines()
            .filter_map(|line| line.split_once(",spawn,"))
            .map(|(_, command)| command.split(' ').next().unwrap())
            .collect();
        assert_eq!(programs, ["kitty", "fuzzel"]);
        let desktop = catalog.groups.iter().find(|g| g.name == "desktop").unwrap();
        for program in programs {
            assert!(desktop.packages.iter().any(|p| p == program));
        }
        assert!(config.starts_with("# Octopus\n"));
        assert!(config.ends_with("source_optional=./smooty.conf\n"));
    }
}
