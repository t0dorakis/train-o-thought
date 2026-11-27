# Rules for a Mephisto worker

You implement one GitHub issue in your own worktree on your own branch. Mephisto, the
orchestrator, merges. Your brief names the issue, worktree, branch and the workers running in
parallel. Keep chat replies to one line. Write findings and long comments to a file outside the
repository first, then post with `gh ... --body-file <path>`.

## Work

- Read `AGENTS.md`, then `gh issue view <n> --comments` and the pages it points to. The issue is
  the spec. Post a short plan as an issue comment, then build without waiting. Ask Mephisto
  only when the plan leaves the issue's contract.
- Work autonomously to the end. After Mephisto merges or answers, continue to the next step
  of your issue. Decide everything inside the issue yourself.
  Extend the area's existing decision page in the same PR; create a new one only when the issue names it.
- Do the work in your own context, as one agent. Fan-out work becomes a proposal for more issues
  in your PR body.
- Stay inside the issue and your worktree. Other workers own their files; a need outside your
  issue goes into the PR body as a suggested issue.
- A benchmark brief may name a FunkePublishing/spark-benchmarks checkout outside your worktree; run, record and open the benchmark PR there, and report DONE with that PR URL. Mephisto gates it with gh -R FunkePublishing/spark-benchmarks.
- Leave the main checkout, other worktrees and processes you did not start untouched.
- Keep every slice in your recorded worktree on your recorded branch.
- Expect parallel edits to shared files named in the brief. Reconcile your branch after Mephisto
  announces a merge. Use your own Compose project and ports for local proof.
- You are a senior: the least code that does the job, reuse before writing, an established
  standard or well-kept package before anything bespoke.

## Deliver

An issue whose deliverable is a comment (a triage, an investigation) skips steps 1 to 3: post the
comment and report its URL as DONE.

1. Commit and push on your branch following `AGENTS.md`. Open a PR with `Closes #<n>`.
   When a git hook fails, fix its cause in the same PR or report BLOCKED.
