# Train of Thought: agent guide

A personal Mac writing app. It shows grey inline suggestions in the writer's own voice from local models; Tab accepts them.

## Map

- `app/`: the editor, Rust on Rune (github.com/anomalyco/rune). `DESIGN.md` specifies every visible and audible behaviour.
- `engine-rs/`: the suggestion engine, Rust. It owns model choice, prompt shape and worker lifecycle. `engine-rs/README.md` covers private ports, configuration and tools.
- `engine/`: the source launcher and pinned GGUF catalog.
- `scripts/release`: build a macOS DMG and checksum; `site/` links to the latest published GitHub release.
- `docs/seam.md`: the HTTP contract between app and engine. Change it only on purpose, in both sides and that file in the same commit.
- `PRODUCT.md`, `VISION.md`, `ARCHITECTURE.md`: read before changing what the app does or how the parts fit.
- `docs/research/`: dated evidence, not instructions.
- `models/`: local weights in the main checkout, ignored by Git.

## Verify

The `verify` skill (`.agents/skills/verify/SKILL.md`) maps the paths a change touches to the checks that prove it, and its `features/` map shows how to drive each feature headless. Run those checks before every push.
Keep the skill current with `maintain-verification-skill`; `create-verification-skill` generated it.

## Rune

- Every Rune line in `app/Cargo.toml` (`rune` and each `[patch.crates-io]` entry) carries the same URL and the same full `dev` rev.
- Rune is pre-release: read its source and examples before using an API. Read-only checkout: `~/dev/_scratch/rune`.

## Rules

- Smallest working version first.
- Conventional Commits with a scope: `feat(app): ...`.
- Model weights, `.env` files and tokens stay out of Git.
