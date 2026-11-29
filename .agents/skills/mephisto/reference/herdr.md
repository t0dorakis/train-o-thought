# Herdr setup and lifecycle

Run from the lead checkout. Install Bun, Git, Worktrunk (`wt`), GitHub CLI (`gh`), Pi and
one Herdr host. Set up their logins and run `bun install --frozen-lockfile` at the repo root.
Scripts use the saved `gh` login, without GitHub token overrides from the environment.

## Mission file

Keep one untracked mission JSON file for the life of the mission. If using the Herdr terminal
server, set `host` to `terminal` and `workspace` to the lead's `HERDR_WORKSPACE_ID`. If using
Herdr's Mac app, set `host` to `app` and replace `workspace` with `space`, the `herdr.space`
label returned by `~/.local/bin/herdr-core get "$HC_TERMINAL_ID" --json`. If both hosts are
available, choose explicitly. The scripts use the recorded host and scope, not the caller's.

```json
{
  "host": "terminal",
  "workspace": "<workspace-id>",
  "rules": "<absolute-path-to-lead-checkout>/.agents/skills/mephisto/reference/worker-rules.md",
  "provider": "<configured-pi-provider>",
  "model": "<configured-pi-model>",
  "thinking": "medium",
  "base": "origin/main",
  "context": "Follow the direct-to-main worker rules. Use your assigned private port."
}
```

The rules path must exist and be absolute, so older worker branches can read it. `model` and
`base` are optional; a dispatch can override either. Use `origin/main` to avoid a stale local
`main`. Dispatch checks the lead's skill against live `origin/main`, resolves the base to a
SHA, and refuses a named base behind its origin tip. Check `dispatch --help` for details.

## Dispatch and watch

```sh
scripts=.agents/skills/mephisto/scripts
"$scripts/dispatch" --mission "$mission" --dry-run 42 i42 "Parallel: none."
"$scripts/dispatch" --mission "$mission" 42 i42 "Parallel: none."
"$scripts/watch" --mission "$mission" --json
"$scripts/track" 12 "#42 dispatched."
```

Dispatch creates a worktree, adds Pi trust, opens a Herdr tab and sends the worker one brief
with issue context, mission instructions and scope. No existing worker is adopted. Dry-run
checks preflight; it can fetch missing Git objects without updating refs. If dispatch fails,
inspect the retained worker before sending more input: the first prompt may already have
landed. Use `close` before retrying under the same name.

Use one watch per mission and scope, with the same mission file path after a restart. The
watch emits JSON lines and preserves unread signals; delivery can repeat after a crash. Check
`REPORT.md` and agent status on idle/missing events. `scripts/park <name>` suppresses idle
alarms without stopping reports; `scripts/park <name> --off` resumes them.

| Action | Mac app (`herdr-core`) | Terminal server (`herdr`) |
| --- | --- | --- |
| Status | `herdr-core get <name> --json` | `herdr agent get <name>` |
| Inspect | `herdr-core read <name> --lines 40 --json` | `herdr agent read <name> --lines 40` |
| Follow up | `herdr-core send <name> "<message>"` | `herdr agent prompt <name> "<message>"` |
| Interrupt | `herdr-core interrupt <name>` | `herdr agent send-keys <name> ctrl-c` |
| Wait | `herdr-core wait <name> --timeout 30 --json` | `herdr agent wait <name> --until idle --until done --timeout 30000` |

## Restart and close

```sh
"$scripts/restart" i42 --dry-run
"$scripts/restart" i42
"$scripts/restart" i42 --fresh "Last issue update: <comment-url>."
"$scripts/close" i42 --dry-run
"$scripts/close" i42
```

Restart an idle Pi worker in the original worktree and session, or use `--fresh` for a new
session with the recorded brief. On failure, inspect the retained pane before retrying.

Close from another worktree only after reviewing the landed SHA or agreeing to abandon the
work. Keep `REPORT.md` and `.mephisto-proof/` ignored. Close refuses dirty or unowned worktrees,
archives regular proof files under `<common-git-dir>/mephisto/proof/`, stops processes owned by
the worktree, and removes the worker's tab, trust, worktree and branches. It prints the archive
path; it neither stages nor publishes proof. If a lifecycle lock remains after a crash, check
its `owner.json` and remove it only once you know the recorded process has stopped.
