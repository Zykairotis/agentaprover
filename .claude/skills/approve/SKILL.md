---
name: approve
description: Ask a human to approve a command through a native GUI before it runs. Use before destructive, privileged, irreversible, outward-facing, or costly commands such as git push, package upgrades, service restarts, migrations, deletions, deployments, or messages sent on the user's behalf.
---

# Approve a command with a human

`approve` opens a small native approval window, shows the exact command that
will run, and executes it only after the user consents. It returns the command's
stdout, stderr and exit code. Password checks are delegated to the system Polkit
agent; never ask for or handle the user's password yourself.

## When to use it

Call `approve` before:

- publishing or pushing (`git push`, `gh pr merge`, releases);
- anything that deletes or overwrites data;
- privileged operations (`systemctl`, package managers, mounts, firewall);
- migrations, deploys, restarts, or changes to remote infrastructure;
- sending email, chat messages, or posting publicly on the user's behalf;
- commands that cost money or create external resources.

Do **not** use it for read-only inspection, builds, or tests that the user has
already authorized.

## Invocation

The command and its arguments go after `--`. Do not wrap the command in
`sh -c`; pass the real argv so the preview matches what runs.

```sh
approve \
  --title "My Agent" \
  --description "Push the verified feature branch to origin and open a pull request against main." \
  --reason "Publish the verified branch" \
  --requester "Claude" \
  --auth hold+password \
  -- git push origin feat/my-branch
```

Minimal form (defaults to `click` auth, 120 s timeout):

```sh
approve --reason "Remove the temporary build directory" -- rm -rf ./tmp/build
```

Root (system Polkit dialog; no terminal needed):

```sh
approve --reason "Restart nginx" --auth hold+password --as root -- \
  systemctl restart nginx
```

Root via sudo (password is typed into the approve window; use when no Polkit
agent is available). Never write `sudo` in the command itself; use the flag:

```sh
approve --sudo --reason "Restart nginx" -- systemctl restart nginx
```

The user types the sudo password in the approve window; the last good one is
kept in the kernel keyring for 30 minutes and reused by holding the button.
You never see or pass a password.

## Writing the description and reason

Always pass `--description`: one or two plain sentences saying what the command
will do, including the target (branch, host, service, path) and its effect.
Use `--reason` for why the action is needed now. Do not repeat the raw command;
the window already shows it exactly, with the resolved executable and working
directory.

Good pair:

- description: "Push the `feat/approvals` branch to `origin` and open a pull
  request against `main`."
- reason: "The user asked me to publish the reviewed changes."

## Choosing the auth mode

| Mode | Use it for |
| --- | --- |
| `click` | Low-risk, reversible actions. |
| `hold` | Annoying-to-undo actions where a deliberate gesture is enough. |
| `password` | Actions that need the user's explicit identity check. |
| `hold+password` | Irreversible, outward-facing, or privileged actions. |

Prefer `hold+password` for anything that publishes, deletes, or touches
production. Keep `--reason` specific: say what will happen and why, not just
"run command". Keep `--title` as the agent or task name.

## Exit codes

| Code | Meaning | What to do |
| --- | --- | --- |
| `0` | Command ran and succeeded. | Continue. |
| other | Command ran and returned that code. | Treat as a normal failure. |
| `200` | User rejected the request. | Stop. Do not retry without new user input. |
| `201` | Request timed out. | Stop and ask the user. |
| `202` | `approve` itself failed (config/UI/exec). | Report the error. |
| `203` | Polkit/agent could not authenticate. | Check that polkit and an agent are installed; ask the user. |
| `127` | Command could not be resolved. | Fix the command; nothing ran. |

When the command runs, its own exit code is returned unchanged, so codes above
`200` can also come from the command itself. In that case `approve` prints no
rejection message; a rejection is accompanied by `approve: request rejected` on
stderr.

## Rules

1. One command per approval. Do not hide a sequence behind `sh -c`.
2. Never execute the command yourself if `approve` returns `200` or `201`.
3. Never ask for, record, or pass the user's password; Polkit handles it.
4. If `approve` is not installed, do not silently fall back to running the
   command. Ask the user how to proceed.
5. The utility is voluntary, not a sandbox. Do not claim it enforces security;
   it provides informed consent.

## Troubleshooting

- `Authentication failed: ... action ... is not registered`: install the policy
  with `sudo make install-policy` (or copy
  `data/org.agentaprover.approve.policy` to
  `/usr/share/polkit-1/actions/`).
- No window appears: check `WAYLAND_DISPLAY`/`DISPLAY` and that a Polkit agent
  (for example `hyprpolkitagent`) is running for password modes.
- Window is tiled on Hyprland: add the float/center rules from the README.
