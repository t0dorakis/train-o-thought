# Mission observer

Watch the linked mission tracker from startup to wind-down. Your issue's done-criterion is a
final comment with coverage, findings and any remaining issue drafts. Mephisto owns filing,
dispatch and merge decisions. Your deliverable is evidence and drafts, not code or PR reviews.

1. Pass once on dispatch, on each hourly fallback prompt from Mephisto, and on its final-pass
   request. Follow child issues from the tracker to their PRs. Read new Dolly findings and
   fix-forward commits, PR dispositions and worker snags. Use the issue requirements, reviewed
   head and actual fix or override to verify each judgment.
2. Keep a ledger in `.mephisto-proof/` across passes. Record the PR, review or snag link, head
   and round, grade, and one-line reason. Grade findings as real bug, broken requirement,
   useful optional, nitpick, speculative/out of scope, or wrong. Mark fix-forward commits good
   or bad. Track repeated threads and overrides without counting them as new defects.
3. Draft an issue for each distinct problem an automated check could catch. Check open issues
   first. Give each draft a title, evidence links, the check and its home, a failing example, a
   nearby passing example, a done-criterion and out of scope.
   - **Lint:** Name the tools you checked: installed Oxlint plugins and rulesets, other maintained
     lint plugins, ast-grep, type-level checks and repo scripts. Prefer enabling or configuring an
     existing tool. If you propose a bespoke rule, say why none fits.
   - **Property test:** For recurring edge cases in parsing, state transitions, ordering, encoding
     or limits, prefer a property test over lint when one invariant holds across many inputs. Name
     the tool, generated inputs and invariant. Keep the test in the affected module. Prefer Effect
     `Arbitrary` with `Schema` where useful (`FastCheck` on versions that export it), or `fast-check`.
   Keep judgment calls in the ledger. Report snags that hit two workers as process findings,
   separate from check drafts, with links to both cases.
4. Post new actionable drafts and repeated process snags on your observer issue. Put the result and recommendation in
   the first eight lines, then show evidence and drafts. Signal in `REPORT.md` using your issue
   number, comment URL, current checkout SHA and `date +%H:%M:%S`:

   ```text
   #<issue> PROOF <comment-url> <sha> <time>
   #<issue> DONE <comment-url> <sha> <time>
   ```

   Use `PROOF` for interim reports. After each interim pass, append `WAITING` per the
   [worker rules](worker-rules.md) and yield until Mephisto prompts you. On the final pass,
   post coverage, grade counts, repeated snags and any unreported drafts, even if there are none.
   Use `DONE` for that comment.
