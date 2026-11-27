# Herdr commands for the Mephisto seat

Workers run directly in either the Herdr Mac app (`~/.local/bin/herdr-core`, called `hc`
below) or the `herdr` terminal server. Workers report through `REPORT.md` files, not your pane.
Each worker gets a visible tab in the lead's app space or terminal-server workspace.

## Host selection

Select once at mission start, before creating the mission file:

- Only `HC_TERMINAL_SOCKET` set: use `"host": "app"`. Read your own terminal with
  `hc get "$HC_TERMINAL_ID" --json` and copy `labels["herdr.space"]` into `space`.
- Only `HERDR_WORKSPACE_ID` set: use `"host": "terminal"` and record that ID as `workspace`.
  Name the workspace with `herdr workspace rename "$HERDR_WORKSPACE_ID" "Mephisto · <mission>"`.
- Both or neither set: ask the human once which host to use and which lead terminal owns it.
  Read that terminal's space or workspace instead of choosing the first one in a list.

Scripts use the recorded host, not their caller's environment. App launches use Core directly,
with `--no-parent --outlive-parent --no-notify` and the lead's `herdr.space` label. They never
start a nested terminal-server TUI. App names follow Core's limit: 1-32 lowercase letters,
digits, hyphens or underscores.

## Preflight and dispatch

Run from a repository worktree. Create one mission JSON file outside tracked source. Pass it
with `--mission /absolute/path/mission.json` on every dispatch. Keep the same file through the
mission. Required fields: `host` (`app` or `terminal`), `space` (app) or `workspace` (terminal),
`rules` (absolute worker-rules path), `provider`, `thinking`, and `context`
(standing instructions and port ownership). Include only the selected host's scope field.
Optional `base` names the mission's default local or origin branch or a full commit SHA.
An explicit dispatch `--base` overrides it.
Use an absolute rules path so workers on branches without this skill can still read it.
Pass the same mission file to the watch; it reads the host and scope from that file.
The scripts use Bun and the repository's Effect dependency. They also need `git`, `jq` (for the gate),
`wt`, `gh` 2.99 or newer, Pi, the selected host's CLI and existing logins. Run `gh --version` on
the host before dispatch. Upgrade older versions so local workers can attach screenshots to PRs.
Run `bun install --frozen-lockfile` in the lead checkout before using the scripts. Use `--help`
for arguments, branch spellings and exit codes. Lifecycle scripts emit JSON; tool progress goes to
stderr. `--dry-run` checks inputs and previews the operation without changing worker resources.
The base check may fetch missing Git objects without updating local or tracking refs.
For SSH aliases that depend on `core.sshCommand` or `GIT_SSH_COMMAND`, use the canonical GitHub HTTPS URL as `origin`.
App dispatch checks for Pi and Node in a temporary Core terminal even on `--dry-run`; if it cannot find them, run `~/.local/bin/herdr-core server restart --fresh` from a terminal outside Herdr.
Child commands use the saved `gh` login. The scripts remove GitHub token overrides loaded by
Bun from `.env`, including overrides inherited by Git's credential helper.

```bash
docker info >/dev/null 2>&1 && echo "docker ok" || open -a Docker
.agents/skills/mephisto/scripts/dispatch --mission /absolute/path/mission.json --dry-run <issue> <name> "Parallel: none."
.agents/skills/mephisto/scripts/dispatch --mission /absolute/path/mission.json <issue> <name> "Parallel: #<m> (<files it owns>)."
```

`--agent claude --approval <comment-url>` starts Claude Code (`claude --dangerously-skip-permissions`,
its own default model) instead of Pi. The URL links the human's written approval for that issue;
dispatch refuses without it and quotes it in the brief. App preflight checks `claude` on Core's PATH.
Watch and close handle it like a Pi worker; restart supports Pi workers only.

Choose provider and thinking in the mission file. Optional `model` overrides the Sol 6.2 default; dispatch `--model gpt-6.2-astra` selects Astra for a strategic issue. Probe the chosen provider before
dispatch. Router missions use `helix-router`; direct Codex missions use `openai-codex` and can hit
`refresh_token_reused` with several seats. Dispatch uses the explicit selection without fallback.

