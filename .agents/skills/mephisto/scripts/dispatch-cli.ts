import { Console, Effect, Option, Result, type Schema } from "effect"
import { existsSync, mkdirSync } from "node:fs"
import { isAbsolute, join, resolve } from "node:path"
import {
  argsFor,
  emit,
  hostFor,
  input,
  invalid,
  io,
  locked,
  main,
  readJson,
  run,
  runJson,
  save,
  stateRoot,
  trust,
  worktree,
  type Worker,
  type WorkerKind,
  workerKinds,
} from "./common.ts"
import { checkBase } from "./dispatch-base.ts"

type Mission = {
  rules: string
  provider: string
  model?: string
  thinking: string
  context: string
  base?: Schema.Json
  host?: unknown
  space?: unknown
  workspace?: unknown
}

await main(
  Effect.gen(function* () {
    const args = yield* argsFor("dispatch")
    if (!args) return
    const [issueText, , extra] = args.positionals
    const issueNumber = Number(issueText)
    if (
      !Number.isSafeInteger(issueNumber) ||
      issueNumber <= 0 ||
      extra === undefined ||
      extra.includes("\n")
    )
      return yield* invalid("issue must be positive and extra must be one line")
    if (!args.mission) return yield* invalid("set --mission to the mission JSON file")
    const kind = workerKinds.find((candidate) => candidate === args.agent)
    if (kind === undefined) return yield* invalid("--agent must be pi or claude")
    if (
      kind === "claude" &&
      !/^https:\/\/github\.com\/\S+#issuecomment-\d+$/.test(args.approval ?? "")
    )
      return yield* invalid(
        "--agent claude requires --approval <GitHub comment URL with the owner's written approval>",
      )
    const mission = yield* readJson<Mission>(args.mission)
    const selection = { ...mission, model: args.model ?? mission.model ?? "gpt-6.2-sol" }
    const host = yield* hostFor(mission)
    for (const key of ["rules", "provider", "model", "thinking", "context"] as const)
      yield* input(
        typeof selection[key] === "string" && selection[key].trim(),
        `mission requires ${key}`,
      )
    yield* input(
      isAbsolute(mission.rules) && existsSync(mission.rules),
      "mission.rules must be an existing absolute worker-rules path",
    )
    yield* input(
      ["off", "minimal", "low", "medium", "high", "xhigh"].includes(mission.thinking),
      "invalid mission.thinking",
    )
    const { base, branch } = yield* checkBase(
      Option.fromUndefinedOr(args.base ?? mission.base),
      Option.fromUndefinedOr(args.allowBase),
    ).pipe(Effect.catchTag("BaseRejected", ({ message }) => Effect.fail(invalid(message))))
    yield* host.validate(args.name, kind)
    const root = yield* stateRoot()
    const stateFile = join(root, `${args.name}.json`)
    yield* input(
      !existsSync(stateFile) && !(yield* run("git", "branch", "--list", args.name)),
      "worker state or local branch exists; close it first or choose a new name",
    )
    yield* input(
      !(yield* run("git", "ls-remote", "--heads", "origin", `refs/heads/${args.name}`)),
      "origin branch exists; choose a new name",
    )
    yield* input(!(yield* host.nameExists(args.name)), "Herdr agent name exists; choose a new name")
    const issue = yield* runJson<{ url: string; comments: { createdAt: string; url: string }[] }>(
      "gh",
      "issue",
      "view",
      String(issueNumber),
      "--json",
      "url,comments",
    )
    if (kind === "claude" && !issue.comments.some((comment) => comment.url === args.approval))
      return yield* invalid("--approval must link a comment on this issue")
    const latest = issue.comments.toSorted((a, b) => a.createdAt.localeCompare(b.createdAt)).at(-1)
    const state: Worker = {
      ...host.target,
      name: args.name,
      issue: issueNumber,
      context: latest?.url ?? issue.url,
      provider: selection.provider,
      model: kind === "pi" ? selection.model : undefined,
      agent: kind,
      mission: resolve(args.mission),
      base,
      path: null,
      tab: null,
    }
    if (args.dryRun) {
      yield* emit({
        name: state.name,
        issue: state.issue,
        tab: state.tab,
        path: state.path,
        model: state.model,
        agent: kind,
      })
      return
    }
    yield* io(() => mkdirSync(root, { recursive: true }))
    yield* locked(
      join(root, "lifecycle.lock"),
      Effect.gen(function* () {
        yield* input(
          !existsSync(stateFile) && !(yield* run("git", "branch", "--list", args.name)),
          "worker appeared during preflight; choose a new name",
        )
        yield* save(stateFile, state)
        let step = "create worktree"
        yield* Effect.gen(function* () {
          const created = yield* run(
            "wt",
            "switch",
            "--create",
            args.name,
            "--yes",
            "--no-cd",
            "--base",
            base,
          ).pipe(Effect.tap(Console.error), Effect.result)
          // Worktrunk may create the worktree before a hook fails. Close needs its path either way.
          state.path = yield* worktree(args.name)
          yield* save(stateFile, state)
          if (Result.isFailure(created)) return yield* created.failure
          if (!state.path) return yield* invalid("Worktrunk returned without creating the worktree")
          step = "verify base ancestry"
          yield* run("git", "-C", state.path, "merge-base", "--is-ancestor", base, "HEAD")
          if (Option.isSome(branch)) {
            step = "declare PR base"
            yield* run(
              "git",
              "-C",
              state.path,
              "config",
              `branch.${args.name}.gh-merge-base`,
              branch.value,
            )
          }
          step = "trust worktree"
          if (kind === "pi") yield* trust(state.path, true)
          step = "create worker tab"
          yield* host.create(state, selection, stateFile)
          step = "start Pi"
          const agent = yield* host.start(state, selection)
          const brief = `Issue #${issueNumber} is your task. Worktree ${state.path}, branch ${args.name}.\nFollow ${mission.rules}.\nLatest issue context: ${state.context}\n${mission.context}\nUse your own Compose project and ports. Keep proof in ${state.path}/.mephisto-proof/.\n${kind === "claude" ? `You run as Claude Code; owner approval: ${args.approval}\n` : ""}${extra}`
          state.brief = brief
          yield* save(stateFile, state)
          step = "submit brief and confirm working"
          yield* host.prompt(state, brief, agent)
          yield* emit({ name: state.name, issue: state.issue, tab: state.tab, path: state.path })
        }).pipe(
          Effect.onError(() =>
            Console.error(
              `Dispatch failed at step: ${step}. Partial dispatch retained. Inspect the worker before sending input; a failed command may already have started Pi or submitted the brief. Run close ${args.name} before a fresh dispatch.`,
            ),
          ),
        )
      }),
    )
  }),
)
