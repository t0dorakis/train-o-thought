#!/bin/bash
# Real, sequential GGUF switch and persisted-settings proof. No user paths are written.
set -euo pipefail
root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
models=$(cd "${1:?usage: real_settings.sh MODEL_DIR PRIVATE_PORT}" && pwd)
port=${2:?specify a private engine port}
(( port >= 8790 ))
base=gemma-4-E2B-Q4_K_M
trial=lfm2.5-2.6b-base-Q4_K_M
[[ -f $models/$base/gemma-4-E2B-Q4_K_M.gguf && -f $models/$trial/LFM2.5-2.6B-Base.Q4_K_M.gguf ]]
proof=${TOT_PROOF_DIR:-$root/.mephisto-proof}/real-settings
mkdir -p "$proof"
home=$(mktemp -d "$proof/home.XXXXXX")
slot=$HOME/dev/_scratch/mephisto/model-slot
pid=
free() { ! lsof -nP -iTCP:"$port" -sTCP:LISTEN; }
stop() {
    if [[ -n $pid ]]; then
        kill -TERM "$pid"
        wait "$pid"
        pid=
    fi
    free
}
cleanup() {
    stop || true
    rm -f "$slot/owner"
    rmdir "$slot"
    rm -rf "$home"
}
free
for ((i=0;i<120;i++)); do mkdir "$slot" 2>/dev/null && break; sleep 1; done
(( i < 120 )) || { echo 'Model slot is occupied' >&2; exit 1; }
trap cleanup EXIT
trap 'exit 130' INT TERM
printf 'real-settings %s\n' "$$" > "$slot/owner"
url=http://127.0.0.1:$port
get() { curl --noproxy '*' -fsS --max-time 125 "$url/$1"; }
post() { curl --noproxy '*' -fsS --max-time 125 "$url/$1" -H 'Content-Type: application/json' -d "$2"; }
no_children() { ! pgrep -P "$pid"; }
start() {
    env -i PATH=/usr/bin:/bin HOME="$HOME" TOT_HOME="$home" TOT_ENGINE_PORT="$port" \
        TOT_WORDS_MODEL= TOT_MODELS_DIR="$models" "$root/engine/run.sh" >> "$proof/engine.log" 2>&1 &
    pid=$!
    for ((i=0;i<120;i++)); do
        kill -0 "$pid"
        if get health 2>/dev/null | jq -e '.ok' >/dev/null; then return; fi
        sleep 1
    done
    return 1
}
start
get settings | tee "$proof/initial.json" | jq -e --arg base "$base" --arg trial "$trial" \
    '.model == $base and ([.models[] | select(.trial) | .id] == [$trial])'
post suggest '{"text":"I hate Terrance Malick."}' | tee "$proof/base.json" | jq -e --arg base "$base" '.model == $base and (.suggestion | length > 0)'
mkdir "$home/samples"
printf 'Waiters carry trays. Passengers drink tea.' > "$home/samples/Prose.md"
printf '{{voice}}\n\n* * *\n\n{{draft}}' > "$home/prompt.md"
post rescan '{}' | jq -e '.texts[0].tokens > 0'
post settings "$(jq -nc --arg trial "$trial" '{model:$trial,temperature:0,tokens:8,texts:[{path:"Prose.md",on:false,share:0.5}]}')" | jq -S . > "$proof/chosen.json"
no_children
# The GGUF may legitimately begin with punctuation after “waiter”. End the
# seed on a verb to exercise the leading-space path with the pinned model.
text='The café was nearly empty by four. I put the wet umbrella under my chair and watched the waiter carry'
body=$(jq -nc --arg text "$text" '{text:$text}')
post context "$body" | tee "$proof/context.json" | jq -e --arg text "$text" \
    '.tokens > 0 and .settings.max_tokens == 8 and ([.parts[].text]|join("")) == $text and ([.parts[].tokens]|add) + .special_tokens == .tokens'
post suggest "$body" | tee "$proof/trial.json" | jq -e --arg trial "$trial" '.model == $trial and (.suggestion | startswith(" "))'
no_children
stop
start
get settings | jq -S . | diff - "$proof/chosen.json"
post suggest "$body" | tee "$proof/restart.json" | jq -e --arg trial "$trial" '.model == $trial and (.suggestion | startswith(" "))'
no_children
stop
printf 'Real GGUF settings proof passed; no model subprocesses; port %s free.\n' "$port"
