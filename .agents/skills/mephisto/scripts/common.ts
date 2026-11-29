import { Cause, Console, Effect, Exit, Result, Schedule, Schema } from "effect"
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs"
import { homedir } from "node:os"
import { randomUUID } from "node:crypto"
import { join } from "node:path"
import { parseArgs } from "node:util"

export const hc = join(homedir(), ".local/bin/herdr-core")

export type HostTarget =
  | { host: "app"; space: string; workspace?: never }
  | { host: "terminal"; workspace: string; space?: never }

export type Worker = HostTarget & {
  name: string
  issue: number
  context: string
  provider: string
  model?: string
  base?: string
  mission?: string
  brief?: string
  path: string | null
  tab: string | null
  pane?: string
  session?: string
  parked?: boolean
  agent?: WorkerKind
}

export type WorkerKind = "pi" | "claude"
export const workerKinds: readonly WorkerKind[] = ["pi", "claude"]
export const kindOf = (worker: Pick<Worker, "agent">): WorkerKind => worker.agent ?? "pi"

export class InputError extends Schema.TaggedError<InputError>()("InputError", {
  message: Schema.String,
}) {}

export class ToolError extends Schema.TaggedError<ToolError>()("ToolError", {
  message: Schema.String,
  cause: Schema.optionalKey(Schema.Defect()),
}) {}

export class CommandError extends Schema.TaggedError<CommandError>()("CommandError", {
  message: Schema.String,
  exitCode: Schema.Number,
}) {}

export const toolError = (cause: unknown) =>
  new ToolError({ message: cause instanceof Error ? cause.message : String(cause), cause })

export const io = <A>(tryIO: () => A) => Effect.try({ try: tryIO, catch: toolError })

export const hasErrno = (cause: unknown, code: string) =>
  cause instanceof Error && "code" in cause && cause.code === code

export const invalid = (message: string) => new InputError({ message })
export const input = (condition: unknown, message: string) =>
  condition ? Effect.void : Effect.fail(invalid(message))

// Bun loads worktree .env files. GitHub CLI (including git's credential helper)
// must use its saved login, not an app token inherited from that environment.
function savedLoginEnv() {
  const env = { ...process.env }
  for (const key of ["GH_TOKEN", "GITHUB_TOKEN", "GH_ENTERPRISE_TOKEN", "GITHUB_ENTERPRISE_TOKEN"])
    delete env[key]
  return env
}

type CommandOptions = {
  cwd?: string
  env?: NodeJS.ProcessEnv
  stdin?: string
  stderr?: "inherit" | "pipe" | "ignore"
  stdout?: "pipe" | "ignore"
}

export const command = Effect.fn("Mephisto.command")(function* (
  argv: string[],
  { cwd, env, stdin, stderr = "inherit", stdout = "pipe" }: CommandOptions = {},
) {
  return yield* Effect.tryPromise({
    try: async () => {
      const child = Bun.spawn(argv, {
        cwd,
        env: env ?? savedLoginEnv(),
        stdin: stdin === undefined ? "ignore" : new Blob([stdin]),
        stdout,
        stderr,
      })
      const [output, error, exitCode] = await Promise.all([
        child.stdout ? new Response(child.stdout).text() : "",
        child.stderr ? new Response(child.stderr).text() : "",
        child.exited,
      ])
      return { output, error, exitCode }
    },
    catch: toolError,
  })
})

export const run = Effect.fn("Mephisto.run")(function* (...argv: string[]) {
  const { output, exitCode } = yield* command(argv)
  if (exitCode !== 0)
    return yield* new CommandError({
      message: `${argv.slice(0, argv[0] === "herdr" ? 3 : 2).join(" ")} failed (exit ${exitCode})`,
      exitCode,
    })
  return output.trim()
})

export const emit = (value: unknown) => Console.log(JSON.stringify(value))
export const readJson = <A>(path: string) => io(() => JSON.parse(readFileSync(path, "utf8")) as A)
export const runJson = <A>(...argv: string[]) =>
  run(...argv).pipe(Effect.flatMap((text) => io(() => JSON.parse(text) as A)))

