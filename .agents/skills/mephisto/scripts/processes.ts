import { Effect, Schedule } from "effect"
import { relative } from "node:path"
import { command, hasErrno, input, io } from "./common.ts"

// lsof reports cwd as a field, so paths with spaces never become shell patterns.
export const localProcesses = Effect.fn("Mephisto.localProcesses")(function* (root: string) {
  const { output, error, exitCode } = yield* command(
    ["lsof", "-a", "-u", String(process.getuid!()), "-d", "cwd", "-Fpn"],
    { stderr: "pipe" },
  )
  yield* input(exitCode === 0, `cannot inventory worktree processes: ${error}`)
  let pid = 0
  const pids = new Set<number>()
  for (const line of output.split("\n")) {
    if (line.startsWith("p")) pid = Number(line.slice(1))
    if (!line.startsWith("n")) continue
    const inside = relative(root, line.slice(1))
    if (
      inside === "" ||
      (!inside.startsWith("../") && inside !== ".." && !inside.startsWith("/"))
    ) {
      yield* input(
        pid !== process.pid && pid !== process.ppid,
        "close would stop its own process; run from another worktree",
      )
      pids.add(pid)
    }
  }
  return [...pids]
})

const signal = (pid: number, sig: NodeJS.Signals) =>
  io(() => process.kill(pid, sig)).pipe(
    Effect.catchIf(
      ({ cause }) => hasErrno(cause, "ESRCH"),
      () => Effect.void,
    ),
  )

export const stopLocalProcesses = Effect.fn("Mephisto.stopLocalProcesses")(function* (
  root: string,
) {
  const inventory = localProcesses(root)
  for (const pid of yield* inventory) yield* signal(pid, "SIGTERM")
  const remaining = yield* inventory.pipe(
    Effect.repeat({
      schedule: Schedule.spaced("500 millis"),
      times: 9,
      until: (pids) => pids.length === 0,
    }),
  )
  if (!remaining.length) return
  yield* Effect.sleep("500 millis")
  // Re-inventory before escalation; never kill an old PID after it leaves the tree.
  for (const pid of yield* inventory) yield* signal(pid, "SIGKILL")
  yield* Effect.sleep("500 millis")
  yield* input(
    !(yield* inventory).length,
    "worktree processes remain; keeping the worktree for inspection",
  )
})
