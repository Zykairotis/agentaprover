# agentaprover

A lightweight Linux **command approval gate**: applications, AI agents, scripts
and MCP servers can ask a human to approve a command before it runs. It is like
`pkexec`, but it is not limited to privileged commands.

The approval window shows the exact command that will run, where it will run,
who requested it, and what kind of consent is required. The user can reject,
approve with a click, hold the approve button, or have Polkit ask for the system
password. Password handling is delegated to the existing Polkit authentication
agent (for example `hyprpolkitagent`); `approve` never sees or stores it.

This is the first draft. The design is described in `summary.md`.

## Features

- Four approval modes: `click`, `hold`, `password`, `hold+password`.
- Pure-Rust GUI (egui/eframe); no GTK, Qt or web runtime.
- Optional requester-written description of what the command will do.
- Arbitrary executables and arguments; no shell interpretation.
- Exact command preview plus the resolved absolute executable path.
- Optional per-request timeout with automatic rejection.
- Configurable hold duration and window title/reason/requester.
- Optional JSONL audit log.
- Root execution through `pkexec` (the successful Polkit check alone never
  grants root).
- No daemon, web server, database or MCP server.
- Exit code and stdout/stderr of the approved command pass straight back to the
  caller.

## Requirements

- Linux with a Wayland or X11 session and OpenGL 3.3+ (the window is drawn by
  egui/eframe, pure Rust; GTK4 is not used).
- Polkit (`pkcheck`, `pkexec`) and a registered authentication agent.
- Rust 1.88+ (this draft was built with 1.99).

On Arch Linux:

```sh
sudo pacman -S --needed rust polkit mesa
```

## Build and test

```sh
cargo build --release
cargo test
```

The binary is `target/release/approve`.

## Install

Install the binary and the Polkit action (needed by `--auth password` and
`--auth hold+password`):

```sh
sudo make install-all
```

By default the binary goes to `/usr/local/bin/approve` and the policy to
`/usr/share/polkit-1/actions/org.agentaprover.approve.policy`. Override
`PREFIX`/`POLICYDIR` if needed.

## Usage

```sh
approve \
  --title "Quantick Agent" \
  --description "Push the verified feature branch to origin and open a pull request against main." \
  --reason "Publish verified changes" \
  --auth password \
  -- git push origin main
```

`--description` is the requester's own account of what the command will do; it
appears directly under the window title. `--reason` explains why the action is
needed and appears in the body.

The command and its arguments **must** follow `--`. `approve` resolves the
executable first, displays that exact absolute path, and executes the same path
after approval. It never invokes a shell.

### Approval modes

| Mode | Behaviour |
| --- | --- |
| `click` | One click on **Approve**. |
| `hold` | Hold **Hold to approve** for `--hold-duration`. |
| `password` | Click, then the system Polkit agent asks for the password. |
| `hold+password` | Hold, then the system Polkit agent asks for the password. |

`click` is the default. The requested mode can be overridden by the user's
configuration only when the caller does not pass `--auth`.

Keyboard: **Enter** or **Space** activates the approve button, **Escape**
rejects. Hold modes require holding **Space** for the same duration as the
button.

### Options

| Option | Meaning |
| --- | --- |
| `--title TEXT` | Window title. Default: `Authorization required`. |
| `--reason TEXT` | Why the command must run. Required. |
| `--description TEXT` | What the command will do, in the requester's words. Shown under the title. |
| `--requester NAME` | Name shown as the requester. Default: `$USER`. |
| `--auth MODE` | `click`, `hold`, `password`, `hold+password`. |
| `--remember DURATION` | With `--sudo`, keep the last sudo password in the kernel keyring for this long so a later request can reuse it. Default: `30m`; `0`/`none` disables. |
| `--hold-duration DURATION` | Hold length. Default: `1.5s`. Accepts `500ms`, `1.5s`, `1m`. |
| `--timeout DURATION` | Reject after this long. Default: `120s`; `0` or `none` disables. |
| `--sudo` | Run through `sudo -S` instead of `pkexec`; the sudo password is typed into the approval window (one window, no second dialog). User defaults to root; combine with `--as USER`. |
| `--as USER` | Run through `pkexec --user USER` (usually `root`). |
| `--cwd DIR` | Working directory for the command. Default: current directory. |
| `--log FILE` | Append one JSON line per decision. |
| `-- COMMAND ...` | Exact command and arguments to run. |

### Root execution

```sh
approve --reason "Restart ClickHouse" --auth hold+password --as root -- \
  systemctl restart clickhouse-server
```

For `--as USER`, `approve` runs the command through
`pkexec --user USER <resolved-executable> ...`. `pkexec` performs the
privileged authorization with the system agent. `approve` skips its own
non-privileged Polkit check in this case to avoid asking for the password twice.
A successful `pkcheck` alone does not grant root.

`pkexec` has no `--` argument separator: it treats the first non-option as the
program. The resolved executable is always an absolute path, so no separator is
needed or passed.

## Exit codes

When the command runs, its own exit code is returned unchanged. When it does not
run, these reserved codes are used:

