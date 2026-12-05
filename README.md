# agent-gui

> A **cross-platform desktop dashboard for local [Claude Code](https://code.claude.com) sessions** — who is working, who needs you, what it costs, and the skills and agents they load.
> macOS · Windows · Linux. Sibling of [pm2-gui](https://github.com/mintsoft-opensource/pm2-gui) and [btop-gui](https://github.com/mintsoft-opensource/btop-gui).

Apache-2.0 · Maintained by MintSoft · An independent project, not affiliated with or endorsed by Anthropic.

## What it shows
- **Sessions**: every running Claude Code session on this machine — name, AI title, folder, branch, status (**working**, **needs input**, **idle**) and how long it has been in it, model, last activity, token activity trend, tokens and estimated cost
- **Status bar**: how many sessions need your input or are working, total tokens and estimated cost
- **Session detail**: prompts, replies and tool calls as a live timeline; input/output/cache tokens, subagents, PID, version; **COPY RESUME** (`claude --resume <id>`), open a **terminal** or the **folder**
- **Events**: sessions starting, finishing a turn, asking for input and exiting
- **Skills & agents**: everything Claude Code loads — your own (`~/.claude/skills`, `~/.claude/agents`), the projects of running sessions (`<project>/.claude/…`) and plugins. Filter by kind and scope, **delete** your own and project items, and **restore** them from the trash

Costs are estimates at Anthropic API list prices (input, output, 5-minute and 1-hour cache writes, cache reads). Subscription plans are billed differently.

## How it works
agent-gui only reads files Claude Code already writes; it never talks to Claude Code or the API.

| Source | Used for |
|---|---|
| `~/.claude/sessions/<pid>.json` | Running sessions and their status. Stale files are dropped by checking the PID and its start time |
| `~/.claude/projects/*/<session>.jsonl` | Tokens, model, title, branch and the timeline, read incrementally. Usage is counted once per message |
| `~/.claude/projects/*/<session>/subagents/*.jsonl` | Subagent tokens |
| `skills/*/SKILL.md`, `agents/**/*.md`, `plugins/installed_plugins.json` | Skills and agents |

Set `CLAUDE_CONFIG_DIR` before launching to read another folder. These files are not a public interface and may change between Claude Code releases; fields agent-gui does not recognise are ignored.

**Deleting** a skill or agent moves it to an `agent-gui-trash/<time>/` folder next to it (`~/.claude/agent-gui-trash` or `<project>/.claude/agent-gui-trash`), so it can be restored from the app. A skill installed as a link moves only the link; the folder it points to stays. Plugin items are listed read-only — remove the plugin with `claude plugin uninstall <plugin>`. Running sessions pick up the change after a restart.

## Development
```bash
npm ci && npm --prefix ui ci
npm run dev                        # Desktop app (Next dev server + Tauri)
cargo test --workspace && npm --prefix ui test
cargo run -p agent-gui-core --example snapshot   # Print what the app sees, as JSON
npm run build                      # Installer for the current OS
```
The UI toolchain needs Node `^20.19` or `>=22.12`.

## Keyboard shortcuts
| Key | Action |
|---|---|
| `1` `2` | Sessions / Skills & agents |
| `↑` `↓` | Select session |
| `Esc` | Close detail |
| `c` | Copy resume command |
| `t` | Open a terminal in the session folder |
| `o` | Open the session folder |
| `/` | Filter |
| `,` | Settings |

## License
Apache-2.0
