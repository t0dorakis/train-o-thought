import { afterEach, describe, expect, test } from "bun:test"
import { chmodSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

// Black-box: spawn the real watch script inside a throwaway repo with a fake herdr.
const WATCH = join(import.meta.dir, "watch")
const roots: string[] = []

afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true })
})

function sandbox() {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "mephisto-watch-")))
  roots.push(root)
  const home = join(root, "home")
  const bin = join(root, "bin")
  const repo = join(root, "repo")
  for (const dir of [home, bin, repo]) mkdirSync(dir)
  const env: Record<string, string> = {}
  for (const [key, value] of Object.entries(process.env)) {
    if (value === undefined || key.startsWith("GIT_") || /^(GH|GITHUB)_/.test(key)) continue
    env[key] = value
  }
  Object.assign(env, {
    HOME: home,
    PATH: `${bin}:${process.env.PATH}`,
    GIT_AUTHOR_NAME: "Test",
    GIT_AUTHOR_EMAIL: "test@example.com",
    GIT_COMMITTER_NAME: "Test",
    GIT_COMMITTER_EMAIL: "test@example.com",
  })
  const git = (...args: string[]) => {
    const result = Bun.spawnSync(["git", ...args], { cwd: repo, env })
    if (result.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${result.stderr}`)
    return result.stdout.toString().trim()
  }
  git("init", "-q", "-b", "main")
  git("commit", "-q", "--allow-empty", "-m", "init")
  git("init", "-q", "--bare", join(root, "origin.git"))
  git("remote", "add", "origin", join(root, "origin.git"))
  const state = join(repo, ".git", "mephisto")
  mkdirSync(state)
  const mission = join(root, "mission.json")
  writeFileSync(
    mission,
    JSON.stringify({
      host: "terminal",
      workspace: "w1",
      provider: "test",
      thinking: "low",
      context: "",
    }),
  )
  return { root, repo, bin, env, state, mission }
}

type Box = ReturnType<typeof sandbox>

function record(box: Box, name: string, issue: number, tab: string) {
  const path = join(box.root, `wt-${name}`)
  mkdirSync(path)
  const worker = {
    host: "terminal",
    workspace: "w1",
    name,
    issue,
    context: "",
    provider: "test",
    path,
    tab,
    pane: `p-${name}`,
  }
  writeFileSync(join(box.state, `${name}.json`), JSON.stringify(worker))
  return worker
}

// Fake herdr: `herdr agent list` reports the given live agents.
function herdr(
  box: Box,
  workers: ReturnType<typeof record>[],
  kind = "pi",
  status: (name: string) => string = () => "working",
) {
  const agents = workers.map((worker) => ({
    name: worker.name,
    tab_id: worker.tab,
    workspace_id: "w1",
    cwd: worker.path,
    agent: kind,
    agent_status: status(worker.name),
    interactive_ready: true,
    pane_id: worker.pane,
    state_change_seq: 1,
  }))
  const output = join(box.bin, "agents.json")
  writeFileSync(output, JSON.stringify({ result: { agents } }))
  const script = join(box.bin, "herdr")
  writeFileSync(
    script,
    `#!/bin/sh\n[ "$1 $2" = "agent list" ] || { echo "unexpected herdr $*" >&2; exit 9; }\ncat '${output}'\n`,
  )
  chmodSync(script, 0o755)
}

// Runs one watch pass: waits for the first output line, then stops the watch.
// The watch finishes its current pass before honoring SIGTERM, so stdout holds the whole pass.
async function watchOnce(box: Box, args: string[] = []) {
  const child = Bun.spawn([process.execPath, WATCH, "--mission", box.mission, ...args], {
    cwd: box.repo,
    env: box.env,
    stdout: "pipe",
    stderr: "pipe",
  })
  const reader = child.stdout.getReader()
  let text = ""
  const timeout = Bun.sleep(15_000).then(() => null)
  while (!text.includes("\n")) {
    const chunk = await Promise.race([reader.read(), timeout])
    if (!chunk || chunk.done) break
    text += new TextDecoder().decode(chunk.value)
  }
  child.kill("SIGTERM")
  for (;;) {
    const chunk = await reader.read()
    if (chunk.done) break
    text += new TextDecoder().decode(chunk.value)
  }
  const exitCode = await child.exited
  const stderr = await new Response(child.stderr).text()
  return {
    exitCode,
    stderr,
    lines: text
      .split("\n")
      .filter(Boolean)
      .map((line) => JSON.parse(line)),
  }
}

