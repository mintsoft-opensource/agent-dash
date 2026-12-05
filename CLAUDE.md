# AGENT-DASH (agent-dash)

로컬 Claude Code 세션 전체와 스킬·에이전트, 사용량, 시스템 부하를 보는 크로스플랫폼(macOS·Windows·Linux) 데스크톱 GUI. 스택·디자인·규칙은 형제 프로젝트 `pm2-gui`, `btop-gui`와 같다.
사용자용 설명은 `README.md`, 요구사항은 `docs/PRD.md`, 이 파일은 구조와 개발 규칙·함정만 둔다.
사용자에게 보이는 이름은 **AGENT-DASH**(`src-tauri/src/shell.rs`의 `APP_NAME`, 창 제목, 트레이, 알림)다. 머신 이름은 `agent-dash`다: crate `agent-dash-core`·`agent-dash`(lib `agent_dash_lib`), productName `agent-dash`, 식별자 `com.mintsoft.agentdash`, npm 패키지 `agent-dash`·`agent-dash-ui`, localStorage 키 `agent-dash.*`, 휴지통 `agent-dash-trash`. 옛 이름 `agent-gui`는 호환 코드 두 곳에만 남는다: 옛 localStorage 키를 한 번 옮기는 `ui/lib/storage.ts`, 옛 휴지통 `agent-gui-trash`를 읽고 복원하는 `extensions.rs`의 `LEGACY_TRASH`(새 삭제는 넣지 않는다).

## 구조
| 경로 | 역할 |
|---|---|
| `crates/core/src/config.rs` | 설정 디렉터리 (`$CLAUDE_CONFIG_DIR` → `~/.claude`), 사용자가 고른 폴더 검증(`validate_config_dir`) |
| `crates/core/src/registry.rs` | `sessions/<pid>.json` 파싱, PID 재사용 판정(프로세스 시작 시각 ≤ `startedAt`+5초) |
| `crates/core/src/transcript.rs` | `Tail`(바이트 offset 증분 읽기, 파일이 줄면 처음부터) + `Stats`(usage를 message id로 중복 제거, 타임라인 최근 400개, 턴·툴·파일·실패 호출·context 크기·compaction 기록) |
| `crates/core/src/stats.rs` | `Stats` → `SessionStats`(세션 상세가 쓰는 파생 값 전부: 현재 턴, 5분 bucket 활동·context 시리즈, 모델별 비용과 적용 단가, 비용 속도) |
| `crates/core/src/subagents.rs` | `subagents/*.jsonl` 추적: 타입·설명·모델·토큰·실행 여부 |
| `crates/core/src/monitor.rs` | 레지스트리 + 프로세스 생존 + 세션별 transcript/subagents 추적 → `Snapshot`. 세션에는 `agent` 필드(현재 항상 `"claude"`)가 붙는다 |
| `crates/core/src/pricing.rs` | 모델별 API 단가 (캐시 쓰기 5분 1.25배·1시간 2배, 캐시 읽기는 모델별), `price_table`·`price_row` |
| `crates/core/src/usage.rs` | 사용량 인덱스. 모든 transcript를 증분으로 읽어 (15분 UTC 슬롯, 세션, cwd, 모델, source) bucket으로 저장. 개요·기간 리포트·heatmap·CSV/JSON export·스킬/에이전트 호출 횟수 |
| `crates/core/src/recent.rs` | `history.jsonl` → 끝난 세션 목록. 제목은 transcript 끝 256KB에서만 찾는다 |
| `crates/core/src/system.rs` | `sysinfo` 샘플러: CPU·메모리·swap·디스크·네트워크 + 세션 프로세스 트리별 CPU·메모리 |
| `crates/core/src/store.rs` | 앱 자체 JSON 파일(환경설정, 창 위치) 읽기·쓰기. 앱 데이터 폴더 전용 |
| `crates/core/src/extensions.rs` | 스킬·에이전트 목록(사용자·실행 중 세션의 프로젝트·플러그인), 휴지통 이동·복원 |
| `crates/core/src/open.rs` | 터미널/폴더 열기, 허용된 링크 열기 (OS별 후보를 `Command::args`로 순서대로 시도) |
| `crates/core/examples/snapshot.rs` | 실데이터 확인용: `cargo run -p agent-dash-core --example snapshot` |
| `src-tauri/src/lib.rs` | Tauri 2 셸. 스레드 둘: 스냅샷 루프(`snapshot` emit, 트레이 갱신)와 시스템 샘플러(`system` emit). 세션·확장·recent 커맨드 |
| `src-tauri/src/usage.rs` | 인덱서 스레드(Condvar로 깨움)와 `usage_*` 커맨드. `Monitor` 락을 잡지 않는다 |
| `src-tauri/src/shell.rs` | 창(닫으면 트레이로, 위치·크기 저장), 트레이 메뉴, 네이티브 다이얼로그(`rfd`), 환경설정(`set_prefs`), autostart, zoom |
| `ui/components/Dashboard.tsx` | 단일 화면. 헤더 탭(SESSIONS / SKILLS / USAGE / SYSTEM), 요약 strip, palette, 설정, 단축키 |
| `ui/components/SessionList.tsx`·`RecentList.tsx` | 왼쪽 목록(폭 조절·저장), 그 아래 끝난 세션 |
| `ui/components/SessionDetail.tsx`·`SessionTabs.tsx` | 오른쪽 상세: 고정 헤더 + 탭 6개(ACTIVITY / TOKENS / COST / AGENTS / TOOLS & FILES / SYSTEM) |
| `ui/components/charts.tsx` | 직접 만든 SVG 차트(Bar, Line, Spark, Heatmap). 차트 라이브러리를 쓰지 않는다 |
| `ui/components/icons.tsx` | 아이콘·에이전트 glyph를 모아 둔 한 곳. 아이콘 교체는 이 파일만 바꾼다 |
| `ui/lib/*.ts` | 순수 함수와 저장소: `settings`(환경설정), `layout`(탭·선택·목록 폭·상세 탭), `notify`·`budget`(알림 규칙), `system`(10분 ring buffer), `usage`, `tape`, `palette`, `detail` |

