# AGENT-DASH PRD

> 앱 이름은 AGENT-DASH, crate·패키지·식별자 이름은 `agent-dash`다(v0.0.1까지는 `agent-gui`).

> 로컬에서 실행 중인 에이전트 CLI(Claude Code, Codex CLI, Qwen Code, Gemini CLI 등 18종) 세션 전체와 설치된 스킬·에이전트, 사용량, 시스템 부하를 한 창에서 보고 관리하는 크로스플랫폼(macOS·Windows·Linux) 데스크톱 GUI.
> 형제 프로젝트: `pm2-gui`, `btop-gui` (같은 스택·디자인). Anthropic·OpenAI·Google 등 어느 도구 제작사와도 무관한 독립 프로젝트.

## 1. 문제
- 터미널 창·분할 패인마다 Claude Code나 Codex 같은 에이전트 CLI를 여러 개 띄워 쓰면 "어느 세션이 끝났는지 / 승인을 기다리는지 / 얼마나 썼는지"를 알려면 패인을 하나씩 확인해야 한다.
- 토큰·비용은 세션 안에서만 보이고, 여러 세션·프로젝트를 합친 시야가 없다.
- 입력을 기다리는 세션을 놓치면 그 시간만큼 작업이 멈춘다.

## 2. 대상 사용자
- 에이전트 CLI 세션을 동시에 2개 이상 돌리는 개발자, 특히 도구를 섞어 쓰는 사람 (1차: MintSoft 내부, PaneSticker 사용자).

## 3. 목표 / 비목표
**목표 (v0.1 MVP)**
1. 실행 중인 세션 목록과 상태를 실시간(≤2초 지연)으로 보여준다.
2. 세션별·전체 토큰 사용량과 예상 비용을 보여준다.
3. 세션을 고르면 대화·툴 호출 타임라인을 보여준다.
4. 설치된 스킬·에이전트(사용자·프로젝트·플러그인)를 보여주고, 사용자·프로젝트 항목은 휴지통으로 삭제·복원한다. 최근 30일 사용 횟수(모델의 호출 + 직접 입력한 슬래시 명령)로 안 쓰는 항목을 찾는다.
5. 입력 대기·긴 턴 종료·툴 오류 연속·비용 한도·예산 도달을 데스크톱 알림과 트레이로 알린다.
6. 모든 transcript를 백그라운드로 인덱싱해 기간별·프로젝트별·모델별 추정 비용을 보여준다.
7. 끝난 세션을 다시 찾아 resume 명령을 복사할 수 있다.
8. 세션이 쓰는 CPU·메모리와 시스템 전체 부하를 보여준다.
9. macOS(arm64·x64)·Windows·Linux 설치본을 릴리스한다.
10. Claude Code 외 에이전트 CLI 16종을 같은 화면에서 본다: 도구마다 provider 하나, 세션에 glyph와 이름, 도구별 필터, 사용량·끝난 세션·스킬 목록에 도구 구분, 설정에서 도구별 on/off.

**비목표 (v0.1)**
- 세션 제어(메시지 전송, 승인/거절, 중단). 내부 named pipe·소켓 프로토콜은 쓰지 않는다.
- 원격 서버 세션 (v0.5 이후 btop-gui WebSocket 에이전트 방식으로 검토).
- Antigravity 대화 내용(암호화돼 있어 읽지 않는다. v0.5부터 목록과 작업 문서만). 그리고 Claude Code 외 도구의 실기 검증: 실데이터로 확인한 것은 Claude Code·Codex CLI·Qwen Code뿐이고 나머지는 소스·서드파티 파서 근거의 "미검증" 지원이다(README 표).
- 영구 삭제, 원격 전송. 네트워크 요청은 사용자가 누른 업데이트 확인뿐이다.

## 4. 데이터 소스
모두 **읽기 전용**(Claude Code 스킬·에이전트 휴지통 이동만 예외). 도구마다 provider(`crates/core/src/providers/`)가 하나씩 있고, 아래 표는 Claude Code의 것이다. Claude Code 설정 디렉터리 = `$CLAUDE_CONFIG_DIR` 가 있으면 그것, 없으면 `~/.claude` (3 OS 공통).