export const argsFor = (action: "dispatch" | "close" | "restart") =>
  Effect.try({
    try: () => parseLifecycleArgs(action),
    catch: (cause) => (cause instanceof InputError ? cause : toolError(cause)),
  })

const stringFlag = (value: string | boolean | undefined) =>
  typeof value === "string" ? value : undefined

function parseLifecycleArgs(action: "dispatch" | "close" | "restart") {
  const help = `Usage: ${action} ${action === "dispatch" ? '<issue> <name> "<extra line>" [--agent pi|claude --approval <owner-comment-url>] [--base <branch-or-full-sha>] [--allow-base <branch>]' : action === "restart" ? '<name> ["<extra line>"] [--fresh]' : "<name>"} [--dry-run] [--json]
Run from a repository worktree. Needs Bun, git, wt, gh, herdr-core (app) or herdr (terminal), Pi and their existing logins.
GitHub commands use gh's saved login; environment token overrides are removed from child commands.
The mission file selects host (app|terminal) and space (app) or workspace (terminal). Close runs from another worktree
and deletes only the recorded worker's tab, clean worktree, local/origin branch and trust.
Close copies ignored .mephisto-proof files into the common Git directory's mephisto/proof
folder before worktree removal. It rejects tracked proof, removes proof symlinks without
following them, and stops processes whose cwd is within the owned worktree. It never stages files.
Dispatch --model overrides mission.model; absent both, workers use gpt-6.2-sol. Restart uses the mission's current model.
Dispatch --agent claude --approval <url> starts Claude Code (claude --dangerously-skip-permissions, its own default model)
instead of Pi; the URL is the owner's written approval for that issue, quoted in the brief;
watch and close treat it like a Pi worker. Restart supports Pi workers only.
Dispatch requires --mission <file.json>: host, space|workspace, rules (absolute path), provider,
thinking, context (standing instructions, including owned Compose project and ports).
Dispatch checks the lead's Mephisto skill against live origin/main. Named bases must not be behind
origin or already merged into main. --allow-base <exact-branch> skips only the merged-PR check.
Dispatch resolves --base, then mission.base, then Worktrunk's default branch. Use origin/<name>
for an origin tracking ref and refs/heads/origin/<name> for a local branch literally named origin/<name>.
Dispatch pins the SHA and verifies ancestry before Pi starts. Named bases set branch.<worker>.gh-merge-base
for first pushes and gh pr create. Only a full commit SHA counts as a pin and leaves PR targeting explicit.
Restart reads the recorded mission, retains the worker name/scope/worktree and resends the stored brief plus the extra line.
App restart replaces its owned terminal and resumes the recorded Pi session; --fresh pins a new session file.
Restart requires an idle/done Pi worker; interrupt and wait before restarting active work.
Restart resumes the exact current session unless --fresh starts an empty session.
--dry-run validates and previews without changing worker resources. Base checks may fetch Git objects without moving refs.
--json is explicit; JSON is always stdout.
Exit: 0 success; 2 invalid input, preflight rejection, ownership or busy lock; 1 tool/network failure.
Example: ${action} ${action === "dispatch" ? '3263 i3263-example "Parallel: none."' : "i3263-example"}`
  let parsed
  try {
    parsed = parseArgs({
      args: process.argv.slice(2),
      allowPositionals: true,
      options: {
        help: { type: "boolean", short: "h" },
        "dry-run": { type: "boolean" },
        json: { type: "boolean" },
        ...(action === "restart" ? { fresh: { type: "boolean" as const } } : {}),
        ...(action === "dispatch"
          ? {
              base: { type: "string" as const },
              "allow-base": { type: "string" as const },
              mission: { type: "string" as const },
              model: { type: "string" as const },
              agent: { type: "string" as const, default: "pi" },
              approval: { type: "string" as const },
            }
          : {}),
      },
    })
  } catch (error) {
    throw invalid(`${error}\n${help}`)
  }
  if (parsed.values.help) {
    console.log(help)
    return null
  }
  const count = action === "dispatch" ? 3 : 1
  if (
    parsed.positionals.length !== count &&
    !(action === "restart" && parsed.positionals.length === 2)
  )
    throw invalid(help)
  const name = parsed.positionals[action === "dispatch" ? 1 : 0]
  if (!name || !/^[a-zA-Z0-9][a-zA-Z0-9_-]*$/.test(name))
    throw invalid("name must contain only letters, digits, underscores and hyphens")
  return {
    name,
    positionals: parsed.positionals,
    dryRun: Boolean(parsed.values["dry-run"]),
    fresh: Boolean(parsed.values.fresh),
    base: stringFlag(parsed.values.base),
    allowBase: stringFlag(parsed.values["allow-base"]),
    mission: stringFlag(parsed.values.mission),
    model: stringFlag(parsed.values.model),
    agent: stringFlag(parsed.values.agent),
    approval: stringFlag(parsed.values.approval),
  }
}

