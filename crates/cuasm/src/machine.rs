//! The machines `.machine` names and the CPU each needs. A machine with two CPUs (the PC-1600's Z80 and LH5803) has
//! a row per CPU. cuasm only checks that the two go together: `.machine` is metadata for tools such as sde, which
//! choose the form the machine loads by it.

pub struct Machine {
    pub name: &'static str,
    /// The `.cpu` the row is for.
    pub cpu: &'static str,
}

const MACHINES: &[Machine] = &[
    Machine { name: "pc1403", cpu: "sc61860" },
    Machine { name: "pc1500", cpu: "lh5801" },
    // The PC-1600's PC-1500 side.
    Machine { name: "pc1600", cpu: "lh5803" },
    Machine { name: "pc1600", cpu: "z80" },
    Machine { name: "pc1600", cpu: "z80u" },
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