| 소스 | 용도 | 비고 |
|---|---|---|
| `sessions/<pid>.json` | 실행 중 세션 레지스트리: `pid`, `sessionId`, `cwd`, `name`, `status`(busy·idle·waiting), `version`, `startedAt`, `statusUpdatedAt`, `kind`, `entrypoint` | 세션 목록의 1차 소스 |
| `projects/<인코딩된 cwd>/<sessionId>.jsonl` | 대화 로그: `type`(user/assistant/system/ai-title…), `timestamp`, `cwd`, `gitBranch`, `message.model`, `message.usage`(input/output/cache 토큰) | 바뀐 부분만 offset으로 이어 읽기 |
| `projects/*/<sessionId>/subagents/*.jsonl` | 서브에이전트 타입·설명·모델·토큰·실행 여부 | |
| `history.jsonl` | 끝난 세션: `display`, `timestamp`, `project`, `sessionId` | `sessionId` 없는 옛 줄은 건너뜀. 제목은 transcript 끝 256KB에서만 찾음 |
| 프로세스 테이블 (`sysinfo`) | PID 생존·시작 시각 확인, 남은 json(비정상 종료) 걸러내기, 세션 프로세스 트리의 CPU·메모리 | `procStart` 는 OS마다 형식이 달라 불투명 값으로 취급 |
| `skills/*/SKILL.md`, `agents/**/*.md`, `plugins/installed_plugins.json` | 스킬·에이전트 목록 | 사용자·실행 중 세션 프로젝트·플러그인 |

**다른 도구**: 세션의 `agent`는 provider id이고 세션 key는 `<agent>:<session id>`다. 도구별 폴더·형식·근거는 README "Supported agents" 표와 각 provider 파일 doc에 둔다.

| 종류 | 도구 | 읽는 방식 |
|---|---|---|
| 줄 단위 JSONL | Codex CLI(`.zst` 포함), Qwen Code, Gemini CLI, Copilot CLI, pi, Factory Droid, Kiro CLI, Cursor CLI | offset 증분 또는 스트리밍 |
| 통째로 다시 쓰는 JSON | Cline CLI, Continue CLI, Roo Code CLI, Amp | 바뀌면 전체를 다시 읽음 |
| SQLite | opencode, Goose, Crush | 읽기 전용(rollback journal DB는 `mode=ro`, WAL DB는 `-wal`·`-shm`이 둘 다 있을 때만 `mode=ro`, 아니면 `immutable=1`), query마다 짧은 트랜잭션. cargo feature `sqlite`(기본 on, bundled) |
| 파일 이름·시각 + 작업 문서 | Antigravity | 대화는 암호화돼 있어 열지 않고 `brain/`의 문서와 metadata만 읽음 |
| markdown | Aider | 실행 중인 `aider`의 `.aider.chat.history.md` 끝부분만 |

- 실행 중 판정: 도구가 pid·상태를 기록하면(Claude Code, Cline) 그것을 쓰고, 아니면 "그 도구의 프로세스가 세션 폴더에 있고 파일이 프로세스 시작 뒤에 쓰였다"로 판정한다. 이때 상태는 마지막 레코드로 추정한 값이고 UI에 추정임을 표시한다(속이 빈 램프). Amp·Cursor CLI는 폴더를 알 수 없어 끝난 세션으로만 나온다.
- resume 명령은 확인된 도구만 제공한다(없으면 버튼 비활성).
- 스킬: Claude Code·Codex CLI·Qwen Code·Gemini CLI·Copilot CLI의 스킬 폴더. 여러 도구가 공유하는 `~/.agents/skills`는 한 번만 보여 주고 "used by" 배지를 단다.

**앱이 쓰는 파일**: 사용량 인덱스 캐시(`usage-<hash>.json`), 환경설정, 창 위치는 Tauri 앱 데이터 폴더에만 둔다. 설정 디렉터리 아래에는 쓰지 않는다. 변경이 없는 transcript는 다시 읽지 않는다(0바이트).

**보안 규칙**: 인증·자격 증명·key·lock 파일(`sessions/*.key`, Codex `auth.json`, Qwen `oauth_creds.json`, Cursor `store.db` 등)은 열지 않는다. lock은 파일 이름만 본다. 계정 id(Codex `creator_user_id`·`creator_account_id` 등)와 메시지 본문 속 비밀값을 UI로 보내지 않는다. 경로는 UI에서 받지 않고 Rust가 레지스트리 기준으로만 찾는다(pm2-gui의 로그 경로 규칙과 동일).