export const stateRoot = () =>
  run("git", "rev-parse", "--path-format=absolute", "--git-common-dir").pipe(
    Effect.map((path) => join(path, "mephisto")),
  )

export const worktrees = Effect.fn("Mephisto.worktrees")(function* () {
  const trees = new Map<string, string | null>()
  let path = ""
  for (const line of (yield* run("git", "worktree", "list", "--porcelain", "-z")).split("\0")) {
    if (line.startsWith("worktree ")) {
      path = line.slice(9)
      trees.set(path, null)
    } else if (line.startsWith("branch ")) trees.set(path, line.slice(7))
  }
  return trees
})

export const worktree = (name: string) =>
  worktrees().pipe(
    Effect.map(
      (trees) => [...trees].find(([, branch]) => branch === `refs/heads/${name}`)?.[0] ?? null,
    ),
  )

export const save = (path: string, data: unknown) =>
  io(() => {
    writeFileSync(`${path}.tmp`, `${JSON.stringify(data)}\n`)
    renameSync(`${path}.tmp`, path)
  })

// Atomic mkdir is the filesystem lock primitive. Fail closed on busy or abandoned locks.
export function locked<A, E, R>(path: string, action: Effect.Effect<A, E, R>) {
  const acquire = Effect.try({
    try: () => mkdirSync(path),
    catch: (cause) =>
      hasErrno(cause, "EEXIST")
        ? invalid(
            `Lock exists: ${path}. Retry after its owner finishes; after a crash, inspect owner.json before removing the lock directory.`,
          )
        : toolError(cause),
  })
  return Effect.acquireUseRelease(
    acquire,
    () =>
      io(() =>
        writeFileSync(
          join(path, "owner.json"),
          JSON.stringify({ pid: process.pid, cwd: process.cwd() }),
        ),
      ).pipe(Effect.andThen(action), Effect.exit),
    () =>
      io(() => rmSync(path, { recursive: true })).pipe(
        Effect.mapError(
          ({ message }) => new ToolError({ message: `Failed to remove lock ${path}: ${message}` }),
        ),
      ),
  ).pipe(Effect.flatMap((exit) => exit))
}

export const trust = Effect.fn("Mephisto.trust")(function* (path: string, add: boolean) {
  const target = join(homedir(), ".pi/agent/trust.json")
  yield* io(() => mkdirSync(join(homedir(), ".pi/agent"), { recursive: true }))
  yield* locked(
    `${target}.lock`,
    Effect.gen(function* () {
      const data = existsSync(target) ? yield* readJson<Record<string, boolean>>(target) : {}
      if (add) data[path] = true
      else delete data[path]
      yield* save(target, data)
    }),
  )
})