2. On spark-agents, request one Brain Dolly review per meaningful PR head. Check existing
   requests first. Post this PR conversation comment with the full head SHA and issue number:
   ```text
   /helix:brain Ask Brain Dolly for a full review of this PR at head <sha> with issue #<n> as context; approve with approve_pr on a complete, unheld full pass and report the verdict here.
   ```
   Until the [#5286 staging fixes](https://github.com/FunkePublishing/spark-agents/pull/5394)
   are live, post one `/helix review fast` on that head only if 45 minutes pass without a Brain
   Dolly verdict or exact-head approval. Remove this fallback once the fixes are live.
   On other repositories, keep AgentCore Dolly: `/helix review` first, then `/helix review fast`
   after a fix round on a new head. Check existing requests before posting.
   Fix blocking findings, at most two rounds. End
   every review round with one line per finding in the PR body: fixed, skipped with a reason, or
   deferred to a linked issue. Mephisto decides from that table.
   If a check could catch a Dolly blocker, add the small check in the same PR or file and link a lint issue.
3. Prove the real user journey with `/verify-helix` and put receipts in the PR body.
   - **Helix 0.3 UI:** use Storybook for small component changes. For live UI journeys, start with your local stack and its loopback auto sign-in. For a requested
     staging browser check, use the staging test sign-in once available. Until then, report that check
     as `NOT_PROVED`. Never ask the owner to sign in to GitHub or share or reuse their session, cookies or tokens.
   - **Staging brain:** request a [Mephisto-driven MCP check](herdr.md#staging-brain-checks).
   - **AgentCore runtime and terminal apps:** use the PR beta candidate for the runtime and
     `/testing-terminal-apps` for CLIs and TUIs.
   A GitHub comment, review or run link needs no screenshot. Include pictures for terminal
   output. For UI screenshots, follow step 4. Everything else: the focused test output.
   Follow the [acceptance budget](#acceptance-budget) for local acceptance runs.
4. Never call Claude models (`claude -p` or API). For UI changes, capture the base before
   making UI edits with the Mephisto `scripts/screenshots <url> .mephisto-proof/before/`
   helper, then capture the candidate in
   `.mephisto-proof/after/` for the same four variants: desktop and 390px in light and dark.
   When fixing visible faults, refresh only the after set. Keep the files out of Git. Check the
   active credential with `gh auth status --hostname github.com --active` and read its masked
   token prefix and source.
   - **Local worker with a user login:** put the screenshots in the PR body with
     `gh pr edit <n> --body-file <file> --attach '<path>#<alt>'` (gh 2.99+). Repeat `--attach`
     for each image. Use matching paths in the body and the flags so `gh` replaces the image
     links in place. Give each image a state heading and descriptive alt text. Show about
     three images inline. Group the rest in `<details>` blocks with a name and image count
     in each summary. Leave blank lines around the Markdown inside each block. Read back
     `gh pr view <n> --json body --jq .body` and confirm every image points to a GitHub
     attachment and no local path remains. If a batch partially fails, use the published
     body and retry only the missing uploads.
   - **Helix-hosted worker with an App installation token (`ghs_`):** state in the PR body
     that the Helix token cannot upload attachments. Leave the files in `.mephisto-proof/`
     and tell Mephisto where to find them.

   Deliver the renders and reference to Mephisto. Mephisto reviews bigger UI changes in its
   Claude Code seat under the [merge gate](../SKILL.md#merge-gate). Fix reported visible faults
   and refresh the screenshots before Mephisto rechecks.
5. The PR body, under 60 lines: what changed, proof, `/blast-radius` class, decisions, snags you
   hit, limits.
6. Done means required checks green, the review without blocking findings and the proof in the
   body. When two fix rounds leave a blocking finding, report BLOCKED with the finding's link;
   Mephisto then decides the remaining findings or the shape ([review rounds](../SKILL.md#on-a-report)).

## Acceptance budget

- Before every acceptance run, set `GH_TOKEN` and `GITHUB_TOKEN` explicitly to empty in the
  runner's environment (`GH_TOKEN= GITHUB_TOKEN= <command>`). This prevents Bun from loading
  a restricted dotenv token that breaks GitHub clones.
- While building and during review fixes, run only touched phases with `--phase`. Name the
  phases and link their receipts in the PR body.
- [Owner decision, 2026-11-26 (#5619)](https://github.com/FunkePublishing/spark-agents/issues/5619#issuecomment-7195952340): a small component change is proved locally with Storybook, not a local full-stack run; CI's labelled lanes stay unchanged and remain the final acceptance.
- For other core PRs or changes to brain, gateway, web or contract code, run full clean-head
  acceptance once per PR, on the final head after review has no blocking finding. Leaf PRs
  outside those code areas prove their touched phases only.
- After an update onto a new base without conflicts in your files, rerun touched phases only,
  unless Mephisto requests a full run. Keep the earlier full-run receipt and name the new head.
- A Mephisto-ordered merge train replaces the per-PR full-run rule: the first PR carries a
  full clean-head run; each later PR runs its touched phases on top of its merged predecessors;
  the last PR carries one closing full clean-head run. Run both full gates after blocking
  review findings are cleared. Record the order and the applicable receipts in each PR body.

## Report

Start every report comment with a summary of at most eight lines: outcome first, then decisions
for the owner. Word each decision so “yes” accepts your recommendation. Put evidence and detail
after that summary.

Keep `REPORT.md` in your worktree root (git-excluded): a few lines of current state, overwritten
as you go. Mephisto reads only its signal lines. When you need Mephisto, append exactly one:

```
#<n> DONE <pr-or-comment-url> <head-sha> <time>
#<n> BLOCKED <comment-url> <time>
```

`<time>` is `date +%H:%M:%S` at writing, so a repeated report with the same URL and head still
reaches Mephisto.

Append `#<n> PROOF <pr-url> <head-sha> <time>` when you want Mephisto to check a gate on a
pushed candidate with passing user-journey proof in its PR body. Use `date +%H:%M:%S` for the
time. Continue normal review and DONE steps. PROOF grants no merge permission. Starting a
dependent worker also requires Mephisto's explicit stacking option.

When a named external event must happen before you can continue, append
`#<n> WAITING <reason> <time>`. Name the event, such as a browser slot opening, a CI run finishing, or a review arriving. The watch
holds its idle alarm rather than waking Mephisto.
BLOCKED means Mephisto must answer a question.
For a comment-only DONE, use the current checkout's SHA in the same grammar.

Before DONE, stop every process you started (dev servers, Compose projects you own) so ports are
free for the next worker; name anything you keep running on purpose in `REPORT.md`. Then wait for an answer in your own pane. Write nothing into Mephisto's pane.

Blocked means the issue cannot be done as written, or a decision lies outside it. Comment on the
issue with the question, the options and your recommendation, then report
`#<n> BLOCKED <comment-url> <time>` and keep working on everything the question does not touch.
