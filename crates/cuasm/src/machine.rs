//! The machines `.machine` names (PLAN §6.1): the CPU each needs, the milestone that brings it, and its loadable
//! file. Adding a machine is one row here (and its builder in `loadable.rs`).

#[cfg(feature = "loadable")]
use crate::{Loadable, Output};

/// Builds the loadable file of an output with the header name asked for.
#[cfg(feature = "loadable")]
pub(crate) type Build = fn(&Output, &str) -> Result<Loadable, String>;

pub struct Machine {
    pub name: &'static str,
    /// The `.cpu` the machine needs.
    pub cpu: &'static str,
    /// The milestone that brings it; None when this build has it.
    pub milestone: Option<&'static str>,
    /// The loadable file's extension, without the dot.
    pub extension: &'static str,
    #[cfg(feature = "loadable")]
    pub(crate) build: Option<Build>,
}

const MACHINES: &[Machine] = &[
    Machine {
        name: "pc1403",
        cpu: "sc61860",
        milestone: None,
        extension: "tap",
        #[cfg(feature = "loadable")]
        build: Some(crate::loadable::pc1403_tape),
    },
    Machine {
        name: "pc1500",
        cpu: "lh5801",
        milestone: Some("M2"),
        extension: "ce158.bin",
        #[cfg(feature = "loadable")]
        build: None,
    },
    Machine {
        name: "pc1600",
        cpu: "z80",
        milestone: Some("M3"),
        extension: "pc1600.bin",
        #[cfg(feature = "loadable")]
        build: None,
    },
];

/// A machine by its `.machine` name, available or planned.
pub fn by_name(name: &str) -> Option<&'static Machine> {
    MACHINES.iter().find(|m| m.name == name)
}

/// The machines this build has.
pub fn available() -> impl Iterator<Item = &'static Machine> {
    MACHINES.iter().filter(|m| m.milestone.is_none())
}