// Observe one terminal-server submission; a timeout must never duplicate a brief.
const terminalPrompt = Effect.fn("Mephisto.terminalPrompt")(function* (
  name: string,
  brief: string,
  agent: Agent,
  kind: WorkerKind,
) {
  type PromptResult = { result?: { agent?: TerminalAgent & { completion_seq?: number } } }
  const prompted = yield* runJson<PromptResult>(
    "herdr",
    "agent",
    "prompt",
    name,
    brief,
    "--wait",
    "--until",
    "working",
    "--timeout",
    "20000",
  ).pipe(
    Effect.catch(() =>
      Console.error(
        "Brief submission was not confirmed; checking for delayed activity without resending.",
      ).pipe(
        Effect.andThen(
          runJson<PromptResult>(
            "herdr",
            "agent",
            "wait",
            name,
            "--until",
            "working",
            "--until",
            "done",
            "--timeout",
            "20000",
          ),
        ),
      ),
    ),
  )
  const working = prompted.result?.agent
  const completed =
    working?.agent_status === "done" &&
    Number.isSafeInteger(working.completion_seq) &&
    (working.completion_seq ?? 0) > (agent.stateChangeSeq ?? 0)
  if (
    working?.agent !== kind ||
    working.pane_id !== agent.pane ||
    !(working.agent_status === "working" || completed) ||
    !Number.isSafeInteger(agent.stateChangeSeq) ||
    !Number.isSafeInteger(working.state_change_seq) ||
    working.state_change_seq <= (agent.stateChangeSeq ?? 0)
  ) {
    return yield* new ToolError({
      message: "Herdr did not confirm a new working state after brief submission",
    })
  }
})

type Selection = { provider: string; model: string; thinking: string }
type TerminalAgent = {
  name?: string
  tab_id: string
  workspace_id: string
  cwd: string
  agent: string
  agent_status: string
  interactive_ready: boolean
  pane_id: string
  state_change_seq: number
  agent_session?: { kind: string; agent: string; value: string }
}
type CoreSummary = {
  address: string
  name?: string
  cwd: string
  agent?: string
  status?: string
  state: string
}
type CoreTerminal = {
  address: string
  name?: string
  labels?: Record<string, string>
  cwd: string
  status?: { app: string; state: string }
  state: string
  argv?: string[]
}

export type Agent = {
  name?: string
  id: string
  scope: string
  cwd: string
  kind?: string
  status: string
  live: boolean
  ready: boolean
  pane?: string
  stateChangeSeq?: number
  session?: string
}

const checkCoreAgentPath = Effect.fn("Mephisto.checkCoreAgentPath")(function* (kind: WorkerKind) {
  const { address, wait } = yield* runJson<{
    address?: string
    wait?: { exit_code?: number | null }
  }>(
    hc,
    "run",
    "--json",
    "--no-parent",
    "--no-notify",
    "--timeout",
    "10",
    "--",
    "/bin/sh",
    "-c",
    `command -v ${kind} >/dev/null && command -v node >/dev/null`,
  )
  if (typeof address !== "string" || !/^t[0-9a-z]+$/.test(address))
    return yield* new ToolError({
      message: "Herdr Core did not return a PATH probe terminal address",
    })

  const killed = yield* Effect.acquireUseRelease(
    Effect.succeed(address),
    (terminal) => Effect.result(run(hc, "kill", terminal, "--json")),
    (terminal) =>
      run(hc, "rm", terminal, "--json").pipe(
        Effect.asVoid,
        Effect.mapError(() =>
          invalid(
            `Herdr Core could not remove PATH probe terminal ${terminal}. Run hc rm ${terminal} to remove it.`,
          ),
        ),
      ),
  )
  if (Result.isFailure(killed)) return yield* killed.failure
  if (!Number.isSafeInteger(wait?.exit_code))
    return yield* new ToolError({ message: "Herdr Core did not return a PATH probe exit code" })
  yield* input(
    wait?.exit_code === 0,
    `Herdr Core needs ${kind} and node on PATH. Run ~/.local/bin/herdr-core server restart --fresh from a terminal outside Herdr.`,
  )
})