| Code | Meaning |
| --- | --- |
| `200` | Rejected by the user. |
| `201` | Approval request timed out. |
| `202` | Internal error (configuration, UI, execution setup). |
| `203` | Polkit or the authentication agent could not authenticate. |
| `127` | Command could not be resolved before the window opened. |

`approve` writes its own diagnostics to stderr. The approved command inherits
stdin, stdout and stderr.

## Configuration

Optional: `$XDG_CONFIG_HOME/agentaprover/config.toml` (or
`~/.config/agentaprover/config.toml`).

```toml
[defaults]
auth = "hold"
hold_duration = "1.5s"
timeout = "120s"

[audit]
jsonl = "~/.local/state/agentaprover/audit.jsonl"
```

CLI flags take precedence over configuration.

## Hyprland

The window is an undecorated egui/eframe toplevel (Wayland app ID
`org.agentaprover.approve`). To float and center it:

```ini
windowrule = float true, match:class ^(org\.agentaprover\.approve)$
windowrule = center true, match:class ^(org\.agentaprover\.approve)$
windowrule = size 540 548, match:class ^(org\.agentaprover\.approve)$
```

Hyprland also draws its own border and drop shadow around the **window
rectangle**, while `approve` draws a smaller rounded card inset by 12 px inside
a transparent window. Through that transparent margin the compositor's border
and shadow are visible, which looks like a faint duplicate "ghost" card behind
the real one. Disable the compositor decoration for this class:

```ini
windowrule = border_size 0, match:class ^(org\.agentaprover\.approve)$
windowrule = no_shadow true, match:class ^(org\.agentaprover\.approve)$
windowrule = no_blur true, match:class ^(org\.agentaprover\.approve)$
```

Legacy `windowrulev2` syntax uses the same rules with `class:` instead of
`match:class`:

```ini
windowrulev2 = float,class:^(org\.agentaprover\.approve)$
windowrulev2 = border_size 0,class:^(org\.agentaprover\.approve)$
windowrulev2 = no_shadow,class:^(org\.agentaprover\.approve)$
```

If your config is generated from a Lua/DSL source, add the rules there instead,
for example:

```lua
hl.window_rule({
    name = "agentaprover",
    match = { class = "^(org\\.agentaprover\\.approve)$" },
    float      = true,
    center     = true,
    size       = { 540, 548 },
    border_size = 0,
    no_shadow  = true,
    no_blur    = true,
})
```

## Agent skill

A ready-to-use Claude Code skill lives at
`.claude/skills/approve/SKILL.md`. It tells an agent when approval is required,
how to invoke `approve`, and how to interpret the exit codes. Copy that
directory into another project's `.claude/skills/` to reuse it, or install it
for all your projects:

```sh
make install-skill      # copies it to ~/.claude/skills/approve
make uninstall-skill
```

`make install-all` installs the binary, the Polkit policy and the skill.

## sudo mode

`--as root` uses `pkexec` and the system Polkit dialog. If you prefer `sudo`,
or have no Polkit agent, use `--sudo`: the approval window shows a masked
password field and `approve` passes the password to `sudo -S` over a private
pipe. It is never logged, stored or put in argv. Caveats: `approve` briefly
handles the plaintext password (the Polkit path never does), and the command's
own stdin is empty because `sudo` owns that pipe.

The last password that worked is kept in your Linux kernel keyring (memory
only, never on disk, no daemon) for 30 minutes (`--remember`, or `remember` in
the config). Next time, leave the field empty and hold the button for the hold
duration to reuse it. Typing a password always wins and replaces the saved one,
and a typed password needs only a click. A failed command forgets the saved
password.

```sh
approve --sudo --auth hold --reason "Restart nginx" -- systemctl restart nginx
```

## Security model

This is a **voluntary approval utility**, not a sandbox. An agent with
unrestricted shell access can simply run the command without calling `approve`.
The utility provides a clear, hard-to-miss consent step and an exact command
preview; enforcement requires separate process isolation or restricted
permissions.

Design guarantees in this draft:

- The executable is resolved once and the resolved absolute path is displayed
  and executed.
- No shell is involved, so shell metacharacters cannot change the command.
- The description, title and requester are supplied by the caller and are shown
  as untrusted text (no markup), separately from the command preview.
- The password is handled by the system Polkit agent, never by `approve`.
- The request is rejected automatically when the timeout expires.
- Root execution always goes through `pkexec`.

## Status and limitations

First draft. Not yet implemented:

- Request queueing / combining simultaneous requests.
- Remembered approvals for a session.
- Graphical settings or audit-history viewer.
- Mandatory sandbox enforcement.
- Screen-reader labels for the custom-drawn window (it supports mouse and
  keyboard input, but the egui widgets are not exposed to accessibility tools
  yet).
- Packaging (AUR, distro packages).

The Polkit password flow requires the policy file to be installed. Without it,
`--auth password` exits with `203` and a message that the action is not
registered.

The window needs a working OpenGL context. On a headless session, or when the
GL context cannot be created, `approve` exits with `202` before anything runs.
