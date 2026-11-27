# Theodor’s Mac mini

- **Local router:** On the mini, use `http://127.0.0.1:8317/v1` from the host and
  `http://host.docker.internal:8317/v1` from an isolated Docker stack. Use the approved Pi
  client credential referenced by `~/.local/share/cli-proxy-api/client.env` without printing
  its value or assuming a default key. GitHub-hosted runners cannot rely on either address.
  See the [successful local delegation for #4041](https://github.com/FunkePublishing/spark-agents/issues/4038#issuecomment-7001411706).
- **Production logs:** The mini rarely has an active production AWS SSO session. Verify the
  account with `aws sts get-caller-identity --profile helix-prod` before querying logs. If
  production access is unavailable, use the laptop or ask the operator for a read-only log
  check or redacted excerpts.
- **Mission state:** Get the current checkout, Compose project, network and ports from the
  mission tracker or worker brief. Those assignments are not machine defaults.
- **Browser:** Run `agent-browser` with `--session <mission-or-worker-name>` because other agents on this machine share the default session.
