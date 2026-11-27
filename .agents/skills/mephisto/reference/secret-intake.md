# Collect a secret from the human

1. Confirm the provider, identity, permissions and approved storage in step 4 with the human. For Cube, use the OAuth procedure in step 4 instead of collecting a token. For other providers, run intake, validation and encryption in an operator-only OS account or environment that PR workers cannot access. A separate pane and mode 0600 do not isolate workers that share the operator's OS account. Use the host recorded in the mission file. Open a dedicated prompt terminal in that host if it meets this isolation requirement. Otherwise, have the operator run the prompt in their own isolated terminal and return only the encrypted change and receipt.
   - **Terminal server:** Check that the lead pane belongs to the recorded workspace, then open a pane below it with `herdr pane split "$LEAD_PANE" --direction down --cwd "$PWD"`. Run the prompt there.
   - **Mac app:** Check the lead's `herdr.space` against the recorded space with `hc get "$HC_TERMINAL_ID" --json`. Launch the prepared prompt with `hc run --bg --name "intake-$ATTEMPT" --cwd "$PWD" --no-parent --outlive-parent --no-notify --label "herdr.space=$SPACE" bash "$PROMPT_FILE"`. Use the [Herdr Core commands](herdr.md#listen), not the terminal-server CLI. Show the operator the terminal in that space.
2. Give each attempt a fresh non-secret ID (for example, `openssl rand -hex 6`). Before starting, fill in the ID, the approved Figma account ID and the key from an approved design file. Have the operator check the scope selection for this exact token in Figma's token settings or at creation. Require `current_user:read` and `file_content:read`. Accept only scopes the owner approves for that credential. Stop if the operator cannot verify the scope selection. The HTTP probes cannot prove scope limits. Confirm the pane shows `Secret:` for this attempt before the operator types directly into it. Never send a value through Herdr commands, chat or clipboard tools. For other providers, adapt the validation to documented read-only endpoints on the approved origin and check any application error inside HTTP 200 before saving. Use one file per credential.

```bash
bash <<'INTAKE'
set +x
set -euo pipefail
umask 077
attempt=REPLACE_WITH_ATTEMPT_ID
expected_user=REPLACE_WITH_APPROVED_FIGMA_USER_ID
file_key=REPLACE_WITH_APPROVED_FIGMA_FILE_KEY
[[ $attempt =~ ^[a-f0-9]{12}$ && $expected_user =~ ^[0-9]+$ && $file_key =~ ^[a-zA-Z0-9]+$ ]]
store="$HOME/.config/executor-self"
mkdir -p -- "$store"
[[ -O $store && ! -L $store ]]
chmod 700 "$store"
target="$store/figma-token"
[[ ! -L $target && ( ! -e $target || -f $target ) ]]
pending=$(mktemp -d "$store/.intake.XXXXXX")
trap 'rm -rf -- "$pending"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
if ! IFS= read -rs -p "Secret: [$attempt] " secret </dev/tty; then
  printf '\n' >&2
  exit 1
fi
printf '\n' >&2
[[ -n $secret && ! $secret =~ [[:cntrl:]] ]]
check() {
  local status
  status=$(curl -q --silent --noproxy '*' --max-time 30 --max-filesize 5000000 \
    --output "$pending/response" --write-out '%{http_code}' --header @- \
    "https://api.figma.com/v1/$1" <<<"X-Figma-Token: $secret") || status=000
  printf 'HTTP %s\n' "$status"
  [[ $status == 200 ]]
}
check me
jq -e --arg id "$expected_user" '(.id | tostring) == $id' "$pending/response" >/dev/null 2>&1
check "files/$file_key?depth=1"
jq -e '.document.type == "DOCUMENT"' "$pending/response" >/dev/null 2>&1
printf '%s' "$secret" >"$pending/token"
unset secret
[[ ! -L $target && ( ! -e $target || -f $target ) ]]
mv -f -- "$pending/token" "$target"
printf 'Saved [%s]\n' "$attempt"
INTAKE
```

3. Require `Saved [<current attempt ID>]` before the operator uses the file. HTTP 200 alone does not establish that the identity matched, the design read passed, or the file saved. Keep one attempt active per credential until handoff finishes. If SOPS supplies the target's shared credential, skip direct linking and go to step 4. Otherwise, after approval to write to the target, the operator uses its official credential endpoint. For Executor API keys, follow the [shared-account connection flow](../../../../infra/executor/reconnect-accounts.sh): check the app and slot, open a connection, then POST to `submit`. Build JSON with `jq --rawfile` and pipe it to `curl --data-binary @-`. Pass the admin bearer through a separate file descriptor. Disable tracing and suppress raw responses. Never replace an existing link without approval. Verify with one read-only call through the new account. For Executor, check both the MCP protocol result and the tool result. Report only pass/fail.
4. Confirm the approved storage before saving. For CleverPush, GrowthBook and Sentry, use the SOPS-managed Helix production runtime secret only for approved shared read-only keys. [The owner accepts that PR candidates can read them](https://github.com/FunkePublishing/spark-agents/issues/4276#issuecomment-7172809666). For Cube, use the [shared OAuth connection in Executor](../../../../infra/executor/README.md#connect-shared-growthbook-and-cube-accounts) and keep the grant only in the vault. Do not include it in SOPS. For other credentials, confirm the approved destination with the owner.

   When SOPS is approved, the operator copies the current encrypted file to a private scratch directory and updates that copy. Do not use the worker's worktree. For Figma, set `encrypted_copy` to that copy and run in Bash with the approved AWS identity:

```bash
set +x
set -euo pipefail
umask 077
saved="$HOME/.config/executor-self/figma-token"
jq -n --rawfile token "$saved" '$token' |
  sops set --value-stdin "$encrypted_copy" '["FIGMA_API_TOKEN"]'
sops decrypt "$encrypted_copy" |
  jq -e --rawfile token "$saved" '.FIGMA_API_TOKEN == $token' >/dev/null
```

Give the PR worker only the encrypted change, its base revision and a pass/fail receipt for the exact sealed token's identity, owner-approved scopes and approved file read. Require a passing receipt before merge. The worker applies the encrypted change and opens the PR. For the shared Figma replacement, wait for both the merge and explicit owner approval to deploy and change the production link. Then the operator runs **Lambdas Deploy** on `main` with `target_env=prod`. After `spark-agents-prod-helix-secrets` syncs, follow the [Executor reconnect procedure](../../../../infra/executor/README.md#reconnect-provider-accounts) and verify `users.getMe` over MCP. Close the prompt terminal and remove the local plaintext copy after successful handoff unless the owner asks you to retain it.
