# Installed first launch

Run from the repo root on Apple silicon. Use the release version in `app/Cargo.toml`. Keep the DMG checksum, screenshots, trees and logs together. The first launch needs internet access, but not a model.

```sh
scripts/release 0.1.0
(cd dist && shasum -a 256 -c Train-of-Thought-0.1.0-arm64.dmg.sha256)
work=$(mktemp -d)
mkdir "$work/mount" "$work/install" "$work/documents" "$work/home"
hdiutil attach -readonly -nobrowse -mountpoint "$work/mount" dist/Train-of-Thought-0.1.0-arm64.dmg
ditto "$work/mount/Train of Thought.app" "$work/install/Train of Thought.app"
hdiutil detach "$work/mount"
app="$work/install/Train of Thought.app/Contents/MacOS/train-o-thought"
export HOME="$work/home" TOT_HOME="$work/documents" TOT_APP_SUPPORT_DIR="$work/support"
export TOT_ENGINE_PORT=8825 # choose a private, free port on both loopbacks
unset TOT_ENGINE_URL TOT_FAST_URL TOT_MODELS_DIR
printf 'The last ferry cast off.' > "$TOT_HOME/draft.md"
"$app" --realtime --at .5 --duration 120 --fps 12 --snap "$work/setup.png" --tree "$work/setup.tree"
UV_OFFLINE=1 "$app" --realtime --at 2 --snap "$work/editor.png" --tree "$work/editor.tree"
```

- During setup the black editor is writable and the tree has `bundle-status`. While the cold process lives, time from launch to the first successful `curl -fsS http://127.0.0.1:8825/settings`. With no weights, `/health` stays 503 by design.
- Check that the engine path is inside the installed app and that the port clears at exit. The private interpreter can import `mlx.core` and `mlx_lm`. On the offline reopen the stamp `$TOT_APP_SUPPORT_DIR/python/.tot-lock` stays unchanged, `bundle-status` is gone and `context-dot` is back.
- For recovery, start with a new support path and `UV_OFFLINE=1`: the tree shows `bundle-retry` and the editor remains writable. Restore network for the next run or reproduce a failure you can fix in-process (e.g. free the occupied sidecar port) and click `bundle-retry`.
- Look at the PNGs against [DESIGN.md](../../../../DESIGN.md) and report the DMG size and measured cold launch time. Remove only your temporary install and data after saving evidence.
