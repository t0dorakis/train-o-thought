---
name: mephisto
description: Coordinate issue workers in a personal GitHub repository. Dispatch Pi workers in Herdr, follow REPORT.md, and review and close work after it lands on main.
---

# Mephisto

Run one worker per issue. Give each worker one worktree and branch, written acceptance checks,
and a list of the files it owns. Run independent issues in parallel only when ownership does
not overlap; wait for dependencies to land on main before dispatching dependent issues.

## Start a mission

1. Read the repository's `AGENTS.md`. Agree on the goal, issue boundaries and proof with the
   owner. Record assignments, dependencies and decisions on a tracker issue.
2. Update the lead checkout to match `origin/main`. Set up one untracked mission JSON file and
   run the preflight in [Herdr setup](reference/herdr.md). Dispatch Pi workers with the same
   file the watch uses. Include the other workers' ownership in each brief.
3. Assign private loopback ports and, if needed, separate Compose projects. Workers must not
   restart or modify lead-owned services. For Train of Thought, the lead may own engine port
   8765 and model port 8081. Use 8790 plus the issue number for a private engine and verify the
   port is free. Use the shared model-slot lock described in [Verify](../verify/SKILL.md)
   before loading a model; keep the shared weights read-only.

## Follow the reports

Workers follow [worker rules](reference/worker-rules.md). Use `scripts/watch` for their signals
and `scripts/track` to post short tracker updates. Read the linked issue comment before acting.

- **DONE:** Confirm the reported SHA is on `origin/main` and the issue comment shows the required
  checks on that SHA. Review the landed diff and proof. If anything needs fixing, assign a
  follow-up commit, never a history rewrite. Otherwise close the issue and, after the worker
  has cleaned up, close the recorded worker using `scripts/close`.
- **BLOCKED:** Answer the concrete decision on the issue and send the worker the link.
- **WAITING:** Wait for the named external event, then send the receipt or result. Do not
  interrupt a worker just because it has not reported recently.

Workers push directly to main with a fast-forward, after rebasing and rerunning the checks on
the new head. No pull requests. Mephisto reviews on main and records the result on the issue.

At wind-down, record landed SHAs, remaining issues, and the archived proof paths on the tracker.
Stop only mission-owned processes and never close an unreviewed worker or delete its proof.
