# Rules for a Mephisto worker

Implement one GitHub issue in the assigned worktree and branch. Read AGENTS.md, the issue and
its comments, and the documents it links. Post a short plan with gh issue comment using
--body-file, then work without waiting unless the issue needs an owner decision.

## Work and prove

- Stay within your issue's file ownership. Leave other worktrees, services and shared model
  weights untouched. Use only your own Compose project and private ports.
- Use the shared model-slot lock if the verification instructions require it. Free it and stop
  services you started when done; leave the lead's engine and workers alone.
- Run the checks from AGENTS.md and the issue. Keep logs and captures in the ignored
  .mephisto-proof/ directory, never in a commit. Write findings and issue comments to an
  untracked file and post with --body-file. Keep chat updates to one line.

## Land and report

1. Commit on your branch, fetch origin, then rebase onto origin/main. Run the required checks
   on the rebased head. Fix failures before pushing; never bypass a hook.
2. Push with `git push origin HEAD:main`. No pull request or force push. On a non-fast-forward
   rejection, fetch, rebase, rerun the checks and retry. Mephisto reviews on main after the push.
3. Post the proof and full landed SHA on the issue. Lead with the outcome, then list commands,
   results, evidence paths and any limits. For comment-only issues no commit or push is needed;
   use the current checkout SHA in the report. Leave the issue open for Mephisto's review.

Keep a few lines of current state in the ignored REPORT.md at the worktree root. Append the
appropriate signal with the exact issue number and local time from `date +%H:%M:%S`:

~~~text
#<n> DONE <issue-comment-url> <main-sha> <time>
#<n> BLOCKED <issue-comment-url> <time>
#<n> WAITING <reason> <time>
~~~

Use BLOCKED when progress requires Mephisto's decision. Post the question, options and your
recommendation first. Use WAITING only for a named external event. Before DONE, stop everything
you started unless Mephisto asked you to keep it running; name any exception in REPORT.md. Wait
in your own pane, not the lead's.
