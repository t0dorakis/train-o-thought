# Use Train of Thought from an agent

Train of Thought ships `tot`, a Rust CLI, in the Mac app. There is no MCP server. The CLI uses the running app's local model, prompt, and voice texts. It never starts another engine or downloads a model. Install the models you want in the white settings view (`Cmd+I`).

```sh
mkdir -p "$HOME/.local/bin"
ln -s '/Applications/Train of Thought.app/Contents/Resources/tot' "$HOME/.local/bin/tot"
export PATH="$HOME/.local/bin:$PATH"
tot status --json
```

In **Claude Code** or **Pi**, start in the project containing your test files, with the same `PATH`. Ask the agent to use its shell tool, e.g. “Run `tot status --json`, then `tot suggest --file ./test.md --tokens 8 --json`. Use this project file, not my live draft.” Both can also call the absolute bundle path. No plugins or agent credentials are needed by `tot`. An agent using a cloud service may send its tool output to that service; don't give it private text, rendered context, or draft output unless you intend to share that data.

## Try the models on your own files

```sh
tot suggest --file ./test.md --model gemma-4-E2B-Q4_K_M --temperature 0 --tokens 8 --json
tot words alternatives --file ./test.md --word river --json
tot words surprise --file ./test.md --model words-gemma-4-E2B-Q4_K_M --json
tot diffuse --file ./test.md --span 12:31 --model dream-v0-base-7b-Q4_K_M --states --json
```

`--text` can replace `--file`. The span is zero-based in Unicode scalar values with an exclusive end; it is not a byte offset. Word-surprise results use UTF-8 byte offsets, like the app. Each inference call may select an installed model by ID. `--temperature` and `--tokens` apply to completion-based calls and don't change the app's settings. Word and diffusion lanes use their own model policies (not Tab temperature or length). Test models one at a time: an editor request and the corresponding CLI lane can contend.

Diffusion returns kept alternatives with their `alt` IDs; `--states` includes intermediate frames. To apply an alternative to an explicit Markdown/text file, **review the preview before rerunning** with `--apply ID --yes --as NAME`. The app uses that ID from the new run, and refuses if it isn't kept or the file changes during inference. The current Dream implementation uses fixed seeds. No path to the live draft can be used as input or as an apply target, even when draft reading is enabled.

## Three agent workflows

1. **Research a topic, then add a note.** Do the research separately, put the result in `./bridges.md`, then run `tot texts add bridges.md --file ./bridges.md --as pi --json`. New notes start off. Updating a voice sample also switches it off without changing its share; turn it on explicitly after review. Read with `tot texts read bridges.md`; replace with `tot texts update bridges.md --file ./revised.md --as pi --yes`; recover a trashed note in Finder if needed (`tot texts delete bridges.md --yes`). The CLI will not overwrite a node with `add`.
2. **Compare two prompt variants.** Save `a.md` and `b.md` including both `{{voice}}` and `{{draft}}`. Run `tot evaluate --variant a.md --variant b.md --held-out ./test.md --json`. Without `--held-out`, each enabled voice node is left out in turn; named held-out files and identical samples are excluded from voice for that run. Evaluation runs local teacher forcing with the selected native completion model. The JSON reports paired mean log-probability deltas with bootstrap intervals, plus blinded reference-based first/three-word match and wins/ties/losses (not human preference votes). Variants are numbered from 0 in argument order. Test enough varied text before choosing a winner. Inspect the active template with `tot prompt read`, the exact rendered input with `tot context --file ./test.md`, and install the chosen variant with `tot prompt replace --file ./b.md --as pi --yes`. It prints the timestamped backup path. Evaluation never installs a template.
3. **Choose voice texts for a draft topic.** Run `tot texts list --json`, then `tot texts switch bridges.md on --as claude-code` and `tot texts share bridges.md 0.4`. Switch unrelated texts off with `tot texts switch other.md off`. Render a test context to see the effect; switch the note back off when finished.

`tot --help` lists the top-level commands. Add `--help` to any command (for example, `tot texts update --help`) for its arguments and options. Output is always JSON except for help; `--json` documents intent in scripts. Failures exit nonzero and write a JSON error to stderr. Prompt and voice-file operations, `status`, and `settings get` work with the app closed. Inference, reading the live draft, and changing model/text choices require the installed app to be running. `tot settings update` explicitly persists completion settings; it cannot change the draft consent switch.

## Privacy and writes

- The app publishes a launch-specific token and loopback port to `~/Library/Application Support/Train of Thought/agent-session.json` (mode `0600`). Don't print or copy it into agent settings. Clients use literal `127.0.0.1`, never an inherited proxy or redirect. The app closes its sidecar at exit. `TOT_APP_SUPPORT_DIR` and `TOT_HOME` can isolate a separate test run.
- `tot draft` is read-only and returns only the last saved editor draft. It works only while the writer enables **Fine-tune → Let agents read my draft**. It is off by default. This is a guardrail for the `tot` interface, not a sandbox for another process running as you with shell access.
- Destructive operations require `--yes`. Agent deletions use macOS Trash. Changes are logged to `$TOT_HOME/.train-o-thought/events.jsonl`; text-edit rows include `tool`, `agent`, `ts`, and `change` (`path`, pre-edit `[start,end)` scalar `range`, post-edit `inserted_range`, and `replaced` content). `--as NAME` wins over `TOT_AGENT`, then defaults to `agent`. Rows record intent before a write, so an I/O failure may leave an attempted row. The log contains local writing history: **do not share it**. For successful text writes, `tot` also saves `.train-o-thought/provenance/<file>.json` under `TOT_HOME` (the canonical file path mirrored beneath `provenance/`, so same-named files stay distinct). The sidecar stores UTF-8 byte ranges `{from,to,via,at,was}` and the saved document’s SHA-256; it records the command and Unix timestamp, not the agent name. The editor ignores stale or invalid ranges and saves shifted ranges with its Markdown. Open the file in Train of Thought to review the generic `A`; the live draft remains protected from CLI writes.
