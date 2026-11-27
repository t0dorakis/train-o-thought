import { expect, test } from "bun:test"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

const head = "a".repeat(40)
const oldHead = "b".repeat(40)
const pr = "https://github.com/FunkePublishing/spark-agents/pull/83"
const reviewUrl = `${pr}#pullrequestreview-11`
const replyUrl = `${pr}#issuecomment-23`
const request = (sha = head) => ({
  html_url: `${pr}#issuecomment-22`,
  body: `/helix:brain Ask Brain Dolly for a full review of this PR at head ${sha} with issue #5405 as context; approve with approve_pr on a complete, unheld full pass and report the verdict here.`,
})
const reply = (
  verdict: string,
  login = "spark-helix-agent[bot]",
  reviewed: string | null = head,
) => ({
  user: { login },
  html_url: replyUrl,
  created_at: "2026-11-25T15:01:00Z",
  body: `${verdict}${reviewed ? `\nReviewed head: \`${reviewed}\`.` : ""}\n\nArchitecture: Contained\n\nRequested by reviewer (${request().html_url}).\n\n<!-- helix-brain-reply:github:delivery:receipt -->`,
})
const approval = (sha = head, body = "") => ({
  url: reviewUrl,
  body,
  state: "APPROVED",
  submittedAt: "2026-11-25T15:00:00Z",
  commit: { oid: sha },
  comments: { pageInfo: { hasNextPage: false }, nodes: [] },
})

// Run the user-facing command and real jq projection; no live PR or App writes.
function receipt({
  reviews = [approval()],
  comments = [request(), reply("## ✅ Looks good")],
  repo = "FunkePublishing/spark-agents",
} = {}) {
  const bin = mkdtempSync(join(tmpdir(), "check-proof-"))
  try {
    writeFileSync(
      join(bin, "gh"),
      `#!/bin/sh
case "$1 $2" in
  'api graphql') printf '%s' "$SNAPSHOT" ;;
  'api --paginate') case "$4" in
    */issues/83/comments\\?per_page=100)
      [ "$GH_REPO" = FunkePublishing/spark-agents ] || exit 9
      printf '%s' "$COMMENTS" ;;
    */rules/branches/main|*/pulls/83/files\\?per_page=100) printf '[[]]' ;;
    *) exit 9 ;;
  esac ;;
  'pr view') printf '%s' '${head}' ;;
  *) exit 9 ;;
esac
`,
      { mode: 0o755 },
    )
    const pullRequest = {
      headRefOid: head,
      repository: { nameWithOwner: repo },
      baseRefName: "main",
      closingIssuesReferences: { nodes: [] },
      reviews: { nodes: reviews, pageInfo: { hasPreviousPage: false } },
      commits: { nodes: [{ commit: { oid: head } }] },
    }
    const run = Bun.spawnSync([join(import.meta.dir, "check-proof"), "--repo", repo, "83", head], {
      env: {
        ...process.env,
        PATH: `${bin}:${process.env.PATH}`,
        SNAPSHOT: JSON.stringify({ data: { repository: { pullRequest } } }),
        COMMENTS: JSON.stringify([comments]),
      },
    })
    expect(run.stderr.toString()).toBe("")
    expect(run.exitCode).toBe(0)
    return JSON.parse(run.stdout.toString()).review
  } finally {
    rmSync(bin, { recursive: true, force: true })
  }
}

test("Mephisto sees Brain Dolly's exact-head approval and the verdict in the PR conversation", () => {
  expect(receipt()).toMatchObject({
    status: "passed",
    heading: "## ✅ Looks good",
    architecture: "Contained",
    url: replyUrl,
    approval_url: reviewUrl,
  })
})

test("an approval at the head passes even if the Brain reply did not arrive", () => {
  expect(receipt({ comments: [request()] })).toMatchObject({ status: "passed", url: reviewUrl })
})

test("an earlier-head approval never turns a Brain comment into a pass", () => {
  expect(receipt({ reviews: [approval(oldHead)] })).toMatchObject({ status: "missing" })
})

test("a newer Brain finding at the head is visible even if there was an earlier approval", () => {
  expect(receipt({ comments: [request(), reply("## ❌ Broken worker handoff")] })).toMatchObject({
    status: "failed",
    heading: "## ❌ Broken worker handoff",
    url: replyUrl,
  })
})

test("a Brain reply to an earlier-head request and an impersonated reply cannot supersede the approval", () => {
  for (const comments of [
    [request(oldHead), reply("## ❌ Stale blocker")],
    [request(), reply("## ❌ Spoofed blocker", "not-the-app")],
    [request(), { ...reply("## ❌ Not a Brain reply"), body: "## ❌ Not a Brain reply" }],
  ]) {
    expect(receipt({ comments })).toMatchObject({ status: "passed", url: reviewUrl })
  }
})

test("an edited request cannot move a Brain verdict from the reviewed head to the new head", () => {
  const comments = [request(head), reply("## ❌ Stale blocker", "spark-helix-agent[bot]", oldHead)]
  expect(receipt({ comments })).toMatchObject({ status: "passed", url: reviewUrl })
})

test("the live plain-text incomplete verdict supersedes an earlier approval", () => {
  const comments = [
    request(),
    reply("**Brain Dolly’s verdict: incomplete; no approval was posted.**"),
  ]
  expect(receipt({ comments })).toMatchObject({ status: "missing", url: replyUrl })
})

test("the live plain-text blocked verdict supersedes an earlier approval", () => {
  const comments = [request(), reply("**Brain Dolly’s fresh verdict: blocked; no approval.**")]
  expect(receipt({ comments })).toMatchObject({ status: "failed", url: replyUrl })
})

test("the PR #5836 Changes needed reply surfaces as failed without a GitHub review", () => {
  const verdict = reply(
    `**Changes needed; no GitHub approval was posted.** Brain Dolly found no code or architecture blocker in [Reap adopted children before worker reattach](${pr}) at \`${head}\`. The sole blocker is in the PR description.`,
    undefined,
    null,
  )
  const acknowledgement = {
    ...reply(`Brain Dolly has started the full review at \`${head}\`.`, undefined, null),
    html_url: `${pr}#issuecomment-24`,
    created_at: "2026-11-25T15:02:00Z",
  }
  expect(receipt({ reviews: [], comments: [request(), verdict, acknowledgement] })).toMatchObject({
    status: "failed",
    heading: "Changes needed; no GitHub approval was posted.",
    url: replyUrl,
  })
})

test("a Brain human-decision verdict is visible without a GitHub review", () => {
  expect(
    receipt({ reviews: [], comments: [request(), reply("## 🟡 Needs Mephisto")] }),
  ).toMatchObject({
    status: "human decision",
    url: replyUrl,
  })
})

test("an older Brain reply does not replace a later AgentCore fallback verdict", () => {
  const review = {
    ...approval(head, "## ✅ Fast: findings fixed"),
    submittedAt: "2026-11-25T16:00:00Z",
  }
  expect(
    receipt({ reviews: [review], comments: [request(), reply("## ❌ Broken worker handoff")] }),
  ).toMatchObject({
    status: "passed",
    url: reviewUrl,
  })
})

test("spark-front still reads its AgentCore review without looking up Brain replies", () => {
  expect(
    receipt({
      repo: "FunkePublishing/spark-front",
      reviews: [approval(head, "## ✅ Legacy review")],
    }),
  ).toMatchObject({ status: "passed", heading: "## ✅ Legacy review", url: reviewUrl })
})
