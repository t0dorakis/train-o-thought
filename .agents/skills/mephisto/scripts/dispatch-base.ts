import { Effect, Option, Schema } from "effect"
import { type CommandError, run as runCommand, ToolError } from "./common.ts"

const localPrefix = "refs/heads/"
const originPrefix = "refs/remotes/origin/"

export class BaseRejected extends Schema.TaggedError<BaseRejected>()("BaseRejected", {
  message: Schema.String,
}) {}

const rejected = (message: string) => new BaseRejected({ message })

function qualifyBranch(selection: string) {
  if (selection.startsWith("origin/")) return `refs/remotes/${selection}`
  if (selection === "remotes/origin/HEAD") return `${originPrefix}HEAD`
  if (selection.startsWith("refs/")) return selection
  return `${localPrefix}${selection}`
}

const nonEmpty = Option.liftPredicate((text: string) => text.length > 0)
const isBranchRef = (ref: string) => ref.startsWith(localPrefix) || ref.startsWith(originPrefix)
const isExitOne = (error: CommandError | ToolError) =>
  error._tag === "CommandError" && error.exitCode === 1

function branchPrefix(ref: string) {
  if (ref.startsWith(originPrefix)) return originPrefix
  return localPrefix
}

const resolveShortBranch = (selection: string) =>
  runCommand(
    "git",
    "-c",
    "core.warnAmbiguousRefs=true",
    "rev-parse",
    "--symbolic-full-name",
    "--revs-only",
    "--no-flags",
    "--end-of-options",
    selection,
  ).pipe(Effect.map(Option.liftPredicate(isBranchRef)))

const readSymbolicTarget = (ref: string) =>
  runCommand("git", "symbolic-ref", "--quiet", ref).pipe(
    Effect.map(nonEmpty),
    Effect.catchIf(isExitOne, () => Effect.succeed(Option.none<string>())),
  )

const readExactObject = Effect.fn("DispatchBase.readExactObject")(function* (ref: string) {
  const output = yield* runCommand(
    "git",
    "for-each-ref",
    "--format=%(refname)%09%(objectname)",
    "--",
    ref,
  )
  const line = output.split("\n").find((line) => line.startsWith(`${ref}\t`))
  return Option.fromUndefinedOr(line).pipe(Option.map((line) => line.slice(ref.length + 1)))
})

const resolveBranch = Effect.fn("DispatchBase.resolveBranch")(function* (selection: string) {
  const qualified = qualifyBranch(selection)
  const invalid = rejected(
    `Base ${selection} must be an unambiguous local or origin branch, or a full commit SHA`,
  )
  if (!isBranchRef(qualified)) return yield* Effect.fail(invalid)
  const fullName = `${localPrefix}${qualified.slice(branchPrefix(qualified).length)}`
  const normalized = yield* runCommand("git", "check-ref-format", "--normalize", fullName).pipe(
    Effect.map(nonEmpty),
    Effect.catchIf(isExitOne, () => Effect.succeed(Option.none<string>())),
  )
  if (Option.isNone(normalized) || normalized.value !== fullName) return yield* Effect.fail(invalid)

  let ref = qualified
  let target = Option.none<string>()
  if (selection === "origin") {
    const originHead = `${originPrefix}HEAD`
    target = yield* readSymbolicTarget(originHead)
    if (Option.isSome(target)) ref = originHead
  }

  const short = qualified === `${localPrefix}${selection}`
  let resolved = Option.none<string>()
  if (short) {
    resolved = yield* resolveShortBranch(selection)
    if (Option.isNone(target)) ref = Option.getOrElse(resolved, () => qualified)
  }
  if (Option.isNone(target)) target = yield* readSymbolicTarget(ref)
  const branchRef = Option.getOrElse(target, () => ref)
  const prefix = branchPrefix(ref)
  if (!branchRef.startsWith(prefix)) return yield* Effect.fail(invalid)

  const sha = yield* readExactObject(branchRef)
  if (short && Option.isSome(sha) && !Option.contains(resolved, branchRef))
    return yield* Effect.fail(invalid)
  return { branch: branchRef.slice(prefix.length), sha }
})

const getOriginTip = Effect.fn("DispatchBase.getOriginTip")(function* (branch: string) {
  const suffix = `\t${localPrefix}${branch}`
  const heads = yield* runCommand(
    "git",
    "ls-remote",
    "--heads",
    "origin",
    `${localPrefix}${branch}`,
  )
  const match = Option.fromUndefinedOr(heads.split("\n").find((line) => line.endsWith(suffix)))
  if (Option.isNone(match))
    return yield* Effect.fail(
      rejected(`Base ${branch} has no branch on origin. Select a different base.`),
    )
  const tip = match.value.slice(0, -suffix.length)
  const localTip = yield* runCommand(
    "git",
    "rev-parse",
    "--revs-only",
    "--no-flags",
    `${tip}^{commit}`,
  ).pipe(Effect.map(nonEmpty))
  if (Option.isNone(localTip))
    yield* runCommand(
      "git",
      "fetch",
      "--quiet",
      "--no-tags",
      "--no-write-fetch-head",
      "--no-auto-maintenance",
      "--refmap=",
      "origin",
      tip,
    )
  return tip
})

