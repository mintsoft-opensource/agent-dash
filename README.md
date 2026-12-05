# AGENT-DASH

> A **cross-platform desktop dashboard for local [Claude Code](https://code.claude.com) sessions** — who is working, who needs you, what it costs, and the skills and agents they load.
> macOS · Windows · Linux. Sibling of [pm2-gui](https://github.com/mintsoft-opensource/pm2-gui) and [btop-gui](https://github.com/mintsoft-opensource/btop-gui).

Apache-2.0 · Maintained by MintSoft · An independent project, not affiliated with or endorsed by Anthropic.

## What it shows
- **Sessions** (`1`): a resizable list on the left — status lamp (**working**, **needs input**, **idle**), context gauge, a 60-minute "turn tape" and estimated cost per session — and the selected session on the right. Below the list, **recent** sessions that already ended, with **COPY RESUME** and **FOLDER**.
- **Session detail**: a compact header (agent, name, title, status, context gauge, estimated cost, **COPY RESUME** / **TERMINAL** / **FOLDER**) over six tabs:
  **ACTIVITY** (current turn, running tools, last tool, live turn-grouped timeline with YOU/AI/TOOL/ERR filters) ·
  **TOKENS** (input, output, cache read, cache write 5m/1h, cache hit ratio, per model, tokens per 5 minutes, context size with compactions) ·
  **COST** (by category and model, over time, $/h, share of today, the prices used) ·
  **AGENTS** (subagents with type, model, tokens, cost, state) ·
  **TOOLS & FILES** (tool ranking with failures, files touched, failed calls) ·
  **SYSTEM** (the session's process tree: CPU, memory, child processes).
- **Summary strip**: sessions needing input or working, today's estimated cost, fresh vs cache tokens, burn rate of the current 5-hour block, and compact CPU / memory / network sparklines.
- **Skills & agents** (`2`): everything Claude Code loads — yours, the projects of running sessions, and plugins, grouped per plugin — with how often the model called each one in the last 30 days and an "unused 30d" filter. **Delete** your own and project items, **restore** them from the trash.
- **Usage** (`3`): estimated cost and tokens for today / 7 days / 30 days / a custom range, by day, week or month; by project, model and agent; top sessions; an hour × weekday heatmap; CSV / JSON export.
- **System** (`4`): CPU (total and per core), memory, swap, disks, network and the load of each session's process tree over the last 10 minutes.
- **Notifications and tray**: a session needs input, finished a long turn, hit a streak of tool errors, passed a cost threshold, or a daily / monthly budget is reached. Quiet hours, a one-hour pause, and a tray menu that lists the sessions waiting for you.
- **Settings** (`,`): refresh interval, launch at login, tray behaviour, always on top, theme, density, text size, accent, notifications, budgets, the Claude Code folder, the usage index, the price list, and a read-only update check.
- **Command palette** (`Ctrl`/`⌘` + `K`) and a shortcut list (`?`).

Costs are **estimates at Anthropic API list prices** (input, output, 5-minute and 1-hour cache writes, cache reads). Subscription plans are billed differently.

## How it works
AGENT-DASH only reads files Claude Code already writes. It never talks to Claude Code or the API. The only network request is the update check, sent to GitHub when you press its button.

| Source | Used for |
|---|---|
| `~/.claude/sessions/<pid>.json` | Running sessions and their status. Stale files are dropped by checking the PID and its start time |
| `~/.claude/projects/*/<session>.jsonl` | Tokens, model, title, branch, turns, tools and the timeline, read incrementally. Usage is counted once per message |
| `~/.claude/projects/*/<session>/subagents/*.jsonl` | Subagent tokens, type and state |
| `~/.claude/history.jsonl` | Recent sessions that ended |
| `skills/*/SKILL.md`, `agents/**/*.md`, `plugins/installed_plugins.json` | Skills and agents |
| The process table | Whether a session is alive, and the CPU and memory of its process tree |

Choose another Claude Code folder in Settings, or set `CLAUDE_CONFIG_DIR` before launching. These files are not a public interface and may change between Claude Code releases; fields AGENT-DASH does not recognise are ignored.

The **usage index** (a cache of per-day totals built in the background from every transcript) and the app's preferences live in the app's own data folder, never inside the Claude Code folder.

**Upgrading from v0.0.1 (agent-gui):** the app identifier changed to `com.mintsoft.agentdash`, so the app data folder is a new one. The usage index is rebuilt from the transcripts on first start, and preferences and the window position start from their defaults. Nothing in the Claude Code folder is touched.

**Deleting** a skill or agent moves it to an `agent-dash-trash/<time>/` folder next to it (`~/.claude/agent-dash-trash` or `<project>/.claude/agent-dash-trash`), so it can be restored from the app. Items the first release (v0.0.1, then called agent-gui) moved to `agent-gui-trash/` are still listed and can be restored. A skill installed as a link moves only the link; the folder it points to stays. Plugin items are listed read-only — remove the plugin with `claude plugin uninstall <plugin>`. Running sessions pick up the change after a restart. Nothing is ever deleted for good.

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

## License
Apache-2.0