## 5. 크로스플랫폼 요구사항
| 항목 | macOS | Windows | Linux |
|---|---|---|---|
| 설정 디렉터리 | `~/.claude` | `%USERPROFILE%\.claude` | `~/.claude` (`$XDG_CONFIG_HOME` 사용 여부는 검증 항목) |
| cwd 경로 인코딩 (`projects/` 하위 폴더명) | `/Users/a/b` → `-Users-a-b` (추정) | `D:\a\b` → `D--a-b` (확인됨) | macOS와 동일 (추정) |
| 변경 감지 | 폴링 + offset 증분 읽기 | 같음 | 같음 (inotify 감시 한도 문제 없음) |
| PID 생존 확인 | `sysinfo` | `sysinfo` | `sysinfo` |
| "터미널에서 열기" | `open -a Terminal <cwd>` (iTerm 설정 가능) | `wt -d <cwd>` → 없으면 `cmd /c start` | `$TERMINAL` → `x-terminal-emulator` → `gnome-terminal`/`konsole` 순 |
| 설치본 | `.dmg` (aarch64, x86_64) | `.msi`/`.exe` | `.AppImage`, `.deb` |

**검증 필요 (Windows에서만 확인됨)**: macOS·Linux 실기에서 ① `sessions/<pid>.json` 존재·필드 ② `projects/` 폴더명 인코딩 규칙 ③ WSL 안에서 띄운 세션이 Windows 쪽에서 보이는지(별도 `~/.claude` 라 안 보일 가능성 높음 → v0.1은 미지원 명시). 결과는 테스트 fixture(`crates/core/tests/fixtures/<os>/`)로 저장해 CI 3 OS에서 파서 테스트를 돈다.

## 6. 화면
1. **헤더**(48px): mark + wordmark, segmented 탭(Sessions / Skills & agents / Usage / System, 단축키 1–4), 검색·명령 palette(Ctrl/⌘+K), Live 표시, light/dark 전환, 단축키 목록(?), 설정(,).
2. **요약 strip**(stat 카드): 입력 대기·작업 중 세션 수, 오늘 추정 비용, fresh/cache 토큰, 5시간 블록 burn rate, CPU·메모리·네트워크 sparkline(80% 이상 amber, 95% 이상 red).
3. **세션 탭 (master–detail)**
   - 왼쪽 목록(폭 조절·저장, 280px에서도 가로 스크롤 없음): 상태 램프(추정이면 속이 빈 램프), 에이전트 glyph, 이름, context gauge, 상태·지속 시간·제목, 추정 비용, 60분 "turn tape". 필터·정렬(기본은 상태순, 입력 대기가 맨 위), 에이전트 필터 칩(`All · Claude n · Codex n …`, 이 컴퓨터에서 찾은 도구만). 자동 선택은 입력 대기 세션 → 최근 활동 순.
   - 목록 아래 **Recent**: 끝난 세션 50개, 필터 공유, Copy resume / Folder. transcript가 없으면 "—".
   - 오른쪽 상세: 고정 헤더(에이전트, 이름, 제목, 상태, context gauge, 추정 비용, Copy resume / Terminal / Folder) + segmented 탭(Ctrl/⌘+1–6, `[` `]`, 선택은 앱 단위로 저장).
     Activity(현재 턴, 실행 중 툴, 마지막 툴, 턴별 타임라인 + You/AI/Tool/Err 필터) · Tokens(종류별, cache hit ratio, 모델별, 5분 bucket 추이, context 크기와 compaction) · Cost(종류별·모델별, 추이, $/h, 오늘 합계 대비, 적용 단가) · Subagents(서브에이전트 표) · Tools & files(툴 순위와 실패, 만진 파일, 실패 호출) · System(프로세스 트리 CPU·메모리, 자식 프로세스).
   - 아래 **Events** 접이식 strip: 세션 시작·종료, 턴 종료, 입력 대기.
