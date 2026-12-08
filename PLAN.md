# Plan: Cleanup (cuasm, Calc-U-SDK, sharpdx 0.9.0)

cuasm is the one assembler and disassembler for the Calc-U machines (SC61860, LH5801/LH5803, Z80). Nothing adds
features to cuasm, sharpdx or the SDK in this cycle: it removes what the switch to cuasm left behind, so that every
repository describes and contains only what is there now. Version 0.9.0 for cuasm, the SDK and sharpdx
(`dev-0.9.0`).

## Goal

1. **No old toolchain.** sc61, sdaslh5801/sdld/makebin, zasm, z80asm, z80dasm and sdcc are used, built, installed,
   tested against and documented nowhere. The converters (`cuasm convert --from sc61|sdas|tasm|zasm`) stay; so do
   the frozen answers of the gates that once ran the old tools.
2. **No history in the trees.** Comments, docs, CLAUDE.md and AGENTS.md describe the current state only: no "was X,
   now Y", no "decided on …", no milestone names, no superseded behaviour. Git holds the history; CHANGELOGs keep
   theirs and get an entry for this change.
3. **No dead tools or scaffolding.** Scripts without a current caller or purpose, files that only served the
   development of cuasm (status and plan files whose items are done), and workarounds for problems that no longer
   exist (old-assembler quirks, compatibility shims, allow-lists for old oracles, tests that only guard an old tool)
   are removed.
4. **Agent material current.** Memories (`~/.claude/projects/*/memory/`), `.claude/` folders, the `sharp` skill and
   the CLAUDE.md/AGENTS.md files say nothing that is no longer true.
5. **Ready for manual testing.** Prereleases of cuasm, the SDK and the three Calc-U products, a manual-test list,
   and a TODO file each in cuasm and the SDK.

## Decisions (user, 2026-12-08)

- Deleted from `~/Development/1-ProjectList` and from disk: `3rdparty/sharp/zasm`, `3rdparty/sharp/sdcc-pc1500`.
- Homebrew `sdcc`, `z80asm`, `z80dasm` leave the Ansible list (`homelab/ansible/home-setup`,
  `group_vars/mac_physical_hosts/vars.yml`); the user's Ansible run uninstalls them.
- Built old binaries go: the SDK's `toolchain/bin/{zasm,sdaslh5801,sdld,makebin}`, PC-1403-ROM-Dev's `sc61`.
- cuasm, the SDK and sharpdx: `release --next --version 0.9.0` (done).
- Prereleases: cuasm, the SDK, Calc-U-1403, Calc-U-1600, Calc-U-59 (no iOS TestFlight). The final releases wait
  for the user's manual tests.
- Committed: `TODO.md` here (new), the SDK's `TODO.md` (rewritten), the SDK's `MANUAL-TESTS.md`; the SDK's
  `PLAN.md` is removed.
- **Every assembly source and listing in every repository is cuasm syntax** (user, 2026-12-08), examples, docs'
  code blocks and the published ROM disassemblies (PC-1403-ROM, PC-1500-ROM, PC-1600-ROM) included. Only
  externally sourced material keeps its dialect: the `*-Material` repositories and PC-1600-ROM-Dev's `upstream/`.
  Calc-U's ROM-source reader then reads cuasm sources only.
- Breaking for SDK projects written for the old assemblers: a clear CHANGELOG entry that names `cuasm convert`.

## Steps

Run as CLAUDE.md says: one subagent per step, reviewed by its diff and its gate re-run. Each repository step covers
all of goals 1–3 in that repository and reports what it removed and why, and what it kept that looked like a
candidate.

**The gate of every repository step:** the repository's own checks, with no old tool on PATH; and
`git grep -i -E 'zasm|sdas|sdld|makebin|sc61|z80dasm|z80asm|sdcc'` showing only converters, frozen data,
CHANGELOGs and mentions the report justifies.

