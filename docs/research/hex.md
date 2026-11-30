# Hex: what Train of Thought can simplify

> Status 2026-11-30: #39–#44 landed ready-to-load artifacts, the native sidecar and the offline-first DMG. Read the top-level README for current install instructions.

**Recommendation.** Copy Hex's *delivery boundary*, not its speech stack: ship a native app without model weights, and install pinned, inference-ready artifacts without converting them on the writer's Mac. We already have a registry and verified transfers; simplify those rather than replace them.

- **First:** publish ready-to-load checkpoints where redistribution permits. Remove install-time conversion once every supported catalog entry has an equivalent artifact. Keep artifact verification and the existing local-model escape hatch.
- **Next:** show one recommended model and one clear setup action. Keep editing available offline or while setup runs. Make the installed and active states distinct; a failed switch should leave the old model selected.
- **Then:** remove the bundle's Python bootstrap after native workers pass [#36](https://github.com/t0dorakis/train-o-thought/issues/36)'s text-inference gates. Keep the engine process boundary until there is evidence that dropping it is worth the loss of crash isolation.
- **For distribution:** keep a small macOS release path with a verifiable, optionally signed artifact. Don't build Hex's updater, release service, or platform matrix for a personal editor.

**Evidence scope.** Source inspection of [anomalyco/hex at `4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce` (2026-11-29)][hex], the head of `dev` when inspected. Desktop is the comparison; mobile is noted where it uses different inference. This is not a claim about an older release binary. Hex was not built or run, no weights were fetched, and no latency or memory measurements are repeated here. [#36](https://github.com/t0dorakis/train-o-thought/issues/36) owns native text-backend selection and measurements.

## Repository and runtime boundaries

| Area | What lives there |
|---|---|
| Desktop Rust | The root [`Cargo.toml`][cargo] builds `hex`; only `crates/console` and `crates/router` are explicit workspace members. [`src/main.rs`][main] chooses the OS host/CLI; [`src/macos_rune.rs`][mac] hosts Rune, AppKit lifecycle and workers; [`src/rune_ui.rs`][ui] contains shared window UI. `src/recognition/` orchestrates dictation and output; [`src/transcription/engine.rs`][engine] owns transcription scheduling and model work. Linux and Windows have their own `src/linux/` and `src/windows/` hosts. |
| Leaf crates | [`crates/capture`][capture] is `scrawl-capture`, the cross-platform capture interface and helper integration; [`crates/capture-core`][capture-core] wraps ScreenCaptureKit recording and manifests. [`crates/router`][router] routes captures/dictation to external OpenCode sessions. [`crates/console`][console] is Windows's `hex.com` console entry point beside GUI `hex.exe`. None is a Python inference service. |
| Swift / Objective-C | [`build.rs`][build] compiles Swift bridge objects into the macOS executable, including Speech, Foundation Models (weak-linked), Core ML cleanup, voice processing, meeting audio import and EventKit. Objective-C handles the native permissions guide and voice-processing guard. The separately built Swift [`scrawl-helper`][helper] is for capture and related OS operations, not the core desktop ASR runtime. `ios/` is a separate Swift app/keyboard/widgets project; `android/` is Kotlin/Compose plus native JNI. |
| GPU code | [`src/rune_hud.wgsl`][hud] draws the dictation HUD; [`src/rune_ui/onboarding_kit/fireworks.wgsl`][fireworks] is a UI effect. Rune/wgpu drives the UI (Metal on Mac). Speech computation comes from linked C/C++ in `transcribe.cpp`/ggml, with its own Metal or Vulkan backends. The WGSL UI is not the model runtime, and Swift is not an MLX Swift sidecar. |

## Model management

**Catalog and provenance.** [`src/transcription/definitions.rs`][definitions] embeds a typed Rust `MODELS` table. Each entry has a stable ID, presentation name, runtime, supported languages, hint/detection and streaming capabilities, and display metrics when known. [`src/transcription/artifacts.rs`][artifacts] supplies each native entry's repo, pinned revision, filename, byte count, SHA-256, architecture/variant and optional distinct local filename. The download URL is `https://huggingface.co/{repository}/resolve/{revision}/{filename}`. Most conversions are under `handy-computer`, but Hex also uses repositories such as `TalkMate`, `adolan`, `reomar15`, `KBLab` and `NbAiLab`. Speech weights do not come from Hex's app-release CDN, and desktop does not convert them on install.

**How many share the interface?** At this pin, 19 downloadable speech entries, across seven architecture strings, share the native artifact manager and `Transcriber` path. The twentieth definition, Apple Speech, is retained for persisted-selection migration and excluded from the active desktop picker; it is not a twentieth download. Silero VAD is an optional artifact using the same transfer machinery but not a transcription choice. Cleanup has its own artifact and loader. Imports merge into the registry as owned definitions; [`src/transcription/custom_models.rs`][custom] stores per-import JSON with name, format, languages, size, digest and provenance (and an external path for an in-place file). [`src/transcription/found_models.rs`][found] discovers compatible HF-cache files and can adopt them without copying them. This is not an arbitrary remote model manifest.

**Download and readiness.** [`src/net/download.rs`][download] resumes by `.partial` file length using HTTPS 8 MiB range requests, verifies the start offset on `206`, and restarts from zero on `200`. It reuses HF's redirected signed URL and retries through the original on failure. Downloads report bytes and support cancellation. [`src/transcription/models.rs`][models] locks transfers across processes, checks exact size and SHA-256, syncs and renames verified bytes into place, and saves a verification receipt (digest, size and file identity metadata). A cheap installed check is not proof of verification; a changed file invalidates the receipt. Failed/canceled transfers can leave resumable bytes, while a bad completed partial is discarded. [`src/transcription/preparation.rs`][prepare] separates downloading, verifying, and loading. One worker keeps only the latest pending choice; on macOS it probes that the selection loads before the host commits it, whereas Windows/Linux load when the listener restarts for the new selection.

**Storage and controls.** [`src/app_paths.rs`][paths] puts managed files in `~/Library/Application Support/hex/models` on macOS (`hex-test` for the test app), `~/.local/share/hex/models` by default on Linux and `%LOCALAPPDATA%\hex\models` on Windows, with an application-support override. [`src/rune_ui/picker.rs`][picker] and [`src/rune_ui/picker/list.rs`][picker-list] show recommendations, which model is active, size/download state, and transfer or load errors. Confirmed **Delete** is for managed downloads not in use; **Forget** drops a registration for a file in another cache without deleting that file. [`src/rune_ui/model_import.rs`][import-ui] handles custom models. The file named `src/rune_ui/models.rs` is instead the external OpenCode model picker.

## Inference: what actually removes Python

[`Cargo.toml`][cargo] pins both `transcribe-cpp` and `transcribe-cpp-sys` to [`762cd9f…`][transcribe]. Rust calls the C/C++ library **in process**, not via HTTP, Python or a separate speech binary. [`src/transcription.rs`][transcription], [`src/transcription/local_transcriber.rs`][local] and [`src/transcription/gguf_session.rs`][session] validate model metadata, choose a device, hold the loaded model across runs and make native sessions around decode runs or streams. A streaming entry must also pass a GPU load/stream probe; otherwise it can use whole-clip processing. On Apple silicon the GPU path is ggml Metal; Linux and x64 Windows enable Vulkan, with CPU paths/fallbacks. ONNX Parakeet in [`src/transcription/benchmark.rs`][benchmark] is optional via `onnx-benchmark`, not the production backend.

| Desktop speech family (entries) | Runtime and artifact |
|---|---|
| `parakeet` (9): Unified English, v2, v3, Orukeet, Fluid Speech Pro, both Underdog Bark 3 variants, Ultra, Nemotron 3.5 | `transcribe.cpp`, pinned Q8_0 GGUF. These are model variants under a shared architecture ID, not nine deployment stacks. |
| `whisper` (4): large-v3-turbo, Ivrit turbo, NB medium, KB medium | Same `transcribe.cpp` path; the turbos are Q8_0 GGUF and the medium variants are legacy whisper.cpp `ggml-model-q5_0.bin` artifacts. Hex assigns distinct local filenames, not separate inferencing APIs. |
| `qwen3_asr` (2): Qwen3-ASR and QwenCleo-ASR | Same native runtime, Q8_0 GGUF. Qwen ASR here is not a general text completion backend. |
| `sensevoice`, `cohere_asr`, `gigaam`, `granite_speech5_ctc` (1 each) | Same native runtime, Q8_0 GGUF. Per-model capabilities and selection live in the catalog. |
| Apple Speech (migration only) | Linked Swift bridge to system Speech ([`src/apple_speech.swift`][apple-speech]); no app-managed checkpoint in the picker. |

Other features do not change that result: [Silero VAD][vad] is CPU native. The optional English cleanup tagger is separate from speech: its [v1 artifact][tagger] is a BERT-derived Core ML package from a GitHub Release, compiled/loaded with [Swift/Core ML][coreml] on macOS. The [v2 CPU runner][cleanup-onnx] on Linux/Windows uses `tract-onnx` (INT8 weights preferred, FP32 fallback), distinct from the optional ONNX ASR benchmark. Core ML compilation is not speech-weight quantization. Optional rewriting can use [system Foundation Models][apple-intel] or external OpenCode; those are not ASR. [iOS][ios] uses Apple's on-device speech APIs and FluidAudio/Core ML for Parakeet v2 and optional [Parakeet Ultra][ios-dictation]; [Android][android] uses JNI whisper.cpp for standard speech and a separate `transcribe.cpp` Parakeet option. Python exists in developer tooling (e.g. [`scripts/vocabulary-eval.py`][vocab]), not in the shipped desktop speech path. **Native ASR proves a distribution pattern, not compatibility with our Gemma prefix cache, arbitrary-token scores, batch scoring, or Dream denoising.** See [#36](https://github.com/t0dorakis/train-o-thought/issues/36) for those gates and runtime candidates.

## Desktop lifecycle, permissions and updates

- **Process ownership.** The bundled Mac app opens a Rune window and status item on its main thread and runs recognition, inference and other work on threads; closing the window hides it. [`src/main.rs`][main] acquires a listener instance lock in [`src/desktop/instance.rs`][instance]. [`src/local_api.rs`][api] serves the CLI/integrations from an in-process loopback listener on an assigned port; it is not a hop used to reach the speech model. Quit drains work in [`src/macos_rune.rs`][mac]. The capture helper and optional external OpenCode are separate concerns, not a general rule that Hex has no subprocesses. Linux can launch through a packaged user service ([`packaging/hex.service`][service]).
- **Startup and OS grants.** App startup loads saved settings and starts the updater, UI and workers, but does not start macOS recognition until setup allows it. [`src/desktop/onboarding.rs`][onboarding] checks current permission state and bundle-identity changes; [`app/Info.plist`][plist] carries purpose strings. Microphone and Accessibility are core dictation grants; capture/calendar and other features have their own permission paths. Login at startup is optional via `SMAppService` ([`src/desktop/login_item.rs`][login]). An editor with no global hooks should not copy any of those grants.
- **Settings and failures.** [`src/app_settings.rs`][settings] resolves support-dir `settings.json`; [`src/app_settings/persistence.rs`][persistence] preserves the original on parse errors, surfaces launch warnings and backs up damaged-but-repairable data before saving. [`src/app_paths.rs`][paths] routes tracing to stderr and a private, trimmed `logs/process.log` and installs a panic logging hook; [`src/desktop/log_trim.rs`][log-trim] handles retention. The Mac host catches Rust listener/window panics and reports failures. That is not isolation from a native crash: on Windows a marker spans GPU init and two failed starts can make the next launch CPU-only; [`src/transcription/gpu_health.rs`][gpu-health] records failed devices/drivers so Auto can avoid them. No general crash reporter or speech-process supervisor was found in the inspected desktop path.
- **Updates.** [`src/updater.rs`][updater] polls Anomaly's release service. Direct installs can stage a replacement after size, hash and platform signature checks, then apply on a user restart or quit. [`src/updater/macos.rs`][updater-mac] handles the bundle swap; read-only/translocated installs cannot self-replace. Package-managed behavior depends on distribution (a writable Homebrew cask app can still self-update); local/test builds and `DisableUpdates` opt out. HTTPS and hashes are not a signed manifest. This is substantially more state than a download link and a manual replacement.

## Packaging and release

- **Local macOS.** [`scripts/build-app.sh`][build-app] stages `Hex.app`, executable, assets, driver and capture helper; normal signing uses Developer ID and hardened runtime, inside out. `HEX_LOCAL_BUILD=1` labels a checkout build and disables updates; [`scripts/install-app.sh`][install-app] installs it locally. `HEX_TEST_BUILD=1` is ad-hoc signed with a separate ID/data directory. [`scripts/release-app.sh`][release-app] expects a clean, pushed commit for a local release and builds/validates the app; [`scripts/notarize-app.sh`][notarize] notarizes and staples app and signed DMG, with an Applications link. The ZIP is the updater payload; the DMG is the drag-install artifact. Neither is the speech model distribution channel.
- **CI and publishing.** [`.github/workflows/release.yml`][release] and [`docs/releasing.md`][releasing] separate secretless builds from signing/publishing jobs that consume checksummed artifacts. The macOS CI build is ad-hoc first (`HEX_RELEASE_UNSIGNED=1`); [`.github/release/sign-macos.sh`][sign-mac] performs release signing/notarization and the next job validates and launch-smokes the bundle. `dev` pushes publish the dev channel; explicit stable dispatch gates on platform checks and onboarding. Anomaly's release service is primary; stable tags and GitHub Releases mirror it afterward. [`docs/test-builds.md`][test-builds] documents separate unpublished CI test artifacts.
- **Other desktops.** Windows x64/ARM64 has bare executables and per-user Inno Setup installers, with Azure Artifact Signing/Authenticode in release CI (including the setup engine); x64 can use Vulkan. Linux x64/ARM64 use native executables and `.deb`/`.rpm`, plus AUR/Nix distribution, with the user-service path and installer checks rather than macOS notarization. The [Linux standalone installer][install-linux] and [Linux updater][updater-linux] verify the artifact's SHA-256 and an Ed25519 signature over that hash, rather than an OS code signature. See [`docs/windows-signing.md`][win-sign] and [`docs/releasing.md`][releasing] for the platform details. None of this platform matrix is needed for Train of Thought's Apple-silicon-only scope.

## UI patterns and verification

- **Recommend one thing and show the payoff.** [`src/rune_ui/onboarding.rs`][ui-onboarding] separates setup from practice, including existing-model, downloading, retry and permission scenes. Hex looks for a usable local file, starts the recommended download when needed and offers a practice dictation. Borrow the focus on first success, not the automatic download: our equivalent should be one explicit model setup action and a real Tab suggestion in the normal editor, not a wizard or a speech-permission checklist.
- **Keep status near the action.** The [picker][picker] distinguishes download bytes, verification and load; the active model is separate from the candidate. The [HUD][hud] belongs to dictation elsewhere and is not something to port. An editor can show quiet status only when something blocks suggestions, without an always-on HUD or new menu-bar agent.
- **Use a deterministic loop, not model launches for UI fixes.** Hex's [`AGENTS.md`][agents] and [`scripts/check`][checks] describe `cargo run -- app -- --list-scenes` and `cargo run -- app -- --snap /tmp/hex-settings.png --scene mac-settings --theme dark`, plus targeted nextest filters. Scene fixtures load without the runtime or user data; [`tests/golden/`][goldens] covers onboarding, picker and other states. [`scripts/check-onboarding.sh`][check-onboarding] adds a clean-data-folder first-run check, and `HEX_AUDIO_FIXTURE=<wav>` feeds recognition without a live mic. [`docs/perf.md`][perf] documents keyed AccessKit benchmarks with isolated support directories. I found no documented source hot-reload path; the normal loop is incremental rebuild plus a fixed scene, with live settings reload in a running app ([`docs/cli.md`][cli]). For us the equivalent is the existing headless replay harness, not a second snapshot framework.

## Licenses and reuse boundary

| Candidate | Terms to carry forward |
|---|---|
| Hex-owned Rust registry and downloader code, Swift/Objective-C bridges, WGSL, settings/onboarding, or release/test scripts | Repository [MIT license][license]; retain the copyright and permission notice for copied code. The ranked proposals borrow behavior, not assets or code. |
| Rune, `transcribe.cpp`/ggml | Rune at Hex's pin is [MIT][rune-license]; `transcribe.cpp` at Hex's pin is [MIT][transcribe-license], with dependencies retaining their notices. Apple frameworks are OS SDK APIs; the MIT bridge does not license the framework, model or Apple SDK for redistribution. No proposal needs the ASR library itself. |
| Weights and assets | Separate from the source license. [`THIRD_PARTY_NOTICES.md`][notices] lists Parakeet Ultra and Fluid Speech Pro as CC BY 4.0, Orukeet as CC BY-SA 4.0, the BERT-derived cleanup tagger as Apache 2.0, and separate icon/data notices. [Android's notices][android] identify the standard Whisper weights as MIT and Parakeet TDT-CTC as CC BY 4.0. Other pinned model cards/asset notices need individual review; none of Hex's model licenses grants redistribution rights for our checkpoints. |

## Simplifications for Train of Thought

Ranked by near-term deletion and risk. Effort: **S** a focused change, **M** a small cross-component project, **L** an architecture or migration project. Paths below are in Train of Thought.

| Rank | Hex pattern | Our current equivalent | Change, effort and what it deletes |
|---|---|---|---|
| 1 | Pin ready-to-run artifacts rather than ship a converter ([artifacts][artifacts], [models][models]). | `engine/models.json`, `engine-rs/src/registry/transfer.rs`, `engine/prepare_model.py`. | **M.** Publish prepared artifacts only where redistribution terms permit (otherwise pin suitable upstream artifacts or keep private/local provision). Compare output quality/compatibility with the current checkpoint before flipping defaults. Once all supported catalog entries can install without preparation, delete the `prepare` field, converter subprocess and conversion-only staging/dependencies. Keep file digests and atomic promotion; do not force single-file GGUF if the chosen runtime wants an MLX directory. |
| 2 | One guided path to first success; show candidate progress without changing the active choice early ([onboarding][ui-onboarding], [preparation][prepare]). | `app/src/bundle.rs`, `app/src/context.rs`, `app/src/engine.rs`, `engine-rs/src/registry.rs`. | **M.** Keep editing unblocked; offer the recommended ready-to-download completion model inline when suggestions are unavailable. One shared status presentation for setup and the white-view picker; commit a switch only once it runs. Delete duplicate setup/failure UI where the same model action can serve both places; keep explicit retry, advanced selection and removal. No silent fallback to an unapproved or remote model. |
| 3 | Ship a native runtime, with stable app-facing behavior and model files provisioned separately ([session][session], [build app][build-app]). | `app/src/bundle.rs`, `scripts/bundle-app.sh`, `engine/uv.lock`, `engine/run.sh`, `engine-rs/src/{supervisor,fast,words,diffuse}.rs`. | **L.** Land native workers in [#36](https://github.com/t0dorakis/train-o-thought/issues/36)'s order behind the existing seam. After completion, scoring and diffusion are covered (or separately retired by owner decision), delete shipped Python workers, uv and first-launch sync/stamp/lock states. Keep the Rust engine sidecar and explicit external-engine mode for now; Hex's in-process choice alone does not justify merging editor and engine. |
| 4 | Separate building from signing/publishing and tie artifacts to the exact commit ([release][release], [notarize][notarize]). | `scripts/{bundle-app.sh,release}`, `.github/workflows/rust.yml`. | **S** for clean-head/hash checks; **M** if adding Developer ID/notarization. Retain one macOS DMG path, add validation before any optional draft publish, and reuse the same artifact for signing rather than rebuilding with credentials present. A signed/notarized release deletes the unsigned-install exception for distributed builds; defer updater infrastructure, channels and platform installers entirely. |
| 5 | Named fixture states and one clean first-run journey ([checks][checks], [onboarding gate][check-onboarding]). | `app/proof/{check,replay,engine_journey}.py`, `scripts/snap`, `engine-rs/src/registry/transfer/tests.rs`. | **S.** Add durable replay states for no model, verifying, failed retry and successful activation when changing setup. Reuse one small fake transfer for those journeys and keep the real-model smoke for inference changes. Deletes repeated manual setup checks, not the Rust gate or replay harness. |

**Don't copy:** custom import and HF-cache adoption unless a writer actually needs it; parallel graphics/permission UX for a global HUD; a background updater; or a universal inference abstraction before the working native backends are known.

[hex]: https://github.com/anomalyco/hex/tree/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce
[transcribe]: https://github.com/anomalyco/transcribe.cpp/tree/762cd9f9df42975a91a2690012fa12c3f34d2528
[transcribe-license]: https://github.com/anomalyco/transcribe.cpp/blob/762cd9f9df42975a91a2690012fa12c3f34d2528/LICENSE
[rune-license]: https://github.com/anomalyco/rune/blob/9d4b4636f1f7e6d172053a0b6469a334c0bfc227/LICENSE
[cargo]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/Cargo.toml
[main]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/main.rs
[mac]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/macos_rune.rs
[ui]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/rune_ui.rs
[engine]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/transcription/engine.rs
[capture]: https://github.com/anomalyco/hex/tree/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/crates/capture
[capture-core]: https://github.com/anomalyco/hex/tree/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/crates/capture-core
[router]: https://github.com/anomalyco/hex/tree/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/crates/router
[console]: https://github.com/anomalyco/hex/tree/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/crates/console
[build]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/build.rs
[helper]: https://github.com/anomalyco/hex/tree/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/crates/capture/helper
[hud]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/rune_hud.wgsl
[fireworks]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/rune_ui/onboarding_kit/fireworks.wgsl
[definitions]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/transcription/definitions.rs
[artifacts]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/transcription/artifacts.rs
[custom]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/transcription/custom_models.rs
[found]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/transcription/found_models.rs
[download]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/net/download.rs
[models]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/transcription/models.rs
[prepare]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/transcription/preparation.rs
[paths]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/app_paths.rs
[picker]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/rune_ui/picker.rs
[picker-list]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/rune_ui/picker/list.rs
[import-ui]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/rune_ui/model_import.rs
[transcription]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/transcription.rs
[local]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/transcription/local_transcriber.rs
[session]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/transcription/gguf_session.rs
[benchmark]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/transcription/benchmark.rs
[apple-speech]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/apple_speech.swift
[vad]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/transcription/speech_detector.rs
[tagger]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/dictation/cleanup/model.rs
[coreml]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/cleanup_tagger.swift
[cleanup-onnx]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/dictation/cleanup/v2/onnx.rs
[apple-intel]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/apple_intelligence.swift
[ios]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/ios/README.md
[ios-dictation]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/ios/docs/dictation.md#L342-L402
[android]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/android/README.md
[vocab]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/scripts/vocabulary-eval.py
[instance]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/desktop/instance.rs
[api]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/local_api.rs
[service]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/packaging/hex.service
[onboarding]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/desktop/onboarding.rs
[plist]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/app/Info.plist
[login]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/desktop/login_item.rs
[settings]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/app_settings.rs
[persistence]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/app_settings/persistence.rs
[log-trim]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/desktop/log_trim.rs
[gpu-health]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/transcription/gpu_health.rs
[updater]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/updater.rs
[updater-mac]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/updater/macos.rs
[updater-linux]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/updater/linux.rs
[build-app]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/scripts/build-app.sh
[install-app]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/scripts/install-app.sh
[release-app]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/scripts/release-app.sh
[notarize]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/scripts/notarize-app.sh
[release]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/.github/workflows/release.yml
[releasing]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/docs/releasing.md
[sign-mac]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/.github/release/sign-macos.sh
[test-builds]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/docs/test-builds.md
[install-linux]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/.github/release/install-linux.sh
[win-sign]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/docs/windows-signing.md
[ui-onboarding]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/src/rune_ui/onboarding.rs
[agents]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/AGENTS.md
[checks]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/scripts/check
[goldens]: https://github.com/anomalyco/hex/tree/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/tests/golden/
[check-onboarding]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/scripts/check-onboarding.sh
[perf]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/docs/perf.md
[cli]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/docs/cli.md
[license]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/LICENSE
[notices]: https://github.com/anomalyco/hex/blob/4c20083a22ab6cdc2d017c5d3a1fc9b8acaf20ce/THIRD_PARTY_NOTICES.md