Dispatch creates the worktree through `wt` and its normal hooks, adds Pi trust, opens a labelled
tab, starts Pi, and sends one brief. Terminal-server tabs open without focus. App workers use
Core's background launch and get a pinned Pi session file under the common Git directory.
The brief names the issue, resolved worktree,
branch, absolute worker rules, latest issue comment URL from `gh`, mission context, owned
Compose/ports guidance, proof directory and the extra line. Issues without
comments use their issue URL. Use the extra line for parallel ownership and task-specific context.
When workers share config ownership, name its owner there. For explicitly chosen stacking,
fetch the pushed parent and add `--base <parent-sha>` to dispatch. The script resolves the base
once, records its SHA, and verifies that the new worktree contains it before starting Pi.
Without `--base`, dispatch uses `mission.base`. When neither is set, dispatch uses Worktrunk's
default branch. Dispatch stops if the lead's skill differs from `origin/main` or the named
base is behind origin. Fetch and update the selected ref before retrying. For deliberate reuse
of a merged branch, follow [mission options](mission-options.md#reuse-a-merged-base-deliberately).

The scripts record owned resources under the common Git directory's `mephisto/` folder. A failed
dispatch names the failed step and keeps this record for cleanup. Success requires Pi readiness
and new activity after the brief submission. When the prompt command fails, dispatch waits once
more for `working` or a completed turn without resending the brief. Herdr's five-second prompt
window can expire before Pi reports activity. A failed start or prompt command can still
leave Pi running or the brief submitted. Inspect the worker before sending more input. If the
brief is visible in the editor, submit it with Enter rather than pasting it again. Run
`close <name>` before retrying dispatch. Existing names
and branches are rejected rather than adopted. Atomic lock directories reject concurrent lifecycle
or trust writes. If a process crashes, inspect the lock's `owner.json`, confirm that process has
stopped, and remove only that abandoned lock directory before retrying.

## Gate

Run the proof check with the full SHA from the worker's report. Read the issue and PR proof first.
For each required hosted Actions receipt, pass its run ID from the `/actions/runs/<id>` link.

```bash
.agents/skills/mephisto/scripts/check-proof [--repo <owner/name>] <pr-number> <reported-head-sha> [hosted-run-id ...]
```

Use `--repo` for PRs outside the current checkout, such as spark-front. `review` carries the Dolly
review at the head: `status`, `heading`, `architecture` (the verdict word, such as Contained, Reducing,
Accumulating or Unbounded, or null) and `findings` (`path:line` plus the first sentence of each inline comment, with `findings_truncated` past 100). Without a
review at the head, `review.previous` names the latest earlier one.

- **Stale:** `head_matches: false` means the report is stale. A review on an earlier commit appears
  only as `review.previous` when no current review exists. An earlier Actions run is `missing` for
  the current head. Do not substitute old evidence.
- **Pending only:** If the only gap is an existing Actions run, use `gh run watch <id> --exit-status`
  in a background monitor. Run `check-proof` again when it finishes. Do not prompt the worker,
  request a new review, or rerun CI just to wait. For required checks outside Actions, watch the
  reported check link. Keep the report watch, idle alarm and hourly fallback in place.
- **Failed or missing:** Use the named review, check or proof gap for follow-up. A missing required
  hosted link is missing evidence even if `hosted_runs` is empty. A lookup error or truncated list
  is incomplete evidence; inspect GitHub before acting. Topic branches without required checks
  may show an empty `required_checks` list.
- **Completed:** `SUCCESS`, `NEUTRAL` and `SKIPPED` pass required checks. Inspect each hosted run
  and any other issue-specific receipts for the right journey and actual execution. Mephisto still
  judges proof adequacy and yellow reviews. Exit `0` means the command printed a receipt, not that
  the PR may merge.

`tracked_proof` lists added, changed or renamed `.mephisto-proof` paths at any depth. Deletions
are allowed. A nonempty list blocks the merge.

## Listen

Workers write `REPORT.md` in their worktree root (git-excluded). Start one persistent process
and keep its JSON-line output connected to the lead's notification channel:

```bash
.agents/skills/mephisto/scripts/watch --mission /absolute/path/mission.json --json
```

The watch intersects Herdr's active agents with this repository's dispatch records and the
mission file's host and scope. App crew discovery uses a space-filtered `hc ls` snapshot to
match the exact terminal address, name and launch directory. Restart and close also verify the
current `hc get` record and its space label. Closed workers disappear on the next
poll. It saves delivered lines under
`<common-git-dir>/mephisto/watches/<host>-<scope>-<sha256-of-canonical-mission-path>.json`.
Keep the mission file at the same path across restarts;
it never seeds unread reports as seen. Output is written before the seen record, so a crash
between those operations can repeat a report. Delivered-line identity uses the worker name,
worktree path and exact report line, so replacing a terminal during either restart mode does not
replay delivered reports. Read-only `--dry-run` prints the path and crew.
A second watcher for the same mission fails its lock. Both hosts report Pi's `idle`, `working`,
`done`, `blocked` and `error` states. Core exposes them in `get.status.state` and `ls.status`;
the watch uses those reports, not screen-text guesses or a timeout substitute. A worker in
`idle` or `done` for five minutes without a new report produces one idle alarm per idle episode.
Unknown, blocked or working states do not count as idle. A worker whose latest signal is
`WAITING`, or whose record is parked, raises no idle alarm: `scripts/park <name>` parks it and
`scripts/park <name> --off` unparks it. An idle alarm therefore means a real stall. A recorded worker whose agent is gone
from the host produces one `missing` event; the watch skips this check while a lifecycle lock
exists. Leave progress lines and worker panes unread until an alarm or fallback wake warrants inspection. Stop the watcher at mission end.
When the session's monitor tool caps at 30 minutes, keep one recurring schedule that re-arms the watch.

Use the selected host's column for fallback inspection and follow-up. Core's timeouts are in
seconds; terminal-server timeouts are in milliseconds. `hc send` pastes and submits once.
After an uncertain send, inspect the terminal before sending more input.

| Action | Mac app (`hc`) | Terminal server (`herdr`) |
| --- | --- | --- |
| Start | Scripts use `hc run --bg --name <name> --cwd <worktree> --no-parent --outlive-parent --no-notify --label herdr.space=<space> pi …` | Scripts create a tab, then `herdr agent start` |
| List/status | `hc ls --json`; `hc get <name> --json` | `herdr agent list`; `herdr agent get <name>` |
| Read stalled worker | `hc read <name> --lines 40 --json` | `herdr agent read <name> --lines 40` |
| Brief/follow-up | `hc send <name> "<one line with a link>"` | `herdr agent prompt <name> "<one line with a link>"` |
| Keypress | `hc keys <name> enter` | `herdr agent send-keys <name> enter` |
| Interrupt | `hc interrupt <name>` | `herdr agent send-keys <name> ctrl-c` |
| Wait for idle/done | `hc wait <name> --timeout 30 --json` | `herdr agent wait <name> --until idle --until done --timeout 30000` |
| Close | Scripts use `hc kill <address>` then `hc rm <address>` | Scripts close the recorded tab |

If a pane shows a paused prompt waiting for a keypress, send exactly that key and nothing else.

### Staging brain checks

When you need Mephisto to drive staging, append `#<n> WAITING mcp: <exact request> <time>` to
`REPORT.md`. Include the expected result in the request. The watch suppresses the idle alarm;
Mephisto reads these lines on fallback wakes. Mephisto drives staging through the `helix-brain`
MCP. On every `start`, pass a short `title` with the issue number and purpose, such as
`#5575 Recon News-App`. Mephisto posts the revision and result on the issue and sends the
worker the reply link. Resume from that reply.

## Follow up and close

```bash
# Send follow-ups and interrupt/wait with the selected host's commands above.
.agents/skills/mephisto/scripts/restart <name> --dry-run
.agents/skills/mephisto/scripts/restart <name>              # resume the recorded session
.agents/skills/mephisto/scripts/restart <name> --fresh "PR: <url>. Last follow-up: <link or line>."
.agents/skills/mephisto/scripts/close --dry-run <name>
.agents/skills/mephisto/scripts/close <name>                # after merge or authorized abandon
```

### Uncommitted proof

Before proof collection, add `/.mephisto-proof/` to the common Git directory's `info/exclude`
(local only). Name `<worker-worktree>/.mephisto-proof/` in each worker brief as the collection
folder for pictures, videos and other artifacts. Copy any proof produced elsewhere into that
folder before close. Never stage or commit proofs or artifacts. Use regular files; close
removes symlinks without following their targets.

Close copies that folder into `<common-git-dir>/mephisto/proof/<worker>-<unique>/` before
worktree removal and prints the archive path. All workers share this local proof root outside
the worktrees. Dry-run reports source and root without copying. Copy failure keeps the original
worktree. Retries create a new archive rather than overwrite earlier receipts. Keep the printed
path on the tracker; close does not publish evidence or stage files.

Close runs from a different worktree. It refuses uncommitted files, a detached HEAD and unowned
workers. It switches a clean recorded worktree on another branch back to the recorded branch.
It closes only the recorded tab, stops same-user processes whose current directory is inside the owned
worktree, removes proof symlinks, removes the worktree in the foreground, deletes the local and origin
branch, and drops that path's trust entry. It keeps the record on failure so the same close
command can finish partial cleanup. A completed close removes its record; a second close refuses
without touching anything. The merge command leaves branch deletion to close.

A worker past roughly 80 percent context, or compacted twice on one issue, is restarted fresh on
the same issue with the same brief plus the PR link and last follow-up. Restart reads the recorded
mission file again for provider, model and thinking. It retains the
name, scope and worktree. Terminal-server restart keeps the tab and pane. App restart removes
only its recorded Core terminal and launches a new one with the same name and space label.
It resends the original dispatch brief plus the supplied extra line; the extra line does not
replace the stored brief. Without `--fresh`, terminal restart opens the exact session reported
by Herdr. App restart opens the session file pinned at dispatch; Core does not report a Pi
session path. Keep app workers on that session rather than switching with Pi's `/new` or
`/resume`. Use `restart --fresh` to pin a new file. Neither host chooses the latest file by date.

Restart refuses active or blocked workers and records without a saved mission and brief. It
never reconstructs missing dispatch data. After a failed restart, inspect the retained pane before
retrying: a failed command may already have started Pi or submitted the brief.
