# **Lightweight Linux Command Approval Utility**

## **1. Objective**

Build a lightweight, standalone Linux utility that allows applications, AI agents, MCP servers and shell scripts to request explicit user authorization before executing arbitrary commands.

It should behave similarly to `pkexec`, but should **not be limited to privileged or sudo commands**.

The user should be able to authorize ordinary commands through a graphical interface, with configurable authentication requirements and dynamically supplied descriptions.

## **2. Core requirements**

| Feature                 | Requirement                              |
| ----------------------- | ---------------------------------------- |
| Operating system        | Linux, primarily Arch Linux              |
| Display server          | Native Wayland / Hyprland                |
| Authentication          | Polkit using the existing Linux password |
| GUI                     | Lightweight, modern, customizable        |
| Command execution       | Arbitrary executables and arguments      |
| Privileged commands     | Supported                                |
| Non-privileged commands | Supported                                |
| Dynamic title           | Supported                                |
| Dynamic description     | Supported                                |
| Command preview         | Supported                                |
| Hold-to-approve         | Supported                                |
| Password authentication | Configurable per request                 |
| Timeout                 | Configurable per request                 |
| Execution output        | stdout, stderr and exit code             |
| Background daemon       | Avoid introducing one                    |
| MCP compatibility       | Callable through existing MCP servers    |

## **3. Graphical interface**

# **Authorization required**

Quantick Development Agent

**Reason for request**

The implementation has passed all tests. Authorization is required to publish the changes to the remote repository.

Command

`git push origin feat/memory-reduction`

Working directory

/home/mewtwo/Zen/quantick

Requested by

Codex

Execution privileges

Normal user

Authentication

System password

Request expires in

120 seconds

Reject

&#x20;Hold to approve

Hold for 2 seconds to proceed to system authentication.

The GUI should be clean, compact and consistent with the user's desktop environment. It should not resemble a large enterprise security dashboard.

The password should be handled by the trusted Polkit authentication agent, not collected or stored by our application.

## **4. Authentication modes**

| Mode            | Behaviour                                         |
| --------------- | ------------------------------------------------- |
| `click`         | Simple approval button                            |
| `hold`          | Hold the button for a specified duration          |
| `password`      | Authenticate using the Linux user password        |
| `hold+password` | Hold the button followed by Polkit authentication |

Every request should independently specify which authentication mode it requires.

## **5. Proposed CLI interface**

The temporary executable name is `approve`.

**Normal command with password authentication:**

```
approve \
  --title "Quantick Agent" \
  --reason "Publish verified changes" \
  --auth password \
  -- git push origin main
```

**Hold-to-approve:**

```
approve \
  --reason "Rebuild the application" \
  --auth hold \
  --hold-duration 2s \
  -- cargo build --release
```

**Combined authentication:**

```
approve \
  --requester "Codex" \
  --title "Database maintenance" \
  --reason "Apply database migration" \
  --auth hold+password \
  --hold-duration 3s \
  --timeout 120s \
  -- ./migrate.sh
```

**Privileged execution:**

```
approve \
  --reason "Restart ClickHouse" \
  --auth password \
  --as root \
  -- systemctl restart clickhouse-server
```

Root execution must use an appropriate Polkit or sudo authorization mechanism. A successful `pkcheck` alone does not grant root privileges.

## **6. Proposed architecture**

## **7. Proposed technology stack**

| Component               | Technology                     |
| ----------------------- | ------------------------------ |
| Programming language    | Rust                           |
| GUI                     | GTK4 or Qt                     |
| Authentication backend  | Polkit                         |
| Authentication agent    | Hyprpolkitagent                |
| Authorization interface | `pkcheck` or native Polkit API |
| CLI argument parsing    | Clap                           |
| Serialization           | Serde                          |
| Configuration           | TOML                           |
| Logging                 | Optional JSONL                 |

Prefer existing system components instead of reinventing authentication infrastructure.

## **8. Design principles**

- Minimal dependencies and resource consumption.
- No web server, database, Docker container or dedicated background daemon.
- No mandatory MCP server.
- No password storage or custom password verification.
- No unnecessary third-party security frameworks.
- Launch on demand and terminate after command completion.
- Reject commands automatically when authorization expires.
- Display the actual executable and arguments independently of the agent-supplied description.
- Never execute a different command from the one that was approved.

## **9. Security model**

The initial version should be a **voluntary command approval utility**, rather than a complete application sandbox.

An agent with unrestricted shell access can bypass the utility. Enforced authorization would require additional process isolation or restricted execution permissions.

That can be considered separately without complicating the initial implementation.

# **10. Unclear requirements and questions**

Proposed design decisions — answer whichever are important to you.

1\. Approval interface

One unified popup

Approval popup followed by native Polkit popup

Both, configurable

2\. GUI framework

GTK4

Qt / QML

Choose the lightest suitable framework

3\. Approval modes

Specified by requesting application

Controlled by user policy

Both, with user policy taking precedence

4\. Multiple simultaneous requests

Display independently

Queue requests

Combine into a single approval window

5\. Batch command execution

One command per approval

Multiple commands with individual checkboxes

Support both

6\. Remember approvals

Never — approve every request

Allow for current session

Configurable per command

7\. Audit history

No persistent logs

Lightweight JSONL logs

Logs with graphical history viewer

8\. Command execution output

Return directly to requester

Show output in GUI

Support both

9\. Desktop behaviour

Normal floating window

Always-on-top window

Centered modal-like window

10\. Security scope

Voluntary approval only

Mandatory agent sandbox enforcement

Voluntary initially, enforcement later

11\. Configuration

CLI arguments only

CLI and TOML configuration

CLI, TOML and graphical settings

12\. Distribution

Personal Arch Linux installation

AUR package

Open-source cross-distribution project

Additional requirements or preferences

Finalize requirements

**My preferred initial scope:** a standalone Rust CLI, lightweight native GUI, Polkit authentication, four approval modes, arbitrary command execution and optional JSONL logging. Nothing more unless a concrete requirement justifies it.

The framework, authentication interface, executable name and security scope are proposed decisions, not finalized requirements. No implementation has been started.