export const hostFor = Effect.fn("Mephisto.hostFor")(function* (config: {
  host?: unknown
  space?: unknown
  workspace?: unknown
}) {
  yield* input(
    config.host === "app" || config.host === "terminal",
    "mission requires host: app or terminal; ask the human once when host detection is ambiguous",
  )
  const app = config.host === "app"
  const scope = app ? config.space : config.workspace
  if (typeof scope !== "string" || !/^[\w-]+$/.test(scope))
    return yield* invalid(`mission requires a valid ${app ? "space" : "workspace"}`)
  yield* input(
    app ? config.workspace === undefined : config.space === undefined,
    "mission must name only its host's space or workspace",
  )
  const target: HostTarget = app
    ? { host: "app", space: scope }
    : { host: "terminal", workspace: scope }
  const piArgs = (selection: Selection, session?: string) => [
    "--provider",
    selection.provider,
    "--model",
    selection.model,
    "--thinking",
    selection.thinking,
    ...(session ? ["--session", session] : []),
  ]
  // Claude Code workers run unattended like Pi workers; Pi's provider selection does not apply.
  const agentArgv = (worker: Worker, selection: Selection, session?: string) =>
    kindOf(worker) === "claude"
      ? ["claude", "--dangerously-skip-permissions", ...(process.env.MEPHISTO_CLAUDE_MODEL ? ["--model", process.env.MEPHISTO_CLAUDE_MODEL] : [])]
      : ["pi", ...piArgs(selection, session)]
  const terminalAgent = (agent: TerminalAgent): Agent => ({
    name: agent.name,
    id: agent.tab_id,
    scope: agent.workspace_id,
    cwd: agent.cwd,
    kind: agent.agent,
    status: agent.agent_status,
    live: true,
    ready: agent.interactive_ready,
    pane: agent.pane_id,
    stateChangeSeq: agent.state_change_seq,
    session:
      agent.agent_session?.kind === "path" && agent.agent_session.agent === "pi"
        ? agent.agent_session.value
        : undefined,
  })
  const coreAgent = (terminal: CoreTerminal): Agent => ({
    name: terminal.name,
    id: terminal.address,
    scope: terminal.labels?.["herdr.space"] ?? "",
    cwd: terminal.cwd,
    kind: terminal.status?.app === "claude-code" ? "claude" : terminal.status?.app,
    status: terminal.status?.state ?? "unknown",
    live: terminal.state === "live",
    ready:
      terminal.state === "live" &&
      terminal.status?.app !== undefined &&
      ["idle", "done"].includes(terminal.status?.state),
    session: terminal.argv?.includes("--session")
      ? terminal.argv[terminal.argv.indexOf("--session") + 1]
      : undefined,
  })
  const coreTerminals = (space?: string) =>
    runJson<{ terminals: CoreSummary[] }>(
      hc,
      "ls",
      "--all",
      "--json",
      ...(space ? ["--label", `herdr.space=${space}`] : []),
    ).pipe(Effect.map(({ terminals }) => terminals))
  const agents = Effect.fn("Mephisto.agents")(function* () {
    if (!app) {
      const { result } = yield* runJson<{ result: { agents: TerminalAgent[] } }>(
        "herdr",
        "agent",
        "list",
      )
      return result.agents.map(terminalAgent)
    }
    // One scoped snapshot keeps normal terminal closure from racing a list/get sweep.
    return (yield* coreTerminals(scope)).map((terminal) =>
      coreAgent({
        ...terminal,
        labels: { "herdr.space": scope },
        status:
          terminal.agent && terminal.status
            ? { app: terminal.agent, state: terminal.status }
            : undefined,
      }),
    )
  })
  const owns = (worker: Worker, agent: Agent) =>
    worker.host === target.host &&
    (worker.host === "app" ? worker.space : worker.workspace) === scope &&
    agent.scope === scope &&
    agent.name === worker.name &&
    agent.id === worker.tab &&
    agent.cwd === worker.path
  const get = Effect.fn("Mephisto.getAgent")(function* (worker: Worker) {
    const agent = app
      ? coreAgent(yield* runJson<CoreTerminal>(hc, "get", worker.tab!, "--json"))
      : (yield* agents()).find((agent) => agent.id === worker.tab)
    if (!agent || !owns(worker, agent))
      return yield* invalid("agent ownership differs from dispatch record; refusing to touch it")
    return agent
  })
  const create = Effect.fn("Mephisto.createWorkerTab")(function* (
    worker: Worker,
    selection: Selection,
    stateFile: string,
  ) {
    if (app) {
      const directory = join(yield* stateRoot(), "sessions")
      if (kindOf(worker) === "pi")
        worker.session ??= join(directory, `${worker.name}-${randomUUID()}.jsonl`)
      yield* io(() => mkdirSync(directory, { recursive: true }))
      yield* save(stateFile, worker)
      const created = yield* runJson<{ address: string }>(
        hc,
        "run",
        "--json",
        "--bg",
        "--name",
        worker.name,
        "--cwd",
        worker.path!,
        "--no-parent",
        "--outlive-parent",
        "--no-notify",
        "--label",
        `herdr.space=${scope}`,
        // "--" makes Core run the executable even when a template shares its name.
        ...(kindOf(worker) === "claude" ? ["--"] : []),
        ...agentArgv(worker, selection, worker.session),
      )
      worker.tab = created.address
      yield* input(
        typeof worker.tab === "string" && worker.tab.length,
        "Core did not return a terminal address; inspect the partial launch",
      )
    } else {
      const { result: created } = yield* runJson<{
        result: { tab: { tab_id: string }; root_pane: { pane_id: string } }
      }>(
        "herdr",
        "tab",
        "create",
        "--workspace",
        scope,
        "--cwd",
        worker.path!,
        "--label",
        `#${worker.issue} ${worker.name}`,
        "--no-focus",
      )
      worker.tab = created.tab.tab_id
      worker.pane = created.root_pane.pane_id
    }
    yield* save(stateFile, worker)
  })
  const start = Effect.fn("Mephisto.startAgent")(function* (
    worker: Worker,
    selection: Selection,
    session?: string,
  ) {
    let agent: Agent
    if (app) {
      yield* run(hc, "wait", worker.tab!, "--timeout", "60", "--json")
      agent = yield* get(worker)
    } else {
      const { result } = yield* runJson<{ result: { agent: TerminalAgent } }>(
        "herdr",
        "agent",
        "start",
        worker.name,
        "--kind",
        kindOf(worker),
        "--pane",
        worker.pane!,
        "--timeout",
        "60000",
        "--",
        ...agentArgv(worker, selection, session).slice(1),
      )
      agent = terminalAgent(result.agent)
    }
    yield* input(
      owns(worker, agent) &&
        agent.kind === kindOf(worker) &&
        agent.ready &&
        ["idle", "done"].includes(agent.status),
      `${kindOf(worker)} did not become ready for a new brief`,
    )
    return agent
  })
  const listTabs = () =>
    runJson<{ result: { tabs: { tab_id: string }[] } }>(
      "herdr",
      "tab",
      "list",
      "--workspace",
      scope,
    ).pipe(Effect.map(({ result }) => result.tabs))
  const close = Effect.fn("Mephisto.closeWorkerTab")(function* (worker: Worker, dryRun = false) {
    if (app) {
      if (!(yield* coreTerminals()).some((terminal) => terminal.address === worker.tab)) return
      const agent = yield* get(worker)
      if (dryRun) return
      if (agent.live) yield* run(hc, "kill", agent.id, "--json")
      yield* run(hc, "rm", agent.id, "--json")
    } else {
      const { result } = yield* runJson<{ result: { workspaces: { workspace_id: string }[] } }>(
        "herdr",
        "workspace",
        "list",
      )
      if (!result.workspaces.some((workspace) => workspace.workspace_id === scope)) return
      const tabs = yield* listTabs()
      if (!dryRun && tabs.some((tab) => tab.tab_id === worker.tab))
        yield* Console.error(yield* run("herdr", "tab", "close", worker.tab!))
    }
  })
  return {
    target,
    scope,
    agents,
    owns,
    get,
    create,
    start,
    close,
    nameExists: Effect.fn("Mephisto.nameExists")(function* (name: string) {
      return (app ? yield* coreTerminals() : yield* agents()).some((agent) => agent.name === name)
    }),
    validate: Effect.fn("Mephisto.validateHost")(function* (
      name?: string,
      kind: WorkerKind = "pi",
    ) {
      yield* input(
        !app || !name || /^[a-z0-9][a-z0-9_-]{0,31}$/.test(name),
        "app worker names require 1-32 lowercase letters, digits, hyphens or underscores",
      )
      if (app) {
        yield* input(
          (yield* agents()).some((agent) => agent.scope === scope && agent.live),
          `space ${scope} has no live terminals; use the lead's herdr.space label`,
        )
        yield* checkCoreAgentPath(kind)
      } else yield* input((yield* listTabs()).length, `workspace ${scope} has no tabs`)
    }),
    prompt: Effect.fn("Mephisto.promptWorker")(function* (
      worker: Worker,
      brief: string,
      agent: Agent,
    ) {
      yield* input(owns(worker, agent), "brief target differs from dispatch record")
      if (app) {
        // One send only. A failed/uncertain send is retained for inspection, never replayed.
        const sent = yield* runJson<{ started?: boolean; turn: number; wait?: { turn: number } }>(
          hc,
          "send",
          worker.tab!,
          brief,
          ...(agent.status === "idle" ? ["--if", "idle"] : []),
          "--wait",
          "--timeout",
          "20",
          "--json",
        )
        yield* input(
          sent.started === true ||
            (sent.wait && Number.isSafeInteger(sent.wait.turn) && sent.wait.turn > sent.turn),
          "Core did not confirm brief activity; inspect the terminal before sending more input",
        )
      } else {
        yield* terminalPrompt(worker.name, brief, agent, kindOf(worker))
      }
    }),
    restart: Effect.fn("Mephisto.restartPi")(function* (
      worker: Worker,
      selection: Selection,
      stateFile: string,
      fresh: boolean,
      agent: Agent,
    ) {
      if (app) {
        yield* close(worker)
        worker.tab = null
        if (fresh) delete worker.session
        yield* save(stateFile, worker)
        yield* create(worker, selection, stateFile)
      } else {
        yield* run("herdr", "agent", "prompt", worker.name, "/quit")
        const shellReady = Effect.gen(function* () {
          const {
            result: { process_info: info },
          } = yield* runJson<{
            result: { process_info: { foreground_process_group_id: number; shell_pid: number } }
          }>("herdr", "pane", "process-info", "--pane", agent.pane!)
          const current = yield* agents()
          return (
            info.foreground_process_group_id === info.shell_pid &&
            !current.some((current) => current.pane === agent.pane)
          )
        })
        const shell = yield* shellReady.pipe(
          Effect.repeat({
            schedule: Schedule.spaced("100 millis"),
            times: 99,
            until: (ready) => ready,
          }),
        )
        if (!shell) yield* Effect.sleep("100 millis")
        yield* input(
          shell,
          "Pi did not return to its shell; inspect the recorded pane before retrying",
        )
        worker.pane = agent.pane
      }
      return yield* start(worker, selection, fresh ? undefined : agent.session)
    }),
  }
})

// One runtime exit per executable; stdout and shell status belong to the CLI host.
export async function main<E>(action: Effect.Effect<void | number, E>): Promise<void> {
  const exit = await Effect.runPromiseExit(action)
  if (Exit.isSuccess(exit)) {
    if (typeof exit.value === "number") process.exitCode = exit.value
    return
  }
  const error = Cause.squash(exit.cause)
  console.error(`ERROR: ${error instanceof Error ? error.message : error}`)
  process.exitCode = error instanceof InputError ? 2 : 1
}
