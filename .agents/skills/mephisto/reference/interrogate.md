# Interrogate at the merge gate

Source: pstack [interrogate](https://github.com/cursor/plugins/blob/bf0c7cd80abdbf7fe47b634978a7d1b4071f71a7/pstack/skills/interrogate/SKILL.md), with [arena](https://github.com/cursor/plugins/blob/bf0c7cd80abdbf7fe47b634978a7d1b4071f71a7/pstack/skills/arena/SKILL.md) phases A.3, A.4, B and F inlined for this harness. Mephisto owns this second opinion, not the PR author.

Adversaries try to break a change or a design. A finding survives only when a run proves it.
Report the findings. Do not apply fixes.

## Frame and fan out

1. Scope the review to the PR diff from its merge base at the exact candidate SHA. Restate the
   intent in your own words from the issue, commits and PR description. Resolve unclear intent
   before starting.
2. Start two independent Pi CLI reviewers from your shell, not Claude Code's native subagent
   tool. Give each its own detached worktree at that SHA and proof directory.
   Use the shared router; never start a router of your own or copy tokens.
   Use `gpt-6.1-sol` / `high` and `gpt-5.6-luna` / `xhigh`. Report their same-family
   limitation or any dropout. Never change the author's worktree.
3. Write each absolute brief file with the scope, intent, worktree and upstream brief below.
   Forbid commits, pushes, remote mutations and candidate fixes; allow only local repros.
   Launch this command once per reviewer from its worktree, with its model/thinking pair and
   absolute brief/log paths. Background both shell jobs and wait for both exit statuses:

```sh
pi --provider helix-router --model "$model" --thinking "$thinking" \
  --no-session --no-extensions --no-mcp --tools read,bash -p "@$brief" > "$log" 2>&1
```


> Break this change. Prove each finding with a run against the real code, such as a failing test, a repro script, or command output that shows the wrong behavior. For a design or plan, run a prototype or probe the current tree. Keep repros in your own worktree. Report each finding with a title, the exact command, the output it printed, and the output the intent requires. Leave out anything you did not run. That covers style, naming, structure, and risks that need a future change to matter. No findings is a valid result.

## Verify and report

Rerun each finding's command at the candidate SHA. Keep a finding when the output shows the
failure and the failure breaks the intent. Drop the rest. Merge findings that share a root cause.
Keep every verified finding, not one adversary's list. Do not cross-judge, pick or graft fixes.

Post the intent, reviewed SHA, verified findings with commands, actual and expected output,
and the adversaries that found them. Say "no verified findings" when none survive. Report each
reviewer's dropped count and reasons. An unavailable review is not a clean verdict: keep the
merge gate pending. Send verified failures to the PR owner. Archive proof in `.mephisto-proof/`,
then remove only your review worktrees and stop your review processes. Recheck the PR head;
rerun the review if it changed.

Harness adaptations: inline goal restatement and the required arena phases; replace Cursor
Task/model defaults with explicit non-Claude Pi CLI processes; pin scope to the PR head; retain
read-only candidate ownership and local uncommitted proof. Workers do not run this step;
reviewers never call Claude through CLI or API.