4. **스킬·에이전트 탭**: 종류·범위·도구 필터, 공유 스킬의 "used by" 배지, 30일 사용 횟수(모델 호출 + 직접 입력)·마지막 사용, "unused 30d" 필터, 플러그인별 접이식 그룹, 삭제(확인 대화상자 → `agent-dash-trash/<시각>/`로 이동, 옛 `agent-gui-trash/`도 읽어 복원), 휴지통 복원. 링크는 링크만 이동, 플러그인 항목은 읽기 전용.
5. **사용량 탭**: 기간(오늘 / 7일 / 30일 / 직접 지정), 묶음(일 / 주 / 월), 프로젝트·모델·CLI별 표, 상위 세션, 시간 × 요일 heatmap, CSV / JSON 내보내기, 인덱싱 진행률.
6. **시스템 탭**: CPU(전체·코어별), 메모리, swap, 디스크, 네트워크, 세션별 프로세스 트리 부하. 최근 10분.
7. **설정**: General(갱신 주기 1–60초, 로그인 시 실행, 트레이로 닫기, 항상 위) · Appearance(light/dark 모드, 테마 phosphor·amber·matrix, accent, scanlines(기본 꺼짐), 밀도, 글자 크기, 모션 줄이기) · Notifications(규칙별 on/off, 임계값, 방해 금지 시간, 소리) · Budget(일·월 예산) · Data(설정 폴더, 인덱스 재구성, 단가표, 휴지통) · Agent CLIs(지원 도구 전체: found / not found, 데이터 폴더, 실행 중 수, on/off. 꺼진 도구는 Rust에서 아예 읽지 않는다) · About(버전, 업데이트 확인). 모두 저장되고 Reset to defaults가 있다.
8. **트레이**: 입력 대기 세션 목록(누르면 그 세션 선택), 알림 1시간 멈춤, 창 열기, 종료.

### 6.1 디자인 (refined phosphor)
- **타이포**: 라벨·탭·버튼·제목·문장은 Inter Variable(로컬 번들, OFL), 숫자·id·경로·코드·타임라인만 IBM Plex Mono + tabular-nums. scale 11/12/13/15/18/24/32, hero 수치는 크고 가볍게. 대문자는 11px micro label과 표 헤더뿐이고 나머지는 sentence case다.
- **surface**: bg → panel → raised 3단계, 저알파 hairline 1px, 위쪽 inner highlight, 부드러운 그림자, radius 6/10/14, spacing 4/8. 상자 테두리 대신 여백과 면의 밝기로 묶는다. glow는 헤더 live lamp 하나뿐이고 scanlines는 옵션(기본 꺼짐)이다.
- **색**: `assets/brand/palette.json` 토큰 그대로. 파랑은 선택·live·primary에만, 데이터 마크는 한 단계 낮춘 `--data`, 텍스트는 primary/secondary/tertiary. 모든 테마·accent·모드에서 텍스트와 상태색이 세 surface 위에서 4.5:1 이상(테스트로 고정).
- **컴포넌트**: 탭·필터는 segmented control, on/off는 switch, 버튼은 primary/secondary/ghost/danger/warn, 350ms 지연 tooltip, skeleton 로더, 120–180ms transition(모션 줄이기 설정과 OS 설정을 따른다).
- **차트**: 세로 gradient area, 1.5px 곡선, 옅은 gridline, mono 축 라벨, hover crosshair + tooltip 카드, 윗변이 둥근 막대.

## 7. 비용 계산
- 모델별 단가(입력·출력·캐시 쓰기 5분/1시간·캐시 읽기)는 `crates/core/src/pricing.rs` 한 곳에 내장하고 설정에서 표로 보여준다. 사용자는 행마다 단가를 고치거나 표에 없는 모델을 추가할 수 있고, 과거 사용량에도 바로 적용된다. Claude·OpenAI·Gemini 모델을 담고, long-context 구간이 있는 모델(OpenAI 272K 초과, Gemini 200K 초과)은 그 구간 단가를 따로 적용한다.
- 크레딧으로 과금하는 도구(Kiro), 토큰을 기록하지 않는 도구(Cursor CLI, Crush, Aider), 모델 이름을 기록하지 않는 도구(Roo, Continue)는 비용을 `—` 로 표시한다.
- 표시는 항상 "예상 비용"으로 라벨링 (구독 요금제 사용자는 실제 청구와 다름).
- 모르는 모델 ID는 비용을 `—` 로 표시하고 토큰만 보여준다. 일부만 알면 `≥` 를 붙인다.
- usage는 `message.id` 로 한 번만 센다. fork된 서브에이전트가 다시 적은 부모 메시지는 먼저 보고한 파일 것으로 센다.