describe("watch missing alarm", () => {
  test("reports a recorded worker whose agent is gone once, and never a worker whose agent is live", async () => {
    const box = sandbox()
    const live = record(box, "live-worker", 11, "tab-live")
    record(box, "gone-worker", 22, "tab-gone")
    herdr(box, [live])

    const first = await watchOnce(box)
    expect(first.stderr).toBe("")
    expect(first.exitCode).toBe(0)
    expect(first.lines).toEqual([{ type: "missing", worker: "gone-worker", issue: 22 }])

    // A restarted watch with the same mission file must not repeat the alarm.
    // A newly missing worker proves the second pass ran before it was stopped.
    record(box, "later-worker", 33, "tab-later")
    const second = await watchOnce(box)
    expect(second.stderr).toBe("")
    expect(second.exitCode).toBe(0)
    expect(second.lines).toEqual([{ type: "missing", worker: "later-worker", issue: 33 }])
  }, 60_000)

  test("reports a recorded worker whose terminal is live but no longer runs Pi", async () => {
    const box = sandbox()
    const shell = record(box, "shell-worker", 44, "tab-shell")
    herdr(box, [shell], "shell")

    const pass = await watchOnce(box)
    expect(pass.stderr).toBe("")
    expect(pass.exitCode).toBe(0)
    expect(pass.lines).toEqual([{ type: "missing", worker: "shell-worker", issue: 44 }])
  }, 60_000)

  test("stays silent about missing workers while a lifecycle lock exists", async () => {
    const box = sandbox()
    const live = record(box, "live-worker", 11, "tab-live")
    record(box, "gone-worker", 22, "tab-gone")
    herdr(box, [live])
    mkdirSync(join(box.state, "lifecycle.lock"))
    // The live worker's report is delivered after the missing check, so it marks a finished pass.
    const report = "#11 DONE https://example.com/pull/1 abc123 12:00:00"
    writeFileSync(join(live.path, "REPORT.md"), `${report}\n`)

    const pass = await watchOnce(box)
    expect(pass.stderr).toBe("")
    expect(pass.exitCode).toBe(0)
    expect(pass.lines).toEqual([{ type: "report", worker: "live-worker", report }])
  }, 60_000)
})

