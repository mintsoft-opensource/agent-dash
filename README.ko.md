# AGENT-DASH

**내 컴퓨터에서 돌아가는 코딩 에이전트 CLI 를 한곳에서 보는 데스크톱 대시보드**: Claude Code, Codex CLI, Qwen Code, Gemini CLI 와 그 밖의 14종. 누가 일하는 중인지, 누가 나를 기다리는지, 비용이 얼마인지, 어떤 스킬과 에이전트를 불러오는지 보여 줍니다.

[![CI](https://github.com/mintsoft-opensource/agent-dash/actions/workflows/ci.yml/badge.svg)](https://github.com/mintsoft-opensource/agent-dash/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/mintsoft-opensource/agent-dash)](https://github.com/mintsoft-opensource/agent-dash/releases/latest)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](#라이선스)

![AGENT-DASH: 실행 중인 세션, 세션 상세, 스킬, 사용량, 시스템 부하, 라이트 모드, 디자인 스타일 3가지](docs/media/demo.gif)

<sub>실제 화면이며 프로젝트, 프롬프트, 숫자는 지어낸 것입니다. [고화질 영상 (mp4)](https://github.com/mintsoft-opensource/agent-dash/releases/download/v0.7.0/agent-dash-demo.mp4)</sub>

- **모든 에이전트를 한 목록에.** 작업 중, 입력 필요, 대기 중을 구분하고 세션마다 컨텍스트 크기와 추정 비용을 보여 줍니다.
- **내가 필요한 때를 놓치지 않게.** 입력 요청, 작업 중에 조용해진 세션, 끝난 턴, 연속 오류, 예산을 알립니다. 창을 닫아 트레이에 있어도 알립니다.
- **돈이 어디에 쓰이는지.** 일·프로젝트·모델·에이전트별 추정 비용과 토큰을 보여 주고 CSV 와 JSON 으로 내보냅니다.
- **내 컴퓨터 안에서만.** 도구가 이미 쓰고 있는 파일을 읽습니다. 계정도 텔레메트리도 없고, 네트워크 요청은 직접 누르는 업데이트 확인뿐입니다.

[설치](#설치) · [기능](#기능) · [지원하는 에이전트](#지원하는-에이전트) · [동작 원리](#동작-원리) · [개발](#개발) · [단축키](#단축키) · [English](README.md)

## 설치
[최신 릴리스](https://github.com/mintsoft-opensource/agent-dash/releases/latest)에서 내 시스템에 맞는 파일을 받습니다.

| 시스템 | 파일 |
|---|---|
| macOS, Apple silicon | `agent-dash_<version>_aarch64.dmg` |
| macOS, Intel | `agent-dash_<version>_x64.dmg` |
| Windows | `agent-dash_<version>_x64-setup.exe` 또는 `agent-dash_<version>_x64_en-US.msi` |
| Debian, Ubuntu | `agent-dash_<version>_amd64.deb` |
| Fedora, openSUSE | `agent-dash-<version>-1.x86_64.rpm` |
| 그 밖의 Linux | `agent-dash_<version>_amd64.AppImage` (먼저 실행 권한을 주세요) |

**macOS 앱은 Apple 개발자 인증서로 서명하거나 공증받지 않았습니다.** 그래서 처음 열 때 macOS 가 막습니다. 받은 파일을 믿는다면 앱을 응용 프로그램 폴더로 옮기고 다음을 한 번 실행하세요.
```bash
xattr -dr com.apple.quarantine /Applications/agent-dash.app
```
Windows 설치 파일도 서명하지 않아 SmartScreen 이 확인을 물을 수 있습니다. [직접 빌드](#개발)해도 됩니다.

이제 앱을 실행하세요. 설정할 것은 없습니다. 설치된 도구를 찾아 세션을 보여 줍니다. 첫 사용량 색인은 백그라운드에서 만들며, 기록이 많으면 1분쯤 걸릴 수 있습니다.

## 기능
| | |
|---|---|
| ![세션의 Cost 탭](docs/media/session-cost.jpg) | ![프로젝트 하나를 고른 30일 사용량](docs/media/usage.jpg) |
| ![시스템 부하](docs/media/system.jpg) | ![라이트 모드](docs/media/light.jpg) |
| ![Terminal 스타일](docs/media/style-terminal.jpg) | ![Soft 스타일](docs/media/style-soft.jpg) |

**Sessions (세션)** (`1`)
- 실행 중인 모든 세션의 상태, 컨텍스트 게이지, 최근 60분 기록 띠, 추정 비용. 속이 빈 램프는 세션 파일로 추정한 상태라는 뜻입니다.
- **조용한 세션.** 승인을 기다린다는 사실을 기록하지 않는 CLI 가 많습니다. 작업 중인데 5분 동안(2~20분 중 선택) 아무것도 쓰지 않은 세션은 속이 빈 호박색 램프로 바뀝니다. 나를 기다리고 있거나 명령이 멈췄을 수 있습니다. Claude Code 처럼 기록하는 CLI 는 최소 10분을 기다립니다.
- 왼쪽 위 요약을 누르면 나를 기다리는 세션만 보이고, `n` 을 누르면 하나씩 차례로 이동합니다.
- 상세 탭 6개: **Activity**(현재 턴과 실시간 타임라인), **Tokens**, **Cost**, **Subagents**, **Tools & files**(실패한 호출 포함), **System**(세션의 프로세스 트리).
- 이미 끝난 세션도 똑같이 자세히 볼 수 있습니다.
- **Copy resume** 은 `claude --resume <id>` 나 `codex resume <id>` 처럼 그 도구의 재개 명령을 복사합니다. **Terminal** 과 **Folder** 는 세션의 폴더를 엽니다.

**Skills & agents (스킬과 에이전트)** (`2`)
- Claude Code, Codex CLI, Qwen Code, Gemini CLI, Copilot CLI 가 불러오는 것: 내 것, 프로젝트의 것, 플러그인의 것.
- 최근 30일 동안 얼마나 썼는지 보여 주고, 안 쓴 것만 걸러 볼 수 있습니다. 여러 도구가 함께 쓰는 스킬은 한 번만 나옵니다.
- Claude Code 자신의 항목은 삭제하고 복원할 수 있습니다. 다른 도구의 항목은 읽기 전용입니다.

**Usage (사용량)** (`3`)
- 오늘, 7일, 30일 또는 직접 고른 기간을 일·주·월 단위로 보고, 바로 앞의 같은 일수와 비교합니다.
- Codex CLI 가 알려 주는 요금제 한도(마지막 답변 시점의 사용률과 초기화 시각), CLI 마다 따로 추정한 5시간 구간.
- 프로젝트·모델·CLI 별 사용량, 많이 쓴 세션, 시간 × 요일 히트맵. 줄을 누르면 걸러지고, 내보내기에도 그 필터가 적용됩니다.

**System (시스템)** (`4`)
- 최근 10분의 CPU, 메모리, 스왑, 디스크, 네트워크와 세션별 프로세스 트리의 부하.

**알림, 트레이, 설정**
- 세션이 입력을 기다리거나, 작업 중에 조용해지거나, 긴 턴을 끝내거나, 오류가 이어지거나, 비용 기준을 넘거나, 일·월 예산(전체 또는 CLI 하나)에 이르거나, 요금제 한도가 얼마 남지 않았을 때 알립니다. 알림을 누르면 그 세션이 열립니다. 방해 금지 시간과 1시간 일시 중지가 있고, 그동안 넘긴 예산이나 한도는 끝난 뒤에 알립니다.
- 설정(`,`): 디자인 스타일 3가지, 라이트·다크 모드, 테마, 밀도, 글자 크기, 로그인 시 실행, 예산, 단가표, CLI 별 켜고 끄기. 끈 도구는 아예 읽지 않습니다.
- `Ctrl`/`⌘` + `K` 로 여는 명령 팔레트.

### 비용에 대해
비용은 **API 단가로 계산한 추정치**이며, 기본값은 각 회사의 정가입니다(입력, 출력, 캐시 쓰기, 캐시 읽기. OpenAI 와 Gemini 모델의 긴 컨텍스트 단가는 반영하지만 Claude Haiku 5.5 의 것은 아직 반영하지 않아, 100K 토큰이 넘는 프롬프트는 실제보다 낮게 추정합니다). 구독 요금제는 다르게 청구됩니다. 크레딧으로 청구하는 도구나 정가를 알 수 없는 모델은 비용 대신 "—" 로 표시합니다. Settings → Data 에서 단가를 바꾸거나 그런 모델의 단가를 추가할 수 있고, 지난 사용량에도 적용됩니다.

## 지원하는 에이전트
Claude Code, Codex CLI, Qwen Code, Antigravity 는 Windows 컴퓨터의 실제 데이터로 확인했고, Claude Code 와 Codex CLI 는 macOS 에서도 확인했습니다. 나머지는 도구의 소스 코드를 보고 만들었거나, 소스가 공개되지 않은 도구는 아래에 적은 공개 스키마나 서드파티 파서를 보고 만들었으며, 지어낸 예시 데이터로만 시험했습니다. 그 도구가 설치된 컴퓨터에서 확인한 것은 없으니 미검증으로 봐 주세요.

| 에이전트 | 읽는 데이터 | 실행 중인 세션 | 끝난 세션과 사용량 | 재개 명령 | 근거 |
|---|---|---|---|---|---|
| Claude Code | `~/.claude` (`$CLAUDE_CONFIG_DIR`) | 예, 도구가 상태를 기록 | 예 | `claude --resume <id>` | **직접 확인** |
| Codex CLI | `~/.codex` (`$CODEX_HOME`), `.jsonl.zst` 를 포함한 rollout | 예, 작업 중 / 대기 중은 추정 | 예, OpenAI 정가 | `codex resume <id>` | **직접 확인** (끝난 세션과 사용량. 실행 중인 세션은 지어낸 데이터로만) |
| Qwen Code | `~/.qwen` (`$QWEN_HOME`, `$QWEN_RUNTIME_DIR`) | 예, 추정 | 예. 정가가 없는 모델은 "—" | `qwen --resume <id>` | **직접 확인** (끝난 세션과 사용량) |
| Gemini CLI | `~/.gemini` (`$GEMINI_CLI_HOME`) | 예, 추정 | 예, Gemini 정가 | `gemini --resume <id>` | 소스 |
| Antigravity | `~/.gemini/antigravity`: 대화 이름과 시각, `brain/` 의 문서 | 추정, 폴더와 프로세스는 없음 (지어낸 데이터로만) | 목록, 제목, 문서 요약. 대화가 암호화되어 프롬프트, 토큰, 비용, 프로젝트는 없음 | — | **직접 확인** (Windows 의 파일) |
| Cline CLI | `~/.cline/data/sessions` (`$CLINE_DIR`, …) | 예, pid 와 상태를 기록 | 예 | `cline --id <id>` | 소스 |
| opencode | `~/.local/share/opencode/opencode.db` (`$OPENCODE_DB`) | 예 | 예 | `opencode --session <id>` | 소스 |
| Goose | Goose 데이터 폴더의 `sessions/sessions.db` (`$GOOSE_PATH_ROOT`) | 예, 추정 | 예 | `goose session --resume --session-id <id>` | 소스 |
| Crush | `<project>/.crush/crush.db`, 프로젝트는 `projects.json` 에서 | 예, 추정 | 세션은 예. 토큰 합계를 기록하지 않아 비용 "—" | `crush --session <id>` | 소스 |
| Copilot CLI | `~/.copilot/session-state` (`$COPILOT_HOME`) | 예, 추정 | 예, 토큰은 실행이 끝날 때 기록됨 | `copilot --resume <id>` | 공개 SDK 스키마, 서드파티 파서 |
| Factory Droid | `~/.factory/sessions` (`$FACTORY_DIR`) | 예, 추정 | 예, 세션 합계로 | — | 서드파티 파서 |
| pi | `~/.pi/agent/sessions` (`$PI_CODING_AGENT_DIR`) | 예, 추정 | 예 | `pi --session <id>` | 소스 |
| Roo Code CLI | `~/.vscode-mock/global-storage/tasks` | 예, 추정 | 토큰은 예. 모델 이름을 기록하지 않아 비용 "—" | `roo --session-id <id>` | 소스 |
| Continue CLI | `~/.continue/sessions` (`$CONTINUE_GLOBAL_DIR`) | 예, 추정 | 세션 합계. 모델 이름을 기록하지 않아 비용 "—" | — | 소스 |
| Amp | `~/.local/share/amp/threads` (`$AMP_DATA_DIR`) | 아니요 (스레드에 폴더가 없음) | 예 | — | 서드파티 파서 |
| Kiro CLI | `~/.kiro/sessions/cli` (`$KIRO_HOME`) | 예, 추정 | 세션은 예. 크레딧으로 청구되어 비용 "—" | `kiro-cli chat --resume-id <id>` | 서드파티 파서 |
| Cursor CLI | `~/.cursor/projects/*/agent-transcripts` | 아니요 | 목록과 타임라인만, 토큰 없음 | — | 서드파티 파서 |
| Aider | 실행 중인 `aider` 의 `.aider.chat.history.md` | 예, 추정 | 아니요 | — | 소스 |

### 내 컴퓨터에서 확인하기
macOS 와 Linux, 그리고 미검증으로 표시한 모든 도구의 확인 결과를 환영합니다. [Rust](https://rustup.rs) 가 설치되어 있다면:
```bash
git clone https://github.com/mintsoft-opensource/agent-dash && cd agent-dash
cargo run -p agent-dash-core --example snapshot -- --verify
```
도구마다 한 줄씩 출력합니다. 찾았는지, 세션 파일이 몇 개인지, 그중 하나를 읽은 결과(레코드 수, 모르는 종류의 레코드, 실패, 토큰이 있는 레코드)를 보여 줍니다. 이름, 경로, 제목, id, 세션의 글은 출력하지 않으므로 결과를 그대로 이슈에 붙여도 됩니다. `parse errors` 와 `nothing read` 가 나오면 알려 주세요.

## 동작 원리
AGENT-DASH 는 에이전트 CLI 가 이미 쓰고 있는 파일을 읽기만 합니다. 도구나 API 와 통신하지 않고, 도구의 로그인·자격 증명·키·잠금 파일은 절대 열지 않습니다(잠금은 파일 이름으로만 알아봅니다). SQLite 데이터베이스는 읽기 전용으로 열고 옆에 어떤 파일도 만들지 않습니다. 네트워크 요청은 버튼을 눌렀을 때 GitHub 에 보내는 업데이트 확인뿐입니다.

도구마다 전용 provider 가 읽으며, 어디를 읽는지는 위 표에 있습니다. Claude Code 의 경우:

| 원본 | 쓰임 |
|---|---|
| `~/.claude/sessions/<pid>.json` | 실행 중인 세션과 상태. PID 와 시작 시각을 확인해 오래된 파일은 버립니다 |
| `~/.claude/projects/*/<session>.jsonl` | 토큰, 모델, 제목, 브랜치, 턴, 도구, 타임라인. 늘어난 만큼만 이어서 읽고, 사용량은 메시지마다 한 번만 셉니다 |
| `~/.claude/projects/*/<session>/subagents/*.jsonl` | 서브에이전트의 토큰, 종류, 상태 |
| `~/.claude/history.jsonl` | 최근에 끝난 세션 |
| `skills/*/SKILL.md`, `agents/**/*.md`, `plugins/installed_plugins.json` | 스킬과 에이전트 (다른 도구의 `skills` 폴더와 공용 `~/.agents/skills` 도 같은 방식으로 읽습니다) |
| 프로세스 표 | 세션이 살아 있는지, 그 프로세스 트리의 CPU 와 메모리 |

Claude Code 폴더가 다른 곳에 있으면 설정에서 고르거나, 실행하기 전에 `CLAUDE_CONFIG_DIR` 을 지정하세요. 다른 도구는 각자의 환경 변수로 찾습니다. 이 파일들은 공개 인터페이스가 아니어서 도구의 버전에 따라 바뀔 수 있고, AGENT-DASH 가 모르는 필드는 무시합니다. 무엇이 실행 중인지 기록하지 않는 도구는, 그 도구의 프로세스가 세션 폴더에 있는 동안 실행 중으로 보고 상태는 추정합니다.

**사용량 색인**(켜 둔 모든 도구의 기록으로 백그라운드에서 만드는 일별 합계 캐시)과 앱 설정은 앱 자신의 데이터 폴더에 두고, Claude Code 폴더에는 두지 않습니다.

**v0.0.1 (agent-gui) 에서 올릴 때:** 앱 식별자가 `com.mintsoft.agentdash` 로 바뀌어 앱 데이터 폴더도 새로 생깁니다. 사용량 색인은 처음 실행할 때 기록에서 다시 만들고, 설정과 창 위치는 기본값으로 시작합니다. Claude Code 폴더는 건드리지 않습니다.

스킬이나 에이전트를 **삭제**하면 그 옆의 `agent-dash-trash/<time>/` 폴더(`~/.claude/agent-dash-trash` 또는 `<project>/.claude/agent-dash-trash`)로 옮기므로 앱에서 복원할 수 있습니다. 첫 릴리스(v0.0.1, 당시 이름 agent-gui)가 `agent-gui-trash/` 로 옮긴 항목도 계속 보이고 복원할 수 있습니다. 삭제할 수 있는 것은 Claude Code 자신의 항목뿐입니다. 링크로 설치한 스킬은 링크만 옮기고, 링크가 가리키는 폴더는 그대로 둡니다. 플러그인 항목은 읽기 전용이며, 없애려면 `claude plugin uninstall <plugin>` 으로 플러그인을 제거하세요. 실행 중인 세션에는 다시 시작한 뒤 반영됩니다. 완전히 지우는 일은 없습니다.

## 개발
```bash
npm ci && npm --prefix ui ci
npm run dev                        # 데스크톱 앱 (:3462 의 Next 개발 서버 + Tauri)
cargo test --workspace && npm --prefix ui test
cargo run -p agent-dash-core --example snapshot   # 앱이 보는 것의 개수만, 내용은 없음
npm run build                      # 현재 OS 용 설치 파일
```
[Rust](https://rustup.rs) 와 내 OS 에 맞는 [Tauri 시스템 패키지](https://v2.tauri.app/start/prerequisites/)가 필요합니다. UI 도구에는 Node `^20.19` 또는 `>=22.12` 가 필요합니다.

## 단축키
| 키 | 동작 |
|---|---|
| `Ctrl`/`⌘` + `K` | 명령 팔레트 |
| `1` `2` `3` `4` | Sessions / Skills & agents / Usage / System |
| `↑` `↓` | 세션 선택 |
| `n` | 나를 기다리는 다음 세션 |
| `Ctrl`/`⌘` + `1`–`6` | 세션 상세 탭 |
| `[` `]` | 이전 / 다음 상세 탭 |
| `c` | 재개 명령 복사 |
| `t` | 세션 폴더에서 터미널 열기 |
| `o` | 세션 폴더 열기 |
| `/` | 걸러 보기 |
| `,` | 설정 |
| `?` | 단축키 목록 |
| `Esc` | 대화상자 닫기, 입력란 나가기 |

## 디자인
라이트 모드도 있는 어두운 "인광" 화면입니다. 상자 대신 가는 테두리와 세 단계의 바탕색을 쓰고, 파랑은 선택과 실시간 표시에만, 호박색은 입력 필요, 초록은 작업 중, 빨강은 실패와 한도에 씁니다. 이것이 기본 스타일인 Classic 입니다. 나머지 둘은 모양과 글꼴을 바꾸지만 색의 뜻은 바꾸지 않습니다. Terminal 은 네모난 틀에 모두 고정폭 글꼴을 쓰고 선택을 반전으로 표시하며, Soft 는 둥근 바탕에 가는 선 없이 시스템 글꼴을 씁니다. Settings → Appearance 나 명령 팔레트에서 고르고, 모든 테마·강조색·모드를 어느 스타일에서나 쓸 수 있습니다. Classic 에서 라벨은 Inter 로, 숫자·id·경로·코드·타임라인은 자릿수 폭이 같은 IBM Plex Mono 로 보여 줍니다. 두 글꼴 모두 앱에 들어 있어 CDN 에서 불러오는 것이 없습니다. 글자와 상태 색은 모든 스타일·테마·강조색·모드의 모든 바탕에서 대비 4.5:1 이상을 유지하며(테스트로 확인), 시스템이나 앱에서 동작 줄이기를 켜면 전환 효과가 멈춥니다.

## 라이선스
Apache-2.0 · Maintained by MintSoft · 자매 프로젝트: [pm2-gui](https://github.com/mintsoft-opensource/pm2-gui), [btop-gui](https://github.com/mintsoft-opensource/btop-gui)

독립 프로젝트이며 Anthropic, OpenAI, Google, Alibaba, GitHub 를 비롯해 이 앱이 읽는 도구의 어떤 제공사와도 관계가 없고 보증을 받지 않았습니다.

함께 들어 있는 글꼴: [Inter](https://rsms.me/inter/), [IBM Plex Mono](https://github.com/IBM/plex). 둘 다 SIL Open Font License 1.1 을 따릅니다(`ui/public/fonts/Inter-LICENSE.txt`, `@fontsource/ibm-plex-mono`).