| # | Step | Gate |
|---|---|---|
| 1 | **cuasm:** `oracle/` runners that call an old tool; `release.yaml`; README, `docs/`, CLAUDE.md, code comments | `cargo test`, clippy (also `--no-default-features`), `cargo fmt --check`, the frozen gates, `tools/build-wasm.sh` + `node oracle/m1c_wasm.js` |
| 2 | **PC-1403-ROM-Dev, PC-1600-ROM-Dev:** old emitters, `build-sc61.sh` and the other oracle builds, `cuasm-gate*.py`, `disasm/build/sdas/`, unused tools; READMEs, STATUS, TODO files | generators' `--verify` with cuasm, `dbgjson.py --check`, regenerated sources and exports byte-identical with the SDK's `machines/*` |
| 3 | **Calc-U-SDK:** `install.sh` (cuasm only, no `--oracles`), `toolchain/bin`, templates, `tools/check`, the extension (`cuasm` language by extension; zasm/sdas matchers and settings go), docs, CLAUDE.md/AGENTS.md, CHANGELOG, `PLAN.md` | `./install.sh --tools-only` in a fresh clone, `tools/check` 0 failures, the extension's unit tests (never `python/run_tests.sh`) |
| 4 | **Calc-U:** the sc61 `.lst`, sdas `.rst`, zasm `.lst` readers, their fixtures and parity tests; `docs/DAP.md`, help, product docs and CHANGELOGs | build and the Frequent group (`docs/test-groups.md`) of each product, the Web build |
| 4b | **Calc-U and SDK:** the DAP `source` key goes; `symbols X.dbg.json` fixed | Frequent, DapTests, `tools/check` |
| 4c | **Published ROM repos and Ref repos:** `disasm/`, dumpers, `romsum`, guides' code blocks in cuasm syntax | each source assembles to its dump/binary |
| 4d | **Calc-U ROM-source reader** cuasm only; its fixtures cuasm | Frequent |
| 5 | **sharpdx, the `sharp` skill, Calc-U-Site** | sharpdx `cargo test`/clippy; the skill and Site read through |
| 6 | **Memories and `.claude` material** of the affected repositories; obsolete memory folders flagged for the user | read through |
| 7 | **Proof:** fresh clones of cuasm, the SDK, both ROM-Devs and Calc-U, without PC-1403-Material and without old tools on PATH, pass every gate | as listed |
| 7b | **`.entry` under `.machine pc1403`** (the one change beyond the cleanup, user 2026-12-08; sharpdx `todo.md` §10): cuasm accepts it as metadata only, never on the tape (today an error), exposed as `Assembly.entry`, in `docs/syntax.md` and the CHANGELOG. Then sde (sharpdx): a PC-1403 tape `put` takes `--run-address` into `PlayOptions.entry` only; `asm::stand_in` returns `Assembly.entry` with the path, so the "To start it, type CALL &XXXX" hint appears. sharpdx re-pins cuasm after cuasm's prerelease (step 10) | cuasm: tests incl. a golden or CLI case, the tape bytes unchanged with and without `.entry`; sharpdx: `cargo test --workspace`, a test that the hint names the address |
| 7c | **`.usage "TEXT"`** (user 2026-12-08, the second change beyond the cleanup): how to start a program, metadata only, with `{expr}` (hex) and `{expr:d}` (decimal) values and macro parameters replaced inside the braces; `Assembly.usage`, `docs/syntax.md` §5/§11, the CHANGELOG. sde shows it after a `put`, and its "Sent …" line names the load address; sharpdx re-pins cuasm after a new prerelease | cuasm: tests that the bytes are unchanged (pc1403, pc1500, pc1600), values, macros, errors; sharpdx: `cargo test --workspace` |
| 8 | **Project list and disk:** 1-ProjectList, the two clones deleted, Ansible list, old binaries | `ls`, `git diff` |
| 9 | **Simplify** each changed repository (`simplified..HEAD`) | each repository's gate |
| 10 | **Prereleases:** cuasm (+ `tools/sha1-mirror.sh`), the SDK (re-pins cuasm), sharpdx only if its code changed; Calc-U `release -C products/<p>` for 1403, 1600, 59 | workflows green |
| 11 | **`MANUAL-TESTS.md`** (SDK) from the CHANGELOGs since the last releases; **`TODO.md`** here and in the SDK | read through |

## Progress

- 2026-12-08: `dev-0.9.0` started in cuasm, the SDK and sharpdx.
- 2026-12-08: step 1 (cuasm) done.
- 2026-12-08: step 2 (ROM-Devs) done.
- 2026-12-08: step 3 (SDK) done.
- 2026-12-08: step 4 (Calc-U) and 4b done on a branch.
- 2026-12-08: 4c (ROM and Ref repos), step 5 (skill; Site unchanged) and sharpdx done.
- 2026-12-08: 4d and step 6 done; Calc-U merged.
- 2026-12-08: step 7b done (cuasm and sde; the `.asm` hint test waits for the re-pin).
- 2026-12-08: step 7c done in cuasm; a prerelease, then sde.
- 2026-12-08: step 9 (simplify) done in every repo; program sources declare `.machine`.
- 2026-12-08: step 10: cuasm, sharpdx and SDK v0.9.0-pre; Calc-U re-pins libsharpdx v0.9.0-pre.
