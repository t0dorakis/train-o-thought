# Mission options

Mephisto chooses these options per mission and records each choice on the tracker. Otherwise,
workers wait for dependency merges and every PR follows the normal merge gate.

Dispatch defaults to `gpt-6.2-sol` unless the mission selects a model; use `dispatch --model gpt-6.2-astra` for a strategic issue. Restart uses the mission's current model.

## Reuse a merged base deliberately

Choose a current base by default. If a mission deliberately continues on a branch that already
merged into `main`, pass `dispatch --allow-base <branch>` on each dispatch. Use the exact branch
name without its ref namespace in the override. For example, `--base origin/topic` takes
`--allow-base topic`, while `--base refs/heads/origin/topic` takes `--allow-base origin/topic`
because `origin/topic` is the literal local branch name. The override skips only the merged-PR
check. The lead skill must still match `origin/main`, and the named base must not be behind its
origin tip.

## Stack on passing proof

Use only on a topic branch when review wait dominates, such as a spike. A topic branch alone
is not enough: keep serial execution until the mission supplies evidence of review delay. Name the mission target
branch and the stacking choice in both issues and briefs. A worker may report PROOF after it
pushes its candidate and records passing user-journey proof for that head in the PR body.

On PROOF, check the remote head against the signal and its proof. Start the dependent worker
from that pushed branch and record the parent PR and head in its issue. Fetch the parent commit
and pass `dispatch --base <recorded-parent-head> <issue> <name> "<extra line>"`. Dispatch records
the resolved SHA and checks ancestry before starting Pi. Set the dependent PR's base to the
parent branch until the parent merges. The parent
worker continues its review and DONE steps. PROOF grants no merge or cleanup permission.

After the parent's squash merge, the dependent worker rebases only its own commits onto the
mission target (`git rebase --onto <target> <recorded-parent-head>`), retargets its PR, pushes,
and reruns proof and review for the new head. Coordinate this before closing the parent worker.
A changed parent head invalidates the earlier dependency proof; reconcile it before proceeding.
Code retains the normal merge gate throughout.

## Split by layer

Use when two halves live in different folders, each half can prove its own behavior, and their
shared contract is small enough to pin in both issues. Name file ownership and the identical
contract in each issue before dispatch. Contract changes still require the existing human
approval; this option grants no authority to change one. Keep one worker when either half
cannot prove itself independently or the contract remains unsettled.

## Early playtest

Use when the product runs locally and the human wants to try it during the mission. After the
first passing proof, start a separate local playtest from the proved candidate. Record its
candidate, URL, process/worktree ownership and exact stop command on the tracker. Keep it
separate from worker-owned processes so worker cleanup cannot stop the human's session.
Stop it at wind-down and record cleanup on the tracker.

## Research and analysis without a review round

Use only for research and analysis pages targeting the mission's topic branch. Record the
choice in their issue and brief so the worker skips the review request. Require passing worker
wiki lint on the pushed head and a PR that stays inside its issue. Mephisto checks those receipts
and merges without the review round. Mixed code-and-document PRs keep the full code gate.
Main-targeted PRs keep the normal gate. This option grants no permission to change an ADR.
