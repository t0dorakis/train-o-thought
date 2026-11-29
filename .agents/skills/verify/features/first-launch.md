# Installed first launch

Run from the repo root on Apple silicon. Build the DMG (use the version in app/Cargo.toml), verify its receipt, and copy the app from a read-only mount. Keep screenshots, trees, and logs together. This first launch needs neither network access nor a model.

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
- To install Gemma for Tab, click its down-arrow row in the white view, wait for the download and check that the row is installed. The default is already Gemma E2B; choose another installed completion row explicitly if desired.
- For real word choices and Cmd+P, install the words model. When working under the shared one-model limit, use separate app runs: empty TOT_WORDS_MODEL for Tab, and a fresh documents directory with TOT_FAST_MODEL set to a missing id for the word-tools pass. Hold the verification skill's model-slot lock whenever inference runs.
- Check the sidecar port clears at exit. To exercise Retry, occupy the chosen private port with your own fixture, launch the app, then release the fixture and click Retry; the editor must remain writable.
- Look at the PNGs against DESIGN.md and report the DMG size, process listing, linkage and cold launch time. Remove only your temporary install and data after saving evidence.
