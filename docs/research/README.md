# Research notes

These notes record evidence and decisions at the time of each study. For current setup and verification, use the [README](../../README.md) and the [verification skill](../../.agents/skills/verify/SKILL.md).

The [old experiment tree][archive] is preserved in Git, including raw measurements:

- **Diffusion harness:** early model and interaction comparison. The product uses Dream in the native engine; see [Dream on Metal](2026-11-30-dream-hill-climb.md).
- **PMetal trial:** failed to load Gemma 4 E2B with double-wide MLPs and did not support LFM2.5. See [the backend decision](2026-11-29-no-python.md).
- **Voice-prompt scorer:** recorded a prompt-only comparison on the previous runtime. See [the results](2026-11-29-voice-prompting.md) and use the engine’s `bench` or `compare` for a current run.
- **Rust inference prototype:** already removed after the native backend landed; the [backend decision](2026-11-29-no-python.md) links to its original revision.

[archive]: https://github.com/t0dorakis/train-o-thought/tree/f23da57c19f508071119f4a7164e70786d7bf2d3/experiments
