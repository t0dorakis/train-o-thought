# Installed first launch

Run from the repo root on Apple silicon. Build the DMG (use the version in app/Cargo.toml), verify its receipt, and copy the app from a read-only mount. Keep screenshots, trees, and logs together. The editor and settings can open without network or a model. A fresh app with no completion model requests E2B in the background; use isolated support and models directories.

~~~sh
scripts/release 0.1.0
(cd dist && shasum -a 256 -c Train-of-Thought-0.1.0-arm64.dmg.sha256)
work=$(mktemp -d)
mkdir "$work/mount" "$work/install" "$work/documents" "$work/home"
hdiutil attach -readonly -nobrowse -mountpoint "$work/mount" dist/Train-of-Thought-0.1.0-arm64.dmg
ditto "$work/mount/Train of Thought.app" "$work/install/Train of Thought.app"
hdiutil detach "$work/mount"
contents="$work/install/Train of Thought.app/Contents"
printf 'Rain falls' > "$work/documents/draft.md"
printf '%s\n' '{"events":[{"t":2,"type":"key","name":"i","cmd":true}]}' > "$work/open.json"
env -i PATH=/usr/bin:/bin HOME="$work/home" TOT_HOME="$work/documents" \
  TOT_APP_SUPPORT_DIR="$work/support" TOT_ENGINE_PORT=8825 \
  "$contents/MacOS/train-o-thought" "$work/documents/draft.md" --realtime \
  --script "$work/open.json" --at 3.5 --snap "$work/white.png" --tree "$work/white.tree"
otool -L "$contents/MacOS/train-o-thought" "$contents/Resources/tot-engine"
~~~

- Choose a free private port (8825 above) or omit it to let the app allocate one. Check the process tree while the app runs: only the bundled sidecar should be a child. The app opens the white view without installing dependencies. With no weights the engine answers settings, while /health stays 503 by design.
- If no completion model is installed, Gemma E2B starts automatically once. Open the white view to see progress in Downloads. Click Stop there, or use Get in the Tab suggestions card to resume. With the Rust replay, `cd app && TOT_PROOF_VIDEO=1 cargo run --release --locked --example tot-proof -- installs` exercises first-launch and cancellation against a fast loopback fixture.
- E2B also supplies real word choices and Cmd+P; there is no second download. Hold the model-slot lock for real inference; do not load Dream in the same engine when proving E2B.
- Check the sidecar port clears at exit. To exercise Retry, occupy the chosen private port with your own fixture, launch the app, then release the fixture and click Retry; the editor must remain writable.
- Look at the PNGs against DESIGN.md and report the DMG size, process listing, linkage and cold launch time. Remove only your temporary install and data after saving evidence.