Tauri 이벤트: `snapshot`, `system`(샘플링을 끄면 `null` 한 번), `notifications-paused`, `select-session`(트레이에서 세션 선택).
커맨드: `set_interval`, `set_system_sampling`, `session_detail`, `open_in`, `list_extensions`, `remove_extension`, `list_trash`, `restore_extension`, `recent_sessions`, `open_recent`, `usage_progress`, `usage_overview`, `usage_report`, `usage_export`, `usage_export_save`, `usage_refresh`, `usage_rebuild`, `usage_tool_uses`, `app_info`, `set_prefs`, `set_autostart`, `choose_config_dir`, `reset_config_dir`, `open_trash`, `prices`, `open_app_link`, `set_zoom`, `pause_notifications`.

## 데이터 사실 (2026-12 Windows 실측, macOS·Linux 미검증)
- `sessions/<pid>.json`의 `status`: `busy`, `idle`, `waiting`(입력·승인 대기). 모르는 값은 그대로 표시.
- transcript는 응답 블록마다 레코드가 하나씩이고 같은 `message.id`의 usage가 반복된다 → 반드시 id로 중복 제거. fork된 서브에이전트는 부모의 메시지를 다시 적으므로 인덱스는 먼저 보고한 파일 것으로 센다.
- `projects/` 폴더명은 cwd를 `-`로 치환한 것이라 되돌릴 수 없다(원래 `-`와 구분 불가). 경로는 항상 레지스트리 `cwd`(끝난 세션은 `history.jsonl`의 `project`)를 쓰고, transcript는 `projects/*/<sessionId>.jsonl`로 찾는다.
- `history.jsonl`은 프롬프트마다 한 줄: `display`, `timestamp`(ms), `project`(cwd), `sessionId`. 옛 버전 줄에는 `sessionId`가 없다 → 건너뛴다.
- `system` 레코드의 `subtype`: `turn_duration`(`durationMs`), `compact_boundary`(`compactMetadata.preTokens`/`postTokens`). context 크기는 마지막 응답의 input + cache read + cache write.
- 스킬 호출은 `Skill` tool_use의 `input.skill`, 에이전트 호출은 `Agent`/`Task`의 `input.subagent_type`. 슬래시 명령으로 직접 실행한 스킬은 tool_use가 없어 집계되지 않는다.
- 사용자 스킬 대부분이 `~/.agents/skills/*`를 가리키는 심볼릭 링크다. `skills/.trash` 같은 점(.) 폴더는 무시한다.
- 900MB가 넘는 transcript도 있다. 실행 중 세션만 tail로 읽고, 인덱서는 파일별 offset부터 이어 읽으며 전체를 메모리에 올리지 않는다.
- Windows에서 `sysinfo`는 프로세스 하나의 CPU·메모리를 읽는 데 1ms 남짓 든다. 그래서 프로세스 표 전체(pid→부모)는 10초마다, CPU·메모리는 tick마다 세션 트리에서 최대 `PROCESS_BUDGET`개만 돌아가며 읽는다.