const githubOrigin = Effect.fn("DispatchBase.githubOrigin")(function* (origin: string) {
  const scp =
    !origin.includes("://") && /^((?:[^@/:\s]+@)?(?:\[[^\]]+\]|[^/:\s]+)):(.+)$/.exec(origin)
  if (!scp && !origin.startsWith("ssh://")) return origin
  const [, host = "", path = ""] = scp || []
  let sshOrigin = origin
  if (scp) sshOrigin = `ssh://${host}/${path.replace(/^\/+/, "")}`
  const ssh = yield* Schema.decodeUnknownEffect(Schema.URLFromString)(sshOrigin)
  let destination = ssh.hostname
  if (ssh.username) destination = `${decodeURIComponent(ssh.username)}@${destination}`
  const port = []
  if (ssh.port) port.push("-p", ssh.port)
  const config = yield* runCommand("ssh", "-G", "-T", ...port, "--", destination)
  const hostname = config
    .split("\n")
    .find((line) => line.startsWith("hostname "))
    ?.slice("hostname ".length)
  if (!hostname)
    return yield* Effect.fail(
      new ToolError({ message: "OpenSSH did not report a hostname for origin" }),
    )
  if (hostname === "ssh.github.com") return `https://github.com${ssh.pathname}`
  return `https://${hostname}${ssh.pathname}`
})

const GitHubRepository = Schema.fromJsonString(
  Schema.Struct({ nameWithOwner: Schema.String, url: Schema.URLFromString }),
)

const findMergedPullRequest = Effect.fn("DispatchBase.findMergedPullRequest")(function* (
  branch: string,
) {
  const origin = yield* githubOrigin(yield* runCommand("git", "remote", "get-url", "origin"))
  const repo = yield* runCommand("gh", "repo", "view", origin, "--json", "nameWithOwner,url")
  const { nameWithOwner, url } = yield* Schema.decodeUnknownEffect(GitHubRepository)(repo)
  const owner = nameWithOwner.split("/")[0]
  const merged = yield* runCommand(
    "gh",
    "api",
    "--hostname",
    url.hostname,
    "--method",
    "GET",
    `repos/${nameWithOwner}/pulls`,
    "--paginate",
    "-f",
    `head=${owner}:${branch}`,
    "-f",
    "base=main",
    "-f",
    "state=closed",
    "--jq",
    ".[] | select(.merged_at != null and .head.repo.id == .base.repo.id) | .html_url",
  )
  const [pr = ""] = merged.split("\n", 1)
  return nonEmpty(pr)
})

const getDefaultBase = Effect.fn("DispatchBase.getDefaultBase")(function* () {
  const branch = yield* runCommand("wt", "config", "state", "default-branch", "get")
  return qualifyBranch(branch)
})

const baseRequired = "--base or mission.base must name a branch or full commit SHA"

export const checkBase = Effect.fn("DispatchBase.check")(function* (
  requested: Option.Option<Schema.Json>,
  allowBase: Option.Option<string>,
) {
  const mainTip = yield* getOriginTip("main")
  const skill = ":(top).agents/skills/mephisto"
  const changed = yield* runCommand(
    "git",
    "diff",
    "--no-relative",
    "--no-ext-diff",
    "--no-textconv",
    "--name-only",
    mainTip,
    "--",
    skill,
  )
  const untracked = yield* runCommand(
    "git",
    "ls-files",
    "--others",
    "--exclude-standard",
    "--",
    skill,
  )
  if (changed || untracked)
    return yield* Effect.fail(
      rejected(
        `The lead checkout's Mephisto skill differs from origin/main. Update to ${mainTip} before dispatch.`,
      ),
    )

  const selection = yield* Option.match(requested, {
    onSome: (value) =>
      Schema.decodeUnknownEffect(Schema.String)(value).pipe(
        Effect.mapError(() => rejected(baseRequired)),
      ),
    onNone: getDefaultBase,
  })
  if (!selection.trim()) return yield* rejected(baseRequired)
  const overrideError = "--allow-base must exactly match the selected branch name"
  if (/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/i.test(selection)) {
    if (Option.isSome(allowBase)) return yield* rejected(overrideError)
    const base = yield* runCommand(
      "git",
      "rev-parse",
      "--revs-only",
      "--no-flags",
      "--end-of-options",
      `${selection.toLowerCase()}^{commit}`,
    )
    if (base !== selection.toLowerCase())
      return yield* Effect.fail(
        rejected(`Base ${selection} is not a local commit. Fetch it or correct the commit SHA.`),
      )
    return { base, branch: Option.none<string>() }
  }

  const { branch, sha } = yield* resolveBranch(selection)
  if (Option.isSome(allowBase) && allowBase.value !== branch) return yield* rejected(overrideError)
  if (branch !== "main" && Option.isNone(allowBase)) {
    const pr = yield* findMergedPullRequest(branch)
    if (Option.isSome(pr))
      return yield* Effect.fail(
        rejected(
          `Base ${branch} already merged into main (${pr.value}). Select a current base, or pass --allow-base ${branch} if the branch still exists and you intend to reuse it.`,
        ),
      )
  }
  let tip = mainTip
  if (branch !== "main") tip = yield* getOriginTip(branch)
  if (Option.isNone(sha))
    return yield* Effect.fail(
      rejected(`Base ${selection} has no local ref. Fetch the branch or pass its full commit SHA.`),
    )
  const base = yield* runCommand(
    "git",
    "rev-parse",
    "--verify",
    "--end-of-options",
    `${sha.value}^{commit}`,
  )
  const behind = yield* runCommand("git", "rev-list", "--count", `${base}..${tip}`)
  if (behind !== "0")
    return yield* Effect.fail(
      rejected(
        `Base ${selection} is behind origin/${branch} by ${behind} commit(s). Fetch and update the selected ref before dispatch.`,
      ),
    )
  return { base, branch: Option.some(branch) }
})