// User action: Mephisto parks a worker or a worker writes WAITING while it waits on purpose.
// Outcome: the idle alarm fires only for a worker that stalled silently.
// Regression: parked and waiting workers raised an idle alarm every cycle (#4993).
describe("watch idle alarm", () => {
  const PARK = join(import.meta.dir, "park")
  // The last worker is busy and reports DONE, so its line marks the end of one pass.
  function crew(box: Box, idle: ReturnType<typeof record>[]) {
    const marker = record(box, "marker", 99, "tab-marker")
    const report = "#99 DONE https://example.com/pull/9 abc123 12:00:00"
    writeFileSync(join(marker.path, "REPORT.md"), `${report}\n`)
    herdr(box, [...idle, marker], "pi", (name) => (name === "marker" ? "working" : "idle"))
    return { type: "report", worker: "marker", report }
  }

  test("alarms for a silent idle worker", async () => {
    const box = sandbox()
    const silent = record(box, "silent", 11, "tab-silent")
    const end = crew(box, [silent])

    const pass = await watchOnce(box, ["--idle-after", "0"])
    expect(pass.stderr).toBe("")
    expect(pass.lines).toEqual([
      { type: "idle", worker: "silent", issue: 11, idle_seconds: 0 },
      end,
    ])
  }, 60_000)

  test("stays silent for a worker whose latest signal is WAITING", async () => {
    const box = sandbox()
    const waiting = record(box, "waiting", 12, "tab-waiting")
    const line = "#12 WAITING owner decision on https://example.com/issues/1#c2 12:01:00"
    writeFileSync(join(waiting.path, "REPORT.md"), `state: waiting\n${line}\n`)
    const end = crew(box, [waiting])

    const pass = await watchOnce(box, ["--idle-after", "0"])
    expect(pass.stderr).toBe("")
    expect(pass.lines).toEqual([end])
  }, 60_000)

  test("alarms again once a later signal replaces WAITING", async () => {
    const box = sandbox()
    const worker = record(box, "resumed", 13, "tab-resumed")
    const waiting = "#13 WAITING ci 12:01:00"
    const proof = "#13 PROOF https://example.com/pull/3 def456 12:05:00"
    writeFileSync(join(worker.path, "REPORT.md"), `${waiting}\n${proof}\n`)
    const end = crew(box, [worker])

    const pass = await watchOnce(box, ["--idle-after", "0"])
    expect(pass.lines).toEqual([
      { type: "report", worker: "resumed", report: proof },
      { type: "idle", worker: "resumed", issue: 13, idle_seconds: 0 },
      end,
    ])
  }, 60_000)

  test("alarms again when the worker resumed after WAITING and then went silent", async () => {
    const box = sandbox()
    const worker = record(box, "handed-back", 15, "tab-handed-back")
    writeFileSync(join(worker.path, "REPORT.md"), "#15 WAITING ci 12:01:00\n")
    const marker = record(box, "marker", 99, "tab-marker")
    const report = "#99 DONE https://example.com/pull/9 abc123 12:00:00"
    writeFileSync(join(marker.path, "REPORT.md"), `${report}\n`)
    herdr(box, [worker, marker], "pi", () => "working")
    const busy = await watchOnce(box, ["--idle-after", "0"])
    expect(busy.lines).toEqual([{ type: "report", worker: "marker", report }])

    herdr(box, [worker, marker], "pi", (name) => (name === "marker" ? "working" : "idle"))
    const silent = await watchOnce(box, ["--idle-after", "0"])
    expect(silent.lines).toEqual([
      { type: "idle", worker: "handed-back", issue: 15, idle_seconds: 0 },
    ])
  }, 60_000)

  test("stays silent for a parked worker until it is unparked", async () => {
    const box = sandbox()
    const parked = record(box, "parked", 14, "tab-parked")
    const end = crew(box, [parked])
    const park = (...args: string[]) =>
      Bun.spawnSync([process.execPath, PARK, ...args], { cwd: box.repo, env: box.env })

    expect(park("parked").exitCode).toBe(0)
    const quiet = await watchOnce(box, ["--idle-after", "0"])
    expect(quiet.stderr).toBe("")
    expect(quiet.lines).toEqual([end])

    expect(park("--off", "parked").exitCode).toBe(0)
    const loud = await watchOnce(box, ["--idle-after", "0"])
    expect(loud.lines).toEqual([{ type: "idle", worker: "parked", issue: 14, idle_seconds: 0 }])
  }, 60_000)

  test("park rejects an unknown flag as invalid input", () => {
    const box = sandbox()
    record(box, "flagged", 16, "tab-flagged")
    const result = Bun.spawnSync([process.execPath, PARK, "--bogus", "flagged"], {
      cwd: box.repo,
      env: box.env,
    })
    expect(result.exitCode).toBe(2)
  })

  test("park refuses a worker without a dispatch record", () => {
    const box = sandbox()
    const result = Bun.spawnSync([process.execPath, PARK, "nobody"], {
      cwd: box.repo,
      env: box.env,
    })
    expect(result.exitCode).toBe(2)
  })
})

// User action: Mephisto dispatches a Claude Code worker with dispatch --agent claude.
// Outcome: the watch delivers its reports like a Pi worker's, and flags it missing when its
// terminal no longer runs Claude Code. Regression: #4900's Claude worker needed a private watcher (#4992).
describe("watch Claude Code workers", () => {
  test("delivers a Claude Code worker's report and never calls it missing", async () => {
    const box = sandbox()
    const claude = record(box, "claude-worker", 55, "tab-claude")
    writeFileSync(
      join(box.state, "claude-worker.json"),
      JSON.stringify({ ...claude, agent: "claude" }),
    )
    const report = "#55 DONE https://example.com/pull/5 abc123 12:00:00"
    writeFileSync(join(claude.path, "REPORT.md"), `${report}\n`)
    herdr(box, [claude], "claude")

    const pass = await watchOnce(box)
    expect(pass.stderr).toBe("")
    expect(pass.lines).toEqual([{ type: "report", worker: "claude-worker", report }])
  }, 60_000)

  test("reports a Claude Code worker whose terminal runs Pi instead as missing", async () => {
    const box = sandbox()
    const claude = record(box, "claude-gone", 56, "tab-claude-gone")
    writeFileSync(
      join(box.state, "claude-gone.json"),
      JSON.stringify({ ...claude, agent: "claude" }),
    )
    herdr(box, [claude], "pi")

    const pass = await watchOnce(box)
    expect(pass.lines).toEqual([{ type: "missing", worker: "claude-gone", issue: 56 }])
  }, 60_000)
})
