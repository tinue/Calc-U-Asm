//! The machines `.machine` names: the CPU each needs and its loadable file. A machine with two CPUs (the PC-1600's
//! Z80 and LH5803) has a row per CPU. Adding a machine is one row here (and its builder in `loadable.rs`).

#[cfg(feature = "loadable")]
use crate::{Loadable, Output, loadable::Run};

/// Builds the loadable file of an output with the header name asked for and the run address (`.entry`), if any.
#[cfg(feature = "loadable")]
pub(crate) type Build = fn(&Output, &str, Option<Run>) -> Result<Loadable, String>;

pub struct Machine {
    pub name: &'static str,
    /// The `.cpu` the row is for.
    pub cpu: &'static str,
    /// The loadable file's extension, without the dot.
    pub extension: &'static str,
    /// Whether the loadable file has a run address (`.entry`); a PC-1403 tape has none, `.entry` is then metadata
    /// only (`Assembly::entry`).
    pub runs: bool,
    #[cfg(feature = "loadable")]
    pub(crate) build: Option<Build>,
}

const MACHINES: &[Machine] = &[
    Machine {
        name: "pc1403",
        cpu: "sc61860",
        extension: "tap",
        runs: false,
        #[cfg(feature = "loadable")]
        build: Some(crate::loadable::pc1403_tape),
    },
    Machine {
        name: "pc1500",
        cpu: "lh5801",
        extension: "ce158.bin",
        runs: true,
        #[cfg(feature = "loadable")]
        build: Some(crate::loadable::ce158),
    },
    // The PC-1600's PC-1500 side loads through the CE-158, so it gets the CE-158 file.
    Machine {
        name: "pc1600",
        cpu: "lh5803",
        extension: "ce158.bin",
        runs: true,
        #[cfg(feature = "loadable")]
        build: Some(crate::loadable::ce158),
    },
    Machine {
        name: "pc1600",
        cpu: "z80",
        extension: "pc1600.bin",
        runs: true,
        #[cfg(feature = "loadable")]
        build: Some(crate::loadable::pc1600),
    },
    Machine {
        name: "pc1600",
        cpu: "z80u",
        extension: "pc1600.bin",
        runs: true,
        #[cfg(feature = "loadable")]
        build: Some(crate::loadable::pc1600),
    },
];

/// The rows of a machine by its `.machine` name (empty when unknown).
pub fn rows(name: &str) -> impl Iterator<Item = &'static Machine> {
    MACHINES.iter().filter(move |m| m.name == name)
}

/// The row of a machine with a CPU.
pub fn find(name: &str, cpu: &str) -> Option<&'static Machine> {
    rows(name).find(|m| m.cpu == cpu)
}

/// Every row.
pub fn available() -> impl Iterator<Item = &'static Machine> {
    MACHINES.iter()
}

/// The names of the machines, each once.
pub fn available_names() -> Vec<&'static str> {
    let mut names: Vec<&str> = Vec::new();
    for m in available() {
        if !names.contains(&m.name) {
            names.push(m.name);
        }
    }
    names
}

/// Why `.machine name` does not go with `cpu`, or None when it does.
pub(crate) fn check(name: &str, cpu: Option<&str>) -> Option<String> {
    let rows: Vec<&Machine> = rows(name).collect();
    if rows.is_empty() {
        return Some(format!("unknown machine `{name}`; known: {}", available_names().join(", ")));
    }
    if rows.iter().any(|m| Some(m.cpu) == cpu) {
        return None;
    }
    let cpus: Vec<&str> = rows.iter().map(|m| m.cpu).collect();
    Some(format!("`.machine {name}` needs cpu {}", cpus.join(" or ")))
}