## 명령
```bash
npm ci && npm --prefix ui ci
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
npm --prefix ui run typecheck && npm --prefix ui test
npm run dev                              # Next dev :3462 + Tauri
npx tauri build
```
- dev 포트는 3462다(`ui/package.json`의 `dev`와 `src-tauri/tauri.conf.json`의 `devUrl`을 함께 바꾼다). 형제 프로젝트 mint-ui가 3458을 쓰므로 겹치면 한 앱이 다른 앱의 UI를 띄운다.
- `src-tauri`는 `ui/out`을 임베드한다. Rust만 빌드할 때도 `npm --prefix ui run build`가 먼저 필요하다.
- UI 도구(vitest/rolldown)는 Node `^20.19 || >=22.12`가 필요하다. 낮으면 optional 네이티브 바인딩이 설치되지 않아 vitest가 `rolldown-binding` 에러로 죽는다.
- `tauri-plugin-dialog`·`tauri-plugin-window-state`는 Rust 1.94를 요구해 쓰지 않는다. 다이얼로그는 `rfd`, 창 위치는 `shell.rs`가 직접 저장한다.

## 규칙
- 파일 읽기·프로세스 조회·외부 실행·파일 이동은 `crates/core`에만 둔다. UI는 id만 넘기고, Rust가 목록을 다시 만들어 그 id를 찾는다(임의 경로 접근 방지).
- Claude Code 파일에는 쓰지 않는다. 예외는 스킬·에이전트 삭제/복원(같은 볼륨 안 `agent-dash-trash/`로 rename)뿐이다. 영구 삭제 기능은 두지 않는다.
- 앱이 쓰는 파일(사용량 캐시 `usage-<hash>.json`, 환경설정, 창 위치)은 Tauri 앱 데이터 폴더에만 둔다. 설정 디렉터리(`~/.claude`) 아래에는 절대 두지 않는다.
- 링크로 설치된 스킬은 링크만 옮긴다. 플러그인 항목은 삭제하지 않고 `claude plugin uninstall` 명령만 안내한다.
- 내부 pipe/소켓(`messagingSocketPath`)에 연결하지 않는다. `sessions/*.key`는 읽지 않는다.
- 네트워크 요청은 업데이트 확인(GitHub releases API, 사용자가 버튼을 눌렀을 때)뿐이다. 세션·경로·사용량을 밖으로 보내지 않는다.
- 비공식 형식이므로 모르는 필드·`type`은 무시하고 에러로 만들지 않는다. 형식이 바뀌면 테스트 fixture부터 고친다.
- 비용은 항상 "추정(API 단가)"으로 표시한다. 단가는 `pricing.rs` 한 곳에서 관리한다.
- 화면에 보이는 파생 값(합계, 비율, 시리즈, 상태 판정)은 `crates/core`에서 계산하고 테스트한다. UI는 표시용 변환만 한다.
- Rust가 필요한 설정(갱신 주기, autostart, 트레이, 설정 폴더, zoom)은 Tauri 커맨드를 거치고 값은 Rust에서 검증한다.
- 색: 파랑은 선택·live, amber는 needs-input 전용, working은 `--work`, 빨강은 실패·한계. 좁은 패널은 가로 스크롤을 만들지 않는다(`min-w-0` + 고정 grid + 말줄임, 경로는 `MiddleEllipsis`).
- Rust 2024, rustfmt max_width 140. TS 2칸. 새 순수 함수에는 테스트를 붙인다 (Rust `#[cfg(test)]`, UI `ui/lib/*.test.ts`).
- 버전은 `Cargo.toml`·`src-tauri/tauri.conf.json`·`package.json`·`ui/package.json`(+두 lockfile 루트 version, `Cargo.lock`)을 함께 올린다.