## 8. 위험
| 위험 | 대응 |
|---|---|
| 세션 파일 형식이 비공식이라 Claude Code 업데이트 때 바뀔 수 있음 | 파싱은 도구별로 `crates/core/src/providers/<tool>` 한 곳. 필요한 필드만 역직렬화, 모르는 필드·타입 무시. 버전별 fixture 테스트 |
| 큰 jsonl(수백 MB) | offset 기반 증분 읽기, 줄 단위 스트리밍. 인덱서는 별도 스레드에서 조금씩 읽고 `Monitor` 락을 잡지 않는다 |
| 프로세스 조회 비용 (Windows에서 프로세스당 1ms 남짓) | 프로세스 표 전체는 10초마다, CPU·메모리는 tick마다 정해진 개수만 돌아가며 읽는다. 샘플러는 자체 스레드라 스냅샷을 막지 않는다 |
| 실데이터로 확인하지 못한 provider가 틀릴 수 있음 | README에 verified / unverified를 구분해 적고, 근거를 provider 파일 doc에 남기고, 설정에서 도구별로 끌 수 있게 한다 |
| 다른 도구의 SQLite를 읽다가 그 도구를 방해 | 읽기 전용으로만 열고 옆에 파일을 만들지 않는다. busy면 150ms 안에 포기하고 다음 갱신에서 다시 읽는다 |
| 종료된 세션 json이 남음 | PID 생존 + 프로세스 시작 시각이 `startedAt` 근처인지 확인 (PID 재사용 대비) |
| 상표 | 앱 이름에 "Claude" 넣지 않음. README에 비제휴 문구 |

## 9. 로드맵
- **v0.1** 위 목표 전부 (알림·트레이, 사용량 인덱스, recent, 스킬 사용 횟수, 시스템 부하, 에이전트 CLI 17종 provider 포함), 3 OS 릴리스
- **v0.2** 단가표 수정(구현됨), 슬래시 명령으로 실행한 스킬 집계(구현됨), (선택) Notikit 푸시
- **v0.3** Usage 필터(행을 눌러 agent·project·model로 좁히기, export에도 적용, export에 agent 열), Top sessions 전체 수·인덱싱 파일 수 바로잡기, Usage 범위·묶음·지표 저장(구현됨)
- **v0.4** 알림 판정을 core로 옮기기(창을 숨겨도 알림, 알림을 누르면 세션 선택), 도구별 예산, 끝난 세션 상세, Usage 이전 기간 대비 증감, Dialog 포커스 트랩 등 접근성 정리(구현됨)
- **v0.5** Antigravity 최소 지원(구현됨), 실기 검증 키트 `--verify`(구현됨), macOS에서 Claude Code·Codex CLI 확인(완료), Gemini CLI 실데이터 검증(로그인 필요, 남음). Linux와 나머지 도구는 키트 출력을 받아 반영
- **v0.6** 전체 코드 리뷰와 디자인 리뷰 반영(구현됨): Codex 데몬 오인식과 첫 스캔 비용, 덜 읽은 transcript의 헛알림, 조용한 시간의 예산 알림, 휴지통 복원 경로 검사, 하나만 실행, 좁은 창 배치, 용어 통일
- **v0.7** 에이전트가 왜 멈췄는가(구현됨): 조용한 세션 감지(working인데 정한 시간 동안 기록이 없음, 상태를 기록하는 CLI는 최소 10분)와 알림, 나를 기다리는 세션만 보기와 `n` 키, Codex CLI가 보고한 plan 한도와 알림, 5시간 블록을 CLI별로 분리(Burn은 블록들의 합). 디자인 스타일 3가지(Classic·Terminal·Soft: 모양·글꼴·면만 바뀌고 테마·accent·모드와 자유롭게 조합)
- **이후** 세션이 도는 터미널 창으로 이동(macOS·tmux부터 가능한지 확인), Haiku 5.5의 10만 토큰 초과 단가. 원격 호스트 에이전트(WebSocket): "네트워크는 업데이트 확인뿐" 규칙과 CSP를 먼저 바꾸고 인증·암호화를 설계해야 한다

## 10. 완료 기준 (v0.1)
- 3 OS 실기에서 세션 2개 이상 동시 표시, 상태 전환 2초 내 반영
- 파서 fixture 테스트 3 OS CI 통과, `cargo clippy -D warnings`·`vitest`·`typecheck` 통과
- 비밀값(`*.key`, 환경변수, Codex 계정 id) 미노출 테스트 존재
- provider마다 합성 fixture 테스트 존재, `--no-default-features`(SQLite·zstd 없이)로도 빌드·테스트 통과
- 변경 없는 corpus를 다시 인덱싱할 때 0바이트를 읽는 테스트 존재
- 창 900px, 목록 280px에서 어떤 패널도 가로 스크롤이 없음
