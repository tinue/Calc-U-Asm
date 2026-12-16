//! The machines `.machine` names, the CPUs each runs, and the memory modules its slots take (`.mem`, `.mem1`,
//! `.mem2`). Each name is one model, not a family. cuasm only checks that the names exist and go together: they
//! are metadata for the tools that load the program (sde, the emulators, the debugger), which decide what to do
//! with them.
//!
//! The module names repeat those of the emulators' module catalogues (Calc-U-1600's `cards/*.module.yaml`, their
//! `compatible-hosts`), written without the dash and in lower case (`ce161` for the CE-161): a copy, kept by hand.

pub struct Machine {
    pub name: &'static str,
    /// The `.cpu` names it runs.
    pub cpus: &'static [&'static str],
    /// The module directives its slots answer to (`.mem`, or `.mem1` and `.mem2`).
    pub slots: &'static [Slot],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// `.mem`: the PC-1500's and PC-1500A's one memory slot.
    Mem,
    /// `.mem1`, `.mem2`: the PC-1600's two slots.
    Mem1,
    Mem2,
}

impl Slot {
    pub const ALL: [Slot; 3] = [Slot::Mem, Slot::Mem1, Slot::Mem2];

    /// The slot by its directive's name without the dot (`mem1`).
    pub fn from_name(name: &str) -> Option<Slot> {
        Slot::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The directive's name without the dot; also the function's (`mem(ce161)`).
    pub fn name(self) -> &'static str {
        match self {
            Slot::Mem => "mem",
            Slot::Mem1 => "mem1",
            Slot::Mem2 => "mem2",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// The modules that fit the slot.
    pub fn modules(self) -> &'static [&'static str] {
        match self {
            Slot::Mem => &["ce151", "ce155", "ce161", "ce1638", "ce163f"],
            Slot::Mem1 => &["ce151", "ce155", "ce161", "ce1638", "ce163f", "ce1600m"],
            // cus256: the "256K custom" module, of no particular make.
            Slot::Mem2 => &["ce161", "ce1638", "ce163f", "ce1600m", "ce1601m", "superramr4", "cus256"],
        }
    }
}

const SC61860: &[&str] = &["sc61860"];
const PC1500_SLOT: &[Slot] = &[Slot::Mem];

const MACHINES: &[Machine] = &[
    Machine { name: "pc1360", cpus: SC61860, slots: &[] },
    Machine { name: "pc1401", cpus: SC61860, slots: &[] },
    Machine { name: "pc1402", cpus: SC61860, slots: &[] },
    Machine { name: "pc1403", cpus: SC61860, slots: &[] },
    Machine { name: "pc1403h", cpus: SC61860, slots: &[] },
    Machine { name: "pc1421", cpus: SC61860, slots: &[] },
    Machine { name: "pc1500", cpus: &["lh5801"], slots: PC1500_SLOT },
    Machine { name: "pc1500a", cpus: &["lh5801"], slots: PC1500_SLOT },
    // lh5801 and lh5803: the PC-1600's PC-1500 side; lh5803 says the program needs the PC-1600.
    Machine { name: "pc1600", cpus: &["lh5801", "lh5803", "z80", "z80u"], slots: &[Slot::Mem1, Slot::Mem2] },
];

/// The machine by its `.machine` name.
pub fn find(name: &str) -> Option<&'static Machine> {
    MACHINES.iter().find(|m| m.name == name)
}

/// The names of the machines.
pub fn available_names() -> Vec<&'static str> {
    MACHINES.iter().map(|m| m.name).collect()
}

/// Why `name` is no machine, or None when it is one.
pub fn check_name(name: &str) -> Option<String> {
    match find(name) {
        Some(_) => None,
        None => Some(format!("unknown machine `{name}`; known: {}", available_names().join(", "))),
    }
}

/// Why `.machine name` does not go with `cpu`, or None when it does (or the name is unknown: reported apart).
pub(crate) fn check(name: &str, cpu: Option<&str>) -> Option<String> {
    let m = find(name)?;
    if m.cpus.iter().any(|&c| Some(c) == cpu) {
        return None;
    }
    Some(format!("`.machine {name}` needs cpu {}", m.cpus.join(" or ")))
}

/// Why `module` does not fit `slot`, or None when it does.
pub fn check_module(slot: Slot, module: &str) -> Option<String> {
    if slot.modules().contains(&module) {
        return None;
    }
    Some(format!("unknown module `{module}` for `.{}`; known: {}", slot.name(), slot.modules().join(", ")))
}

/// The names of a `--machine` or `--mem` list (`pc1500, pc1500a`), lower case; `none` names nothing (no module).
pub fn parse_names(list: &str) -> Vec<String> {
    list.split(',').map(|n| n.trim().to_ascii_lowercase()).filter(|n| !n.is_empty() && n != "none").collect()
}

/// The machines that have `slot`.
pub(crate) fn with_slot(slot: Slot) -> Vec<&'static str> {
    MACHINES.iter().filter(|m| m.slots.contains(&slot)).map(|m| m.name).collect()
}
