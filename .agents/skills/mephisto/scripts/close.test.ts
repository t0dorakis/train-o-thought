import { afterEach, describe, expect, test } from "bun:test"
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

// Black-box: spawn the real close script inside a throwaway repo with a fake wt.
// The record has no tab, so close never reaches a Herdr host.
const CLOSE = join(import.meta.dir, "close")
const roots: string[] = []

afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true })
})

const WT = `#!/bin/sh
# Handles only: wt remove <branch> --yes --foreground --no-delete-branch
[ "$1 $3 $4 $5" = "remove --yes --foreground --no-delete-branch" ] || { echo "unexpected wt $*" >&2; exit 9; }
path=$(git worktree list --porcelain | awk -v ref="refs/heads/$2" '/^worktree /{p=substr($0,10)} $0=="branch "ref{print p}')
[ -n "$path" ] || { echo "no worktree for $2" >&2; exit 9; }
git worktree remove "$path"
`

function sandbox() {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "mephisto-close-")))
  roots.push(root)
  const home = join(root, "home")
  const bin = join(root, "bin")
  const repo = join(root, "repo")
  for (const dir of [home, bin, repo]) mkdirSync(dir)
  writeFileSync(join(bin, "wt"), WT)
  chmodSync(join(bin, "wt"), 0o755)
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
  const git = (cwd: string, ...args: string[]) => {
    const result = Bun.spawnSync(["git", ...args], { cwd, env })
    if (result.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${result.stderr}`)
    return result.stdout.toString().trim()
  }
  git(repo, "init", "-q", "-b", "main")
  writeFileSync(join(repo, ".gitignore"), "/.mephisto-proof/\n")
  symlinkSync(".gitignore", join(repo, "tracked-link"))
  git(repo, "add", ".gitignore", "tracked-link")
  git(repo, "commit", "-q", "-m", "init")
  git(repo, "init", "-q", "--bare", join(root, "origin.git"))
  git(repo, "remote", "add", "origin", join(root, "origin.git"))
  git(repo, "push", "-q", "origin", "main")

  // A dispatched worker whose worktree now sits on another branch.
  const name = "worker-1"
  const path = join(root, "wt-worker-1")
  git(repo, "worktree", "add", "-q", "-b", name, path)
  git(path, "switch", "-q", "-c", "side-branch")
  const state = join(repo, ".git", "mephisto")
  mkdirSync(state)
  const recordFile = join(state, `${name}.json`)
  writeFileSync(
    recordFile,
    JSON.stringify({
      host: "terminal",
      workspace: "w1",
      name,
      issue: 7,
      context: "",
      provider: "test",
      path,
      tab: null,
    }),
  )
  return { root, repo, env, name, path, recordFile, git }
}

type Box = ReturnType<typeof sandbox>

async function close(box: Box, ...flags: string[]) {
  const child = Bun.spawn([process.execPath, CLOSE, box.name, ...flags], {
    cwd: box.repo,
    env: box.env,
    stdout: "pipe",
    stderr: "pipe",
  })
  const [stdout, stderr, exitCode] = await Promise.all([
    new Response(child.stdout).text(),
    new Response(child.stderr).text(),
    child.exited,
  ])
  return { stdout, stderr, exitCode }
}

const branchOf = (box: Box) => box.git(box.path, "branch", "--show-current")

describe("close on a worktree that left its branch", () => {
  test("a clean worktree is switched back to its branch and closed", async () => {
    const box = sandbox()

    const result = await close(box)
    expect(result.exitCode, result.stderr).toBe(0)
    expect(JSON.parse(result.stdout)).toMatchObject({
      closed: true,
      name: box.name,
      path: box.path,
      local_branch: "absent",
    })
    expect(existsSync(box.path)).toBe(false)
    expect(box.git(box.repo, "worktree", "list", "--porcelain")).not.toContain(box.path)
    expect(existsSync(box.recordFile)).toBe(false)
    expect(box.git(box.repo, "branch", "--list", box.name)).toBe("")
    const trust = JSON.parse(readFileSync(join(box.env.HOME!, ".pi/agent/trust.json"), "utf8"))
    expect(trust).not.toHaveProperty([box.path])
  }, 60_000)

  test("close preserves proof and unregisters nested worktrees without touching a sibling", async () => {
    const box = sandbox()
    const proof = join(box.path, ".mephisto-proof")
    mkdirSync(proof)
    writeFileSync(join(proof, "receipt.txt"), "acceptance passed\n")
    const baseline = join(proof, 'main "baseline"')
    const deeper = join(baseline, "comparison")
    const visible = join(box.path, "not-ignored")
    const sibling = `${box.path}-other`
    box.git(box.repo, "worktree", "add", "-q", "--detach", baseline, "main")
    box.git(box.repo, "worktree", "add", "-q", "--detach", deeper, "main")
    box.git(box.repo, "worktree", "add", "-q", "-b", "baseline-branch", visible, "main")
    box.git(box.repo, "worktree", "add", "-q", "--detach", sibling, "main")

    const result = await close(box)
    expect(result.exitCode, result.stderr).toBe(0)
    const { proof_archive } = JSON.parse(result.stdout)
    expect(readFileSync(join(proof_archive, "receipt.txt"), "utf8")).toBe("acceptance passed\n")
    expect(existsSync(join(proof_archive, 'main "baseline"', "tracked-link"))).toBe(false)
    expect(existsSync(box.path)).toBe(false)
    expect(existsSync(box.recordFile)).toBe(false)
    const paths = box
      .git(box.repo, "worktree", "list", "--porcelain", "-z")
      .split("\0")
      .filter((entry) => entry.startsWith("worktree "))
    expect(paths).toEqual([`worktree ${box.repo}`, `worktree ${sibling}`])
    expect(existsSync(sibling)).toBe(true)
    expect(box.git(box.repo, "branch", "--list", "baseline-branch")).toContain("baseline-branch")
  }, 60_000)

  test("close does not report an archive for a proof root symlink", async () => {
    const box = sandbox()
    const outside = join(box.root, "outside-proof")
    mkdirSync(outside)
    const receipt = join(outside, "receipt.txt")
    writeFileSync(receipt, "leave intact\n")
    // Without a trailing slash, the ignore rule also matches a symlink.
    writeFileSync(join(box.repo, ".git/info/exclude"), "/.mephisto-proof\n")
    symlinkSync(outside, join(box.path, ".mephisto-proof"))

    const result = await close(box)
    expect(result.exitCode, result.stderr).toBe(0)
    expect(JSON.parse(result.stdout)).toMatchObject({ closed: true, proof_archive: null })
    expect(readFileSync(receipt, "utf8")).toBe("leave intact\n")
  }, 60_000)

  test("close leaves a dirty nested worktree and the worker record intact", async () => {
    const box = sandbox()
    const baseline = join(box.path, "visible-baseline")
    box.git(box.repo, "worktree", "add", "-q", "--detach", baseline, "main")
    const scratch = join(baseline, "scratch.txt")
    writeFileSync(scratch, "uncommitted work\n")

    const result = await close(box)
    expect(result.exitCode).toBe(2)
    expect(result.stderr).toContain("nested worktree has uncommitted files")
    expect(branchOf(box)).toBe("side-branch")
    expect(readFileSync(scratch, "utf8")).toBe("uncommitted work\n")
    expect(existsSync(box.recordFile)).toBe(true)
    expect(box.git(box.repo, "worktree", "list", "--porcelain")).toContain(baseline)
  }, 60_000)

  test("a dirty worktree is refused and keeps its branch", async () => {
    const box = sandbox()
    writeFileSync(join(box.path, "scratch.txt"), "work in progress\n")

    const result = await close(box)
    expect(result.exitCode).toBe(2)
    expect(result.stderr).toContain("worker has uncommitted files")
    expect(branchOf(box)).toBe("side-branch")
    expect(existsSync(box.recordFile)).toBe(true)
  }, 60_000)

  test("a detached worktree is refused", async () => {
    const box = sandbox()
    box.git(box.path, "switch", "-q", "--detach")

    const result = await close(box)
    expect(result.exitCode).toBe(2)
    expect(result.stderr).toContain("detached HEAD")
    expect(existsSync(box.path)).toBe(true)
    expect(existsSync(box.recordFile)).toBe(true)
  }, 60_000)

  test("--dry-run reports the branch restore without switching", async () => {
    const box = sandbox()
    const before = readFileSync(box.recordFile, "utf8")

    const result = await close(box, "--dry-run")
    expect(result.exitCode, result.stderr).toBe(0)
    expect(JSON.parse(result.stdout)).toMatchObject({
      dry_run: true,
      name: box.name,
      restore_branch: true,
    })
    expect(branchOf(box)).toBe("side-branch")
    expect(readFileSync(box.recordFile, "utf8")).toBe(before)
  }, 60_000)
})
