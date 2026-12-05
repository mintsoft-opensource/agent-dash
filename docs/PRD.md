# agent-gui PRD

> 로컬에서 실행 중인 Claude Code 세션 전체와 설치된 스킬·에이전트를 한 창에서 보고 관리하는 크로스플랫폼(macOS·Windows·Linux) 데스크톱 GUI.
> 형제 프로젝트: `pm2-gui`, `btop-gui` (같은 스택·디자인). Anthropic과 무관한 독립 프로젝트.

## 1. 문제
- 터미널 창·분할 패인마다 Claude Code를 여러 개 띄워 쓰면 "어느 세션이 끝났는지 / 승인을 기다리는지 / 얼마나 썼는지"를 알려면 패인을 하나씩 확인해야 한다.
- 토큰·비용은 세션 안에서만 보이고, 여러 세션·프로젝트를 합친 시야가 없다.

## 2. 대상 사용자
- Claude Code 세션을 동시에 2개 이상 돌리는 개발자 (1차: MintSoft 내부, PaneSticker 사용자).

## 3. 목표 / 비목표
**목표 (v0.1 MVP)**
1. 실행 중인 세션 목록과 상태를 실시간(≤2초 지연)으로 보여준다.
2. 세션별·전체 토큰 사용량과 예상 비용을 보여준다.
3. 세션을 고르면 대화·툴 호출 타임라인을 보여준다.
4. 설치된 스킬·에이전트(사용자·프로젝트·플러그인)를 보여주고, 사용자·프로젝트 항목은 휴지통으로 삭제·복원한다.
5. macOS(arm64·x64)·Windows·Linux 설치본을 릴리스한다.

**비목표 (v0.1)**
- 세션 제어(메시지 전송, 승인/거절, 중단). 내부 named pipe·소켓 프로토콜은 쓰지 않는다.
- 원격 서버 세션 (v0.3에서 btop-gui WebSocket 에이전트 방식으로 검토).
- Claude Code 외 에이전트(Codex 등) (v0.4 이후 어댑터 구조로 검토).

## 4. 데이터 소스
모두 **읽기 전용**. 설정 디렉터리 = `$CLAUDE_CONFIG_DIR` 가 있으면 그것, 없으면 `~/.claude` (3 OS 공통).

| 소스 | 용도 | 비고 |
|---|---|---|
| `sessions/<pid>.json` | 실행 중 세션 레지스트리: `pid`, `sessionId`, `cwd`, `name`, `status`(busy·idle·waiting), `version`, `startedAt`, `statusUpdatedAt`, `kind`, `entrypoint` | 세션 목록의 1차 소스 |
| `projects/<인코딩된 cwd>/<sessionId>.jsonl` | 대화 로그: `type`(user/assistant/system/ai-title…), `timestamp`, `cwd`, `gitBranch`, `message.model`, `message.usage`(input/output/cache 토큰) | 바뀐 부분만 offset으로 이어 읽기 |
| 프로세스 테이블 (`sysinfo`) | PID 생존·시작 시각 확인, 남은 json(비정상 종료) 걸러내기 | `procStart` 는 OS마다 형식이 달라 불투명 값으로 취급 |
| `skills/*/SKILL.md`, `agents/**/*.md`, `plugins/installed_plugins.json` | 스킬·에이전트 목록 | 사용자·실행 중 세션 프로젝트·플러그인 |

**보안 규칙**: `sessions/` 의 `*.key` 파일, 메시지 본문 속 비밀값을 UI로 보내지 않는다. 경로는 UI에서 받지 않고 Rust가 레지스트리 기준으로만 찾는다(pm2-gui의 로그 경로 규칙과 동일).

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
1. **상단 상태 줄**: 실행 중 세션 수, busy/idle 수, 오늘 합계 토큰·예상 비용, 갱신 주기.
2. **세션 표**: 이름 · 폴더 · 브랜치 · 상태(busy/idle/종료) · 모델 · 토큰(in/out/cache) · 예상 비용 · 상태 지속 시간 · 마지막 활동. 정렬·필터.
3. **세션 상세**: AI 제목, 시작 시각, 버전, 툴 호출·응답 타임라인(본문은 접어서), 토큰 추이 스파크라인.
4. **액션**: `claude --resume <id>` 복사, 폴더를 터미널/파일 탐색기에서 열기.
5. **이벤트 로그**: 세션 시작·종료, busy→idle(턴 종료), →waiting(입력 대기) — pm2-gui `EventLog` 재사용.
7. **스킬·에이전트 탭**: 종류·범위 필터, 링크 표시, 삭제(확인 대화상자 → `agent-gui-trash/<시각>/`로 이동), 휴지통 복원. 링크는 링크만 이동, 플러그인 항목은 읽기 전용.
6. **설정**: 설정 디렉터리 경로 override, 갱신 주기(1~60초), 모델 단가표.

## 7. 비용 계산
- 모델별 단가(입력·출력·캐시 쓰기 5분/1시간·캐시 읽기)를 `pricing.json` 으로 앱에 내장하고 설정에서 수정 가능.
- 표시는 항상 "예상 비용"으로 라벨링 (구독 요금제 사용자는 실제 청구와 다름).
- 모르는 모델 ID는 비용을 `—` 로 표시하고 토큰만 보여준다.

## 8. 위험
| 위험 | 대응 |
|---|---|
| 세션 파일 형식이 비공식이라 Claude Code 업데이트 때 바뀔 수 있음 | 파싱은 `crates/core/src/claude/` 한 곳. 필요한 필드만 역직렬화, 모르는 필드·타입 무시. 버전별 fixture 테스트 |
| 큰 jsonl(수십 MB) | offset 기반 증분 읽기, 상세 화면 열 때만 전체 파싱, 줄 단위 스트리밍 |
| 종료된 세션 json이 남음 | PID 생존 + 프로세스 시작 시각이 `startedAt` 근처인지 확인 (PID 재사용 대비) |
| 상표 | 앱 이름에 "Claude" 넣지 않음. README에 비제휴 문구 |

## 9. 로드맵
- **v0.1** 위 MVP, 3 OS 릴리스
- **v0.2** 입력 대기·턴 종료 데스크톱 알림, (선택) Notikit 푸시
- **v0.3** 원격 호스트 에이전트(WebSocket)
- **v0.4** 에이전트 어댑터 구조 (Codex 등)

## 10. 완료 기준 (v0.1)
- 3 OS 실기에서 세션 2개 이상 동시 표시, 상태 전환 2초 내 반영
- 파서 fixture 테스트 3 OS CI 통과, `cargo clippy -D warnings`·`vitest`·`typecheck` 통과
- 비밀값(`*.key`, 환경변수) 미노출 테스트 존재
