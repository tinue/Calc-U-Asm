//! The machines `.machine` names, the CPUs each runs, and the memory modules its slots take (`.mem`, `.mem1`,
//! `.mem2`). Each name is one model, not a family. cuasm only checks that the names exist and go together: they
//! are metadata for the tools that load the program (sde, the emulators, the debugger), which decide what to do
//! with them.
//!
//! The module names repeat those of the emulators' module catalogues (Calc-U-1600's `cards/*.module.yaml`, their
//! `compatible-hosts`), written without the dash and in lower case (`ce161` for the CE-161): a copy, kept by hand.
//! The RAM cards go by their size alone, as in Calc-U-1600 (`card8k` is its `RAM card 8 KB`): Sharp made several
//! cards of one size that differ only in their form.

pub struct Machine {
    pub name: &'static str,
    /// The `.cpu` names it runs.
    pub cpus: &'static [&'static str],
    /// The module directives its slots answer to (`.mem`, or `.mem1` and `.mem2`), each with the modules it takes.
    pub slots: &'static [(Slot, &'static [&'static str])],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// `.mem`: the PC-1500's and PC-1500A's one memory slot.
    Mem,
    /// `.mem1`, `.mem2`: slot 1 (or the only RAM card slot) and slot 2; `MACHINES` says which machine has them.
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

    /// The modules that fit the slot in any machine, each once.
    pub fn modules(self) -> Vec<&'static str> {
        let mut all = Vec::new();
        for m in MACHINES.iter().flat_map(|m| m.modules(self)) {
            if !all.contains(m) {
                all.push(*m);
            }
        }
        all
    }
}

impl Machine {
    /// The modules `slot` takes in this machine; none when it has no such slot.
    pub fn modules(&self, slot: Slot) -> &'static [&'static str] {
        self.slots.iter().find(|(s, _)| *s == slot).map_or(&[], |(_, modules)| modules)
    }
}

const SC61860: &[&str] = &["sc61860"];
const PC1500_SLOT: &[(Slot, &[&str])] = &[(Slot::Mem, &["ce151", "ce155", "ce161", "ce1638", "ce163f"])];
const PC1600_SLOTS: &[(Slot, &[&str])] = &[
    (Slot::Mem1, &["ce151", "ce155", "ce161", "ce1638", "ce163f", "ce1600m"]),
    // cus256: the "256K custom" module, of no particular make.
    (Slot::Mem2, &["ce161", "ce1638", "ce163f", "ce1600m", "ce1601m", "superramr4", "cus256"]),
];
/// The RAM cards the PC-1350's one slot takes.
const PC1350_SLOT: &[(Slot, &[&str])] = &[(Slot::Mem1, &["card8k", "card16k"])];
/// The RAM cards of the PC-1360 (either slot) and of the PC-1460 (its one).
const RAM_CARDS: &[&str] = &["card2k", "card4k", "card8k", "card16k", "card32k"];
const PC1360_SLOTS: &[(Slot, &[&str])] = &[(Slot::Mem1, RAM_CARDS), (Slot::Mem2, RAM_CARDS)];
const PC1460_SLOT: &[(Slot, &[&str])] = &[(Slot::Mem1, RAM_CARDS)];
/// The RAM cards of the PC-1475 (either slot): those of the PC-1360, and 64 KB.
const PC1475_CARDS: &[&str] = &["card2k", "card4k", "card8k", "card16k", "card32k", "card64k"];
const PC1475_SLOTS: &[(Slot, &[&str])] = &[(Slot::Mem1, PC1475_CARDS), (Slot::Mem2, PC1475_CARDS)];

const MACHINES: &[Machine] = &[
    Machine { name: "pc1260", cpus: SC61860, slots: &[] },
    Machine { name: "pc1261", cpus: SC61860, slots: &[] },
    Machine { name: "pc1262", cpus: SC61860, slots: &[] },
    Machine { name: "pc1350", cpus: SC61860, slots: PC1350_SLOT },
    Machine { name: "pc1360", cpus: SC61860, slots: PC1360_SLOTS },
    Machine { name: "pc1401", cpus: SC61860, slots: &[] },
    Machine { name: "pc1402", cpus: SC61860, slots: &[] },
    Machine { name: "pc1403", cpus: SC61860, slots: &[] },
    Machine { name: "pc1403h", cpus: SC61860, slots: &[] },
    Machine { name: "pc1421", cpus: SC61860, slots: &[] },
    Machine { name: "pc1460", cpus: SC61860, slots: PC1460_SLOT },
    Machine { name: "pc1475", cpus: SC61860, slots: PC1475_SLOTS },
    Machine { name: "pc1500", cpus: &["lh5801"], slots: PC1500_SLOT },
    Machine { name: "pc1500a", cpus: &["lh5801"], slots: PC1500_SLOT },
    // lh5801 and lh5803: the PC-1600's PC-1500 side; lh5803 says the program needs the PC-1600.
    Machine { name: "pc1600", cpus: &["lh5801", "lh5803", "z80", "z80u"], slots: PC1600_SLOTS },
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

/// Why `module` fits `slot` in no machine, or None when it fits in one.
pub fn check_module(slot: Slot, module: &str) -> Option<String> {
    if slot.modules().contains(&module) {
        return None;
    }
    Some(format!("unknown module `{module}` for `.{}`; known: {}", slot.name(), slot.modules().join(", ")))
}

/// Why `module` fits `slot` in none of `machines`, or None when it fits in one (or is unknown: reported apart).
/// The caller has checked that one of them has the slot.
pub(crate) fn check_fit<'m>(slot: Slot, module: &str, machines: impl Iterator<Item = &'m str>) -> Option<String> {
    let hosts: Vec<&Machine> = machines.filter_map(find).filter(|m| !m.modules(slot).is_empty()).collect();
    if hosts.iter().any(|m| m.modules(slot).contains(&module)) || check_module(slot, module).is_some() {
        return None;
    }
    let takes: Vec<String> = hosts.iter().map(|m| format!("{} takes {}", m.name, m.modules(slot).join(", "))).collect();
    Some(format!("module `{module}` does not fit `.{}`: {}", slot.name(), takes.join("; ")))
}

/// The names of a `--machine` or `--mem` list (`pc1500, pc1500a`), lower case; `none` names nothing (no module).
pub fn parse_names(list: &str) -> Vec<String> {
    list.split(',').map(|n| n.trim().to_ascii_lowercase()).filter(|n| !n.is_empty() && n != "none").collect()
}

/// The machines that have `slot`.
pub(crate) fn with_slot(slot: Slot) -> Vec<&'static str> {
    MACHINES.iter().filter(|m| !m.modules(slot).is_empty()).map(|m| m.name).collect()
}
