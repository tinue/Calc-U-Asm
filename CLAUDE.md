# Calc-U-Asm: working rules for Claude

## Working through a milestone

PLAN.md says *what* gets built (milestones, decisions); the git-ignored HANDOVER.md says *where things stand*; this
file says *how* the work is run. Multi-step work (a PLAN.md milestone) fills one session's context quickly, so the
session that runs a milestone orchestrates and delegates:

1. **One subagent per step**, run one after another (steps depend on each other; parallel only for truly
   independent work, e.g. ROM-Dev's switch beside M5). Its brief: HANDOVER.md, the step's PLAN.md section, the repo
   paths it touches, the step's gate (a test, a gate script or a byte comparison; a step without one gets one in the
   brief), and these limits:
   - commit on the current branch; never push, tag or release;
   - decide nothing PLAN.md leaves open: stop and report the question instead of guessing;
   - no SDK `run_tests.sh` (it opens ~14 emulator windows) unless the user asked for it.
2. **Review the work, not the report:** read the step's `git diff`, re-run its gate here, fix or send back. Then
   update HANDOVER.md (and PLAN.md's progress notes) before the next step.
3. **When the user is away, keep going:** answer what PLAN.md, the code or a sensible default settles; only a real
   decision for the user stops the run. Then park it in HANDOVER.md, go on with whatever does not depend on it, and
   ask at the end.
4. **At the end of the milestone, a subagent simplifies** (`simplified..HEAD`, the global rule: commit, move the
   local tag). Review it as in 2.
5. **This session releases** (ReleaseIt `release`, the global rule), then re-pins the consumers (SDK, sharpdx,
   Calc-U) as PLAN.md's release chain says.
6. **One milestone per session.** After its release, HANDOVER.md is rewritten and a new session starts from it.
