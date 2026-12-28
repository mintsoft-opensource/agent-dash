# AGENT-DASH

> A **cross-platform desktop dashboard for the coding-agent CLIs running on your machine** — [Claude Code](https://code.claude.com), Codex CLI, Qwen Code, Gemini CLI and fourteen more. Who is working, who needs you, what it costs, and the skills and agents they load.
> macOS · Windows · Linux. Sibling of [pm2-gui](https://github.com/mintsoft-opensource/pm2-gui) and [btop-gui](https://github.com/mintsoft-opensource/btop-gui).

Apache-2.0 · Maintained by MintSoft · An independent project, not affiliated with or endorsed by Anthropic, OpenAI, Google, Alibaba, GitHub or any other vendor whose tool it reads.

## What it shows
- **Sessions** (`1`): a resizable list on the left — the agent's mark and name, a status lamp (**working**, **needs input**, **idle**; drawn hollow when the status is estimated from the session file), context gauge, a 60-minute "turn tape" and estimated cost per session — and the selected session on the right. Filter chips (`All · Claude 4 · Codex 1 …`) appear for the agents found on this machine. Below the list, **recent** sessions that already ended, with **Details** (the same tabs as a running session, read once from its file), **Copy resume** and **Folder**.
- **Session detail**: a compact header (agent, name, title, status, context gauge, estimated cost, **Copy resume** / **Terminal** / **Folder**) over six tabs:
  **Activity** (current turn, running tools, last tool, live turn-grouped timeline with You/AI/Tool/Err filters) ·
  **Tokens** (input, output, cache read, cache write 5m/1h, cache hit ratio, per model, tokens per 5 minutes, context size with compactions) ·
  **Cost** (by category and model, over time, $/h, share of today, the prices used) ·
  **Agents** (subagents with type, model, tokens, cost, state) ·
  **Tools & files** (tool ranking with failures, files touched, failed calls) ·
  **System** (the session's process tree: CPU, memory, child processes).
  **Copy resume** copies the tool's own command (`claude --resume <id>`, `codex resume <id>`, …) where the tool has one.
- **Summary strip**: sessions needing input or working, today's estimated cost, fresh vs cache tokens, burn rate of the current 5-hour block, and compact CPU / memory / network sparklines.
- **Skills & agents** (`2`): everything Claude Code, Codex CLI, Qwen Code, Gemini CLI and Copilot CLI load — yours, the projects of running sessions, and plugins, grouped per plugin — with a filter per tool, how often each one was used in the last 30 days (called by the model, or typed by you as a slash command) and an "unused 30d" filter. A skill several tools share (`~/.agents/skills`, or links to it) is listed once with a "used by" badge per tool. **Delete** your own and project items of Claude Code, **restore** them from the trash; items of other tools are read-only.
- **Usage** (`3`): estimated cost and tokens for today / 7 days / 30 days / a custom range, by day, week or month; by project, model and agent CLI; top sessions; an hour × weekday heatmap; CSV / JSON export (with the agent of each row). Click a project, model or agent to show only that one; filters combine, and the export follows them. Cost and tokens are compared with the same number of days before the range. The range, grouping and metric are kept across restarts.
- **System** (`4`): CPU (total and per core), memory, swap, disks, network and the load of each session's process tree over the last 10 minutes.
- **Notifications and tray**: a session needs input, finished a long turn, hit a streak of tool errors, passed a cost threshold, or a daily / monthly budget is reached — overall or for one agent CLI. Notifications are decided by the app itself, so they keep coming while the window is hidden in the tray; clicking one opens its session. Quiet hours, a one-hour pause, and a tray menu that lists the sessions waiting for you.
- **Settings** (`,`): refresh interval, launch at login, tray behaviour, always on top, light / dark mode, theme (phosphor, amber, matrix), accent, scanlines (off by default), density, text size, reduced motion, notifications, budgets (overall and per agent CLI), the Claude Code folder, the usage index, the price list (change a price, or add a model the list does not have), a read-only update check, and **Agents**: every supported tool with found / not found, its data folder and a switch. A tool that is off is not read at all.
- **Command palette** (`Ctrl`/`⌘` + `K`) and a shortcut list (`?`).

Costs are **estimates at API prices**, by default each vendor's list prices (input, output, cache writes, cache reads; the long-context tier of the OpenAI and Gemini models that have one). Subscription plans are billed differently. A tool billed in credits, or a model with no known list price, shows "—" instead of a cost. You can change any price, or add one for such a model, in Settings → Data; it applies to past usage too.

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
cargo run -p agent-dash-core --example snapshot   # Print what the app sees, as JSON
npm run build                      # Installer for the current OS
```
The UI toolchain needs Node `^20.19` or `>=22.12`.

## Keyboard shortcuts
| Key | Action |
|---|---|
| `Ctrl`/`⌘` + `K` | Command palette |
| `1` `2` `3` `4` | Sessions / Skills & agents / Usage / System |
| `↑` `↓` | Select session |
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
A dark "phosphor" look with a light mode: three surface tones with hairline borders instead of boxes, blue for selection and live marks only, amber for needs-input, green for working, red for failures and limits. Labels are set in Inter, and numbers, ids, paths, code and the timeline in IBM Plex Mono with tabular figures. Both fonts are bundled, nothing is loaded from a CDN. Text and status colours keep at least 4.5:1 against every surface in every theme, accent and mode (checked by a test), and transitions stop when the system or the app asks for reduced motion.

## License
Apache-2.0

Bundled fonts: [Inter](https://rsms.me/inter/) and [IBM Plex Mono](https://github.com/IBM/plex), both under the SIL Open Font License 1.1 (`ui/public/fonts/Inter-LICENSE.txt`, `@fontsource/ibm-plex-mono`).
