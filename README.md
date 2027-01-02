# AGENT-DASH

**A desktop dashboard for the coding-agent CLIs running on your machine**: Claude Code, Codex CLI, Qwen Code, Gemini CLI and fourteen more. See who is working, who needs you, what it costs, and which skills and agents they load.

[![CI](https://github.com/mintsoft-opensource/agent-dash/actions/workflows/ci.yml/badge.svg)](https://github.com/mintsoft-opensource/agent-dash/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/mintsoft-opensource/agent-dash)](https://github.com/mintsoft-opensource/agent-dash/releases/latest)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](#license)

![AGENT-DASH: running sessions, session details, skills, usage, system load, light mode and the three design styles](docs/media/demo.gif)

<sub>The real interface with made-up projects, prompts and numbers. [Full-quality video (mp4)](https://github.com/mintsoft-opensource/agent-dash/releases/download/v0.7.0/agent-dash-demo.mp4)</sub>

- **One list for every agent.** Working, needs input or idle, with context size and estimated cost per session.
- **Know when you are needed.** Notifications for input requests, sessions that went quiet while working, finished turns, error streaks and budgets, even with the window closed to the tray.
- **See where the money goes.** Estimated cost and tokens by day, project, model and agent, with CSV and JSON export.
- **Stays on your machine.** It reads files the tools already write. No account, no telemetry; the only network request is the update check you start yourself.

[Install](#install) · [Features](#features) · [Supported agents](#supported-agents) · [How it works](#how-it-works) · [Development](#development) · [Shortcuts](#keyboard-shortcuts) · [한국어](README.ko.md)

## Install
Download the file for your system from the [latest release](https://github.com/mintsoft-opensource/agent-dash/releases/latest):

| System | File |
|---|---|
| macOS, Apple silicon | `agent-dash_<version>_aarch64.dmg` |
| macOS, Intel | `agent-dash_<version>_x64.dmg` |
| Windows | `agent-dash_<version>_x64-setup.exe` or `agent-dash_<version>_x64_en-US.msi` |
| Debian, Ubuntu | `agent-dash_<version>_amd64.deb` |
| Fedora, openSUSE | `agent-dash-<version>-1.x86_64.rpm` |
| Other Linux | `agent-dash_<version>_amd64.AppImage` (make it executable first) |

**The macOS app is not signed with an Apple developer certificate or notarized**, so macOS blocks it the first time. If you trust the download, move the app to Applications and run this once:
```bash
xattr -dr com.apple.quarantine /Applications/agent-dash.app
```
The Windows installers are not signed either, so SmartScreen may ask you to confirm. You can also [build it yourself](#development).

Then start the app. There is nothing to configure: it finds the tools installed on your machine and lists their sessions. The first usage index is built in the background and can take a minute if you have a long history.

## Features
| | |
|---|---|
| ![Cost tab of a session](docs/media/session-cost.jpg) | ![Usage for 30 days, one project selected](docs/media/usage.jpg) |
| ![System load](docs/media/system.jpg) | ![Light mode](docs/media/light.jpg) |
| ![Terminal style](docs/media/style-terminal.jpg) | ![Soft style](docs/media/style-soft.jpg) |

**Sessions** (`1`)
- Every running session with its status, context gauge, a tape of the last 60 minutes and estimated cost. A hollow lamp means the status is estimated from the session file.
- **Quiet sessions.** Many CLIs do not record that they wait for an approval. A session that is working but wrote nothing for 5 minutes (you choose 2 to 20) turns to a hollow amber lamp: it may be waiting for you, or a command may be stuck. A CLI that does record it, such as Claude Code, gets at least 10 minutes.
- Click the summary at the top left to list only the sessions that need you, or press `n` to jump from one to the next.
- Six detail tabs: **Activity** (current turn and live timeline), **Tokens**, **Cost**, **Subagents**, **Tools & files** (with failed calls) and **System** (the session's process tree).
- Sessions that already ended, with the same details.
- **Copy resume** copies the tool's own command, such as `claude --resume <id>` or `codex resume <id>`. **Terminal** and **Folder** open the session's folder.

**Skills & agents** (`2`)
- What Claude Code, Codex CLI, Qwen Code, Gemini CLI and Copilot CLI load: yours, your projects' and from plugins.
- How often each was used in the last 30 days, and a filter for the unused ones. A skill shared by several tools is listed once.
- Delete and restore Claude Code's own items. Items of other tools are read-only.

**Usage** (`3`)
- Today, 7 days, 30 days or a custom range, by day, week or month, compared with the same number of days before.
- The plan limit Codex CLI reports (percent used and reset time, as of its last answer), and the estimated 5-hour block of each CLI on its own.
- By project, model and CLI, plus top sessions and an hour × weekday heatmap. Click a row to filter; the export follows the filters.

**System** (`4`)
- CPU, memory, swap, disks and network over the last 10 minutes, and the load of each session's process tree.

**Notifications, tray and settings**
- Alerts when a session needs input, goes quiet while working, finishes a long turn, hits a streak of errors, passes a cost threshold or reaches a daily or monthly budget, overall or for one CLI, and when a plan limit runs low. Click one to open its session. Quiet hours and a one-hour pause are included; a budget or limit passed in that time is reported when it is over.
- Settings (`,`): three design styles, light and dark mode, themes, density, text size, launch at login, budgets, the price list, and a switch per CLI. A tool that is off is not read at all.
- Command palette with `Ctrl`/`⌘` + `K`.

### About the costs
Costs are **estimates at API prices**, by default each vendor's list prices (input, output, cache writes, cache reads; the long-context tier of the OpenAI and Gemini models that have one, but not yet that of Claude Haiku 5.5, whose prompts over 100K tokens are therefore estimated too low). Subscription plans are billed differently. A tool billed in credits, or a model with no known list price, shows "—" instead of a cost. You can change any price, or add one for such a model, in Settings → Data; it applies to past usage too.

## Supported agents
Claude Code, Codex CLI, Qwen Code and Antigravity were checked against real data on a Windows machine, Claude Code and Codex CLI on macOS too. The others are written from the tool's source code or, for closed-source tools, from the public schema or third-party parsers named below, with made-up fixtures; nothing was checked on a machine with the tool installed, so treat them as unverified.

| Agent | Data it reads | Running sessions | Ended sessions and usage | Resume command | Basis |
|---|---|---|---|---|---|
| Claude Code | `~/.claude` (`$CLAUDE_CONFIG_DIR`) | yes, status recorded by the tool | yes | `claude --resume <id>` | **verified locally** |
| Codex CLI | `~/.codex` (`$CODEX_HOME`), rollouts incl. `.jsonl.zst` | yes, working / idle estimated | yes, OpenAI list prices | `codex resume <id>` | **verified locally** (ended sessions and usage; a running session only with made-up data) |
| Qwen Code | `~/.qwen` (`$QWEN_HOME`, `$QWEN_RUNTIME_DIR`) | yes, estimated | yes; "—" for models without a list price | `qwen --resume <id>` | **verified locally** (ended sessions and usage) |
| Gemini CLI | `~/.gemini` (`$GEMINI_CLI_HOME`) | yes, estimated | yes, Gemini list prices | `gemini --resume <id>` | source |
| Antigravity | `~/.gemini/antigravity`: conversation names and times, and the documents in `brain/` | estimated, without a folder or a process (made-up data only) | list, title and document summaries; conversations are encrypted, so no prompts, tokens, cost or project | — | **verified locally** (files on Windows) |
| Cline CLI | `~/.cline/data/sessions` (`$CLINE_DIR`, …) | yes, pid and status recorded | yes | `cline --id <id>` | source |
| opencode | `~/.local/share/opencode/opencode.db` (`$OPENCODE_DB`) | yes | yes | `opencode --session <id>` | source |
| Goose | `sessions/sessions.db` in Goose's data folder (`$GOOSE_PATH_ROOT`) | yes, estimated | yes | `goose session --resume --session-id <id>` | source |
| Crush | `<project>/.crush/crush.db`, projects from `projects.json` | yes, estimated | sessions yes; no token totals are recorded, cost "—" | `crush --session <id>` | source |
| Copilot CLI | `~/.copilot/session-state` (`$COPILOT_HOME`) | yes, estimated | yes, tokens arrive when a run ends | `copilot --resume <id>` | public SDK schema, third-party parsers |
| Factory Droid | `~/.factory/sessions` (`$FACTORY_DIR`) | yes, estimated | yes, as session totals | — | third-party parsers |
| pi | `~/.pi/agent/sessions` (`$PI_CODING_AGENT_DIR`) | yes, estimated | yes | `pi --session <id>` | source |
| Roo Code CLI | `~/.vscode-mock/global-storage/tasks` | yes, estimated | tokens yes; no model name is recorded, cost "—" | `roo --session-id <id>` | source |
| Continue CLI | `~/.continue/sessions` (`$CONTINUE_GLOBAL_DIR`) | yes, estimated | session totals; no model name is recorded, cost "—" | — | source |
| Amp | `~/.local/share/amp/threads` (`$AMP_DATA_DIR`) | no (threads name no folder) | yes | — | third-party parsers |
| Kiro CLI | `~/.kiro/sessions/cli` (`$KIRO_HOME`) | yes, estimated | sessions yes; billed in credits, cost "—" | `kiro-cli chat --resume-id <id>` | third-party parser |
| Cursor CLI | `~/.cursor/projects/*/agent-transcripts` | no | list and timeline only, no tokens | — | third-party parser |
| Aider | `.aider.chat.history.md` of a running `aider` | yes, estimated | no | — | source |

### Check it on your machine
Reports from macOS and Linux, and for any tool marked unverified, are welcome. With [Rust](https://rustup.rs) installed:
```bash
git clone https://github.com/mintsoft-opensource/agent-dash && cd agent-dash
cargo run -p agent-dash-core --example snapshot -- --verify
```
It prints one line per tool: whether it was found, how many session files it has, and what reading one of them gave (records, records of an unknown kind, failures, records with tokens). It prints no names, paths, titles, ids or text from a session, so you can paste the output into an issue as it is. `parse errors` and `nothing read` are the results worth reporting.

## How it works
AGENT-DASH only reads files the agent CLIs already write. It never talks to a tool or to an API, and it never opens a tool's sign-in, credential, key or lock files (a lock is recognised by its file name only). SQLite databases are opened read-only, without creating any file next to them. The only network request is the update check, sent to GitHub when you press its button.

Every tool is read by its own provider; the table above says where. For Claude Code:

| Source | Used for |
|---|---|
| `~/.claude/sessions/<pid>.json` | Running sessions and their status. Stale files are dropped by checking the PID and its start time |
| `~/.claude/projects/*/<session>.jsonl` | Tokens, model, title, branch, turns, tools and the timeline, read incrementally. Usage is counted once per message |
| `~/.claude/projects/*/<session>/subagents/*.jsonl` | Subagent tokens, type and state |
| `~/.claude/history.jsonl` | Recent sessions that ended |
| `skills/*/SKILL.md`, `agents/**/*.md`, `plugins/installed_plugins.json` | Skills and agents (the other tools' own `skills` folders and the shared `~/.agents/skills` are read the same way) |
| The process table | Whether a session is alive, and the CPU and memory of its process tree |

Choose another Claude Code folder in Settings, or set `CLAUDE_CONFIG_DIR` before launching; the other tools are found through their own variables. None of these files is a public interface and each may change between releases of its tool; fields AGENT-DASH does not recognise are ignored. Where a tool keeps no record of what runs, a session counts as running while a process of that tool sits in the session's folder, and its status is an estimate.

The **usage index** (a cache of per-day totals built in the background from every transcript of every tool that is switched on) and the app's preferences live in the app's own data folder, never inside the Claude Code folder.

**Upgrading from v0.0.1 (agent-gui):** the app identifier changed to `com.mintsoft.agentdash`, so the app data folder is a new one. The usage index is rebuilt from the transcripts on first start, and preferences and the window position start from their defaults. Nothing in the Claude Code folder is touched.

**Deleting** a skill or agent moves it to an `agent-dash-trash/<time>/` folder next to it (`~/.claude/agent-dash-trash` or `<project>/.claude/agent-dash-trash`), so it can be restored from the app. Items the first release (v0.0.1, then called agent-gui) moved to `agent-gui-trash/` are still listed and can be restored. Only Claude Code's own items can be deleted. A skill installed as a link moves only the link; the folder it points to stays. Plugin items are listed read-only — remove the plugin with `claude plugin uninstall <plugin>`. Running sessions pick up the change after a restart. Nothing is ever deleted for good.

## Development
```bash
npm ci && npm --prefix ui ci
npm run dev                        # Desktop app (Next dev server on :3462 + Tauri)
cargo test --workspace && npm --prefix ui test
cargo run -p agent-dash-core --example snapshot   # Counts of what the app sees, no content
npm run build                      # Installer for the current OS
```
You need [Rust](https://rustup.rs) and the [Tauri system packages](https://v2.tauri.app/start/prerequisites/) for your OS. The UI toolchain needs Node `^20.19` or `>=22.12`.

## Keyboard shortcuts
| Key | Action |
|---|---|
| `Ctrl`/`⌘` + `K` | Command palette |
| `1` `2` `3` `4` | Sessions / Skills & agents / Usage / System |
| `↑` `↓` | Select session |
| `n` | Next session that needs you |
| `Ctrl`/`⌘` + `1`–`6` | Session detail tab |
| `[` `]` | Previous / next detail tab |
| `c` | Copy resume command |
| `t` | Open a terminal in the session folder |
| `o` | Open the session folder |
| `/` | Filter |
| `,` | Settings |
| `?` | Shortcut list |
| `Esc` | Close a dialog, leave a field |

## Design
A dark "phosphor" look with a light mode: three surface tones with hairline borders instead of boxes, blue for selection and live marks only, amber for needs-input, green for working, red for failures and limits. That is the default style, Classic. Two more change the shape and the type but not what a colour means: Terminal (square frames, all monospace, reverse video for the choice) and Soft (rounded surfaces, no hairlines, the system font). Pick one under Settings → Appearance or from the command palette; every theme, accent and mode works in each. In Classic, labels are set in Inter, and numbers, ids, paths, code and the timeline in IBM Plex Mono with tabular figures. Both fonts are bundled, nothing is loaded from a CDN. Text and status colours keep at least 4.5:1 against every surface in every style, theme, accent and mode (checked by a test), and transitions stop when the system or the app asks for reduced motion.

## License
Apache-2.0 · Maintained by MintSoft · Sibling of [pm2-gui](https://github.com/mintsoft-opensource/pm2-gui) and [btop-gui](https://github.com/mintsoft-opensource/btop-gui).

An independent project, not affiliated with or endorsed by Anthropic, OpenAI, Google, Alibaba, GitHub or any other vendor whose tool it reads.

Bundled fonts: [Inter](https://rsms.me/inter/) and [IBM Plex Mono](https://github.com/IBM/plex), both under the SIL Open Font License 1.1 (`ui/public/fonts/Inter-LICENSE.txt`, `@fontsource/ibm-plex-mono`).
