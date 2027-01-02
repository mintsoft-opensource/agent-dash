# AGENT-DASH (agent-dash)

로컬 에이전트 CLI(Claude Code, Codex CLI, Qwen Code, Gemini CLI 등 18종) 세션 전체와 스킬·에이전트, 사용량, 시스템 부하를 보는 크로스플랫폼(macOS·Windows·Linux) 데스크톱 GUI. 스택·디자인·규칙은 형제 프로젝트 `pm2-gui`, `btop-gui`와 같다.
사용자용 설명은 `README.md`, 요구사항은 `docs/PRD.md`, 이 파일은 구조와 개발 규칙·함정만 둔다.
사용자에게 보이는 이름은 **AGENT-DASH**(`src-tauri/src/shell.rs`의 `APP_NAME`, 창 제목, 트레이, 알림)다. 머신 이름은 `agent-dash`다: crate `agent-dash-core`·`agent-dash`(lib `agent_dash_lib`), productName `agent-dash`, 식별자 `com.mintsoft.agentdash`, npm 패키지 `agent-dash`·`agent-dash-ui`, localStorage 키 `agent-dash.*`, 휴지통 `agent-dash-trash`. 옛 이름 `agent-gui`는 호환 코드 두 곳에만 남는다: 옛 localStorage 키를 한 번 옮기는 `ui/lib/storage.ts`, 옛 휴지통 `agent-gui-trash`를 읽고 복원하는 `extensions.rs`의 `LEGACY_TRASH`(새 삭제는 넣지 않는다).

## 구조
| 경로 | 역할 |
|---|---|
| `crates/core/src/config.rs` | Claude Code 설정 디렉터리 (`$CLAUDE_CONFIG_DIR` → `~/.claude`), 사용자가 고른 폴더 검증(`validate_config_dir`) |
| `crates/core/src/providers/mod.rs` | 에이전트 CLI마다 provider 하나. `Provider`(id, data_dir, found, `discover` → 실행 중 `Live`, `open` → `Reader`, `archive` → 끝난 것 포함 `Archived`, `extensions`, `resume_command`), `Reader`(`refresh`로 `Stats` 갱신), `Source`(Jsonl·JsonDoc·Sqlite·None), `all()`·`others()`(앱이 보여 주는 순서), `session_key`(`<agent>:<session id>`) |
| `crates/core/src/providers/claude/` | Claude Code: `registry.rs`(`sessions/<pid>.json`, PID 재사용 판정: 프로세스 시작 시각 ≤ `startedAt`+5초), `transcript.rs`(레코드 파서), `subagents.rs`(`subagents/*.jsonl`: 타입·설명·모델·토큰·실행 여부) |
| `crates/core/src/providers/<tool>.rs` | `codex`·`qwen`·`gemini`·`antigravity`·`cline`·`copilot`·`droid`·`pi`·`roo`·`continue_cli`·`amp`·`kiro`·`cursor`·`aider`, 그리고 `sqlite` feature가 켜졌을 때만 `opencode`·`goose`·`crush`. 형식의 근거(upstream 소스 파일, 공개 schema, 서드파티 파서)는 각 파일의 모듈 doc에 적는다 |
| `crates/core/src/providers/common.rs` | 공용 reader: `JsonlReader`(offset 증분), `DocReader`(통째로 다시 쓰는 JSON), `StreamReader`(`.zst`를 줄 단위로), 시각·경로 helper, 테스트용 `testing::temp` |
| `crates/core/src/providers/process.rs` | `ProcessTable`: 도구의 프로세스 찾기(`of_tool`: 실행 파일 이름이 도구 이름이거나, `node`·`python` 같은 runtime이 실행하는 **스크립트**가 그 도구일 때만. 스크립트 파일 이름이 도구 이름이거나 경로가 `@google/gemini-cli` 같은 패키지 폴더 안. 다른 인자나 경로 중간 폴더 이름은 보지 않는다. 자기를 다시 실행한 자식은 빼고 바깥 것 하나만. `of_tool_with`로 명령줄을 더 거른다), cwd와 수정 시각으로 실행 중 세션 짝짓기(`match_running`) |
| `crates/core/src/providers/sqlite.rs` | SQLite 읽기 전용 열기(헤더 18–19바이트로 journal mode 판정: rollback journal은 `mode=ro`, WAL은 `-wal`·`-shm`이 둘 다 있을 때만 `mode=ro`, 아니면 `immutable=1`. `mode=ro`는 빠진 `-shm`·`-wal`을 만들기 때문), `file:` URI(UNC 포함), 짧은 query, `SqliteReader`, 세션 행 캐시 `Rows` |
| `crates/core/src/transcript.rs` | `Tail`(바이트 offset 증분 읽기, 파일이 줄면 처음부터) + `Stats`(모든 provider가 채우는 공통 모델: usage를 message id로 중복 제거, 타임라인 최근 400개, 턴·툴·파일·실패 호출·context 크기·compaction 기록) |
| `crates/core/src/stats.rs` | `Stats` → `SessionStats`(세션 상세가 쓰는 파생 값 전부: 현재 턴, 5분 bucket 활동·context 시리즈, 모델별 비용과 적용 단가, 비용 속도) |
| `crates/core/src/monitor.rs` | provider들의 `discover` + 세션별 `Reader` → `Snapshot`. 세션의 `agent`는 provider id, `key`는 `<agent>:<session id>`, 도구가 상태를 기록하지 않으면 `status_inferred`. `Snapshot.providers`에 found·data_dir·enabled·세션 수. 꺼진 provider(`set_disabled`)는 읽지 않는다. `extension_sources()`로 스킬 목록을 락 밖에서 읽는다 |
| `crates/core/src/pricing.rs` | 모델별 API 단가: Claude(캐시 쓰기 5분 1.25배·1시간 2배, 캐시 읽기는 모델별), OpenAI·Gemini(캐시 쓰기 없음, long-context 구간은 모델 id에 `[long]`을 붙여 따로 센다: `tiered_model`), `price_table`·`price_row`. 사용자 단가(`Prices`, `customize`로 검증)는 프로세스 전역 `CUSTOM`에 있고 `prefs.json`의 `prices`에 저장된다. 테스트는 map을 받는 `row_in`·`table_in`을 쓴다 |
| `crates/core/src/usage.rs` | 사용량 인덱스. 켜진 provider의 모든 세션을 증분으로 읽어 (15분 UTC 슬롯, 세션, cwd, 모델, source) bucket으로 저장. 세션은 `(source, session)`으로 묶고 `agent`·`resume_command`를 붙인다. 개요·기간 리포트(`Query`의 agent·project·model 필터는 리포트에 보이는 이름과 같은 값, 비면 `(unknown)`)·heatmap·CSV/JSON export(열은 뒤에만 붙인다)·스킬/에이전트 호출 횟수 |
| `crates/core/src/recent.rs` | 끝난 세션 목록: Claude Code는 `history.jsonl`(제목은 transcript 끝 256KB에서만 찾는다), 다른 도구는 provider의 `archive()`. `detail`은 목록에 있는 key만 처음부터 끝까지 한 번 읽어 `EndedDetail`(status `ended`)을 만들고 5분·4개까지 캐시한다 |
| `crates/core/src/notify.rs` | 알림 판정(`Watcher`: 첫 snapshot은 기록만, transcript를 덜 읽은 세션(`Session::catching_up`)의 실패·비용은 다 읽을 때까지 기록만, 조용한 시간에 오른 예산은 끝난 뒤에 알림, 상태·조용해짐·실패 연속·세션 비용·예산과 한도 단계가 오를 때 `Notice`), 나를 기다리는 이유(`attention`: `Input`·`Quiet`), 예산(`budget_lines`: 전체·도구별 일·월), 조용한 시간, 설정 검증(`NotifyPrefs::checked`) |
| `crates/core/src/limits.rs` | CLI가 스스로 보고한 plan 한도(`LimitReport`: 창마다 사용률·길이·초기화 시각, 지금은 Codex만). `Stats.limits` → `UsageIndex.limits`(도구별 최신, 캐시에 저장) → `notify::limit_lines`가 표시 줄과 단계를 만든다 |
| `crates/core/src/verify.rs` | 실기 검증 키트: provider마다 세션 파일 하나를 읽어 개수와 판정(`Verdict`)만 담은 `Report`. 이름·경로·제목·id·본문은 담지 않는다. `Provider::record_kinds`에 없는 종류는 `unknown`으로 센다 |
| `crates/core/src/system.rs` | `sysinfo` 샘플러: CPU·메모리·swap·디스크·네트워크 + 세션 프로세스 트리별 CPU·메모리(세션 `key`로 구분, pid가 없는 세션은 없음) |
| `crates/core/src/store.rs` | 앱 자체 JSON 파일(환경설정, 창 위치) 읽기·쓰기. 앱 데이터 폴더 전용 |
| `crates/core/src/extensions.rs` | 스킬·에이전트 목록(사용자·실행 중 세션의 프로젝트·플러그인, 도구별 폴더). 같은 폴더를 가리키는 항목(`~/.agents/skills`와 그 링크)은 하나로 합치고 `used_by`에 도구를 적는다. 휴지통 이동·복원은 Claude Code 항목만 |
| `crates/core/src/open.rs` | 터미널/폴더 열기, 허용된 링크 열기 (OS별 후보를 `Command::args`로 순서대로 시도) |
| `crates/core/examples/snapshot.rs` | 실데이터 확인용: `cargo run -p agent-dash-core --example snapshot`은 집계만 출력한다(provider별 found·세션 수·끝난 세션 수·스킬 수). `-- --verify`는 실기 검증(그대로 붙여 넣어도 되는 출력), `-- --usage`는 사용량 합계, `-- --json`은 스냅샷 전체(내용 포함) |
| `src-tauri/src/lib.rs` | Tauri 2 셸. 스레드 둘: 스냅샷 루프(`snapshot` emit, 트레이 갱신)와 시스템 샘플러(`system` emit). 세션·확장·recent 커맨드 |
| `src-tauri/src/notify.rs` | 스냅샷 루프에서 알림을 보내고(창이 숨어도), 30초마다 예산을 잰다. 알림 id → 세션 key를 기억해 알림을 누르면 창을 열고 `select-session`. 소리(chime)만 page가 `notified`를 받아 낸다 |
| `src-tauri/src/usage.rs` | 인덱서 스레드(Condvar로 깨움)와 `usage_*` 커맨드. `Monitor` 락을 잡지 않는다 |
| `src-tauri/src/shell.rs` | 창(닫으면 트레이로, 위치·크기 저장), 트레이 메뉴, 네이티브 다이얼로그(`rfd`), 환경설정(`set_prefs`), autostart, zoom |
| `ui/components/Dashboard.tsx` | 단일 화면. 헤더 탭(Sessions / Skills & agents / Usage / System), 요약 strip, palette, 설정, 단축키 |
| `ui/components/SessionList.tsx`·`RecentList.tsx` | 왼쪽 목록(폭 조절·저장, 에이전트 glyph와 필터 칩: 이 컴퓨터에서 찾은 도구만), 그 아래 끝난 세션 |
| `ui/components/SessionDetail.tsx`·`SessionTabs.tsx` | 오른쪽 상세: 고정 헤더 + 탭 6개(Activity / Tokens / Cost / Subagents / Tools & files / System) |
| `ui/app/globals.css` | 디자인 토큰 한 곳: 글꼴, type scale, radius, 테마·accent·light 모드 색, `num`·`micro` utility, `.panel`·`.card`·`.pop`·`.skeleton` |
| `ui/components/StylePicker.tsx` | 설정의 스타일 고르기: 스타일마다 작은 그림 하나(그림의 모양은 지금 켜진 스타일을 따르지 않게 고정) |
| `ui/components/ui.tsx` | 공용 부품: `button(variant, size)`, `iconButton`, `Segmented`, `Switch`, `Panel`, `Dialog`, `Skeleton`, `dataTable`·`dataHead`·`dataRow`, `caption` |
| `ui/components/PriceTable.tsx` | 설정의 단가표: 행별 편집, 모델 추가, 되돌리기. 입력 검증은 `ui/lib/prices.ts`, 최종 검증은 Rust |
| `ui/components/Tooltip.tsx` | `TooltipLayer`: `title` 속성을 350ms 지연 tooltip 카드로 바꾼다. Dashboard에 한 번만 둔다 |
| `ui/components/charts.tsx` | 직접 만든 차트(Bar는 HTML 막대, Line·Spark는 gradient area SVG, Heatmap). hover crosshair와 tooltip 카드. 차트 라이브러리를 쓰지 않는다 |
| `ui/components/icons.tsx` | 아이콘·에이전트 glyph를 모아 둔 한 곳. 아이콘 교체는 이 파일만 바꾼다 |
| `ui/lib/*.ts` | 순수 함수와 저장소: `agents`(도구 id → 이름), `sessions`(정렬·필터·에이전트 칩), `extensions`(used-by), `settings`(환경설정), `layout`(탭·선택·목록 폭·상세 탭·에이전트 필터), `notify`(Rust에 넘기는 알림·예산 설정, 예산 tooltip), `system`(10분 ring buffer), `usage`, `tape`, `palette`, `detail`, `chart`(곡선·area path), `tooltip`(tooltip 위치) |

Tauri 이벤트: `snapshot`, `system`(샘플링을 끄면 `null` 한 번), `notifications-paused`, `select-session`(트레이·알림에서 세션 선택), `notified`(알림을 보냄, page가 소리를 낸다), `budget`(예산 상태가 바뀜).
커맨드: `set_interval`, `set_system_sampling`, `session_detail`, `open_in`, `list_extensions`, `remove_extension`, `list_trash`, `restore_extension`, `recent_sessions`, `open_recent`, `recent_detail`, `set_notify_prefs`, `budget_status`, `usage_progress`, `usage_overview`, `usage_report`, `usage_export`, `usage_export_save`, `usage_refresh`, `usage_rebuild`, `usage_tool_uses`, `usage_unpriced_models`, `app_info`, `set_prefs`, `set_agent_enabled`, `set_autostart`, `choose_config_dir`, `reset_config_dir`, `open_trash`, `prices`, `set_price`, `reset_prices`, `open_app_link`, `set_zoom`, `pause_notifications`. 세션을 가리키는 커맨드(`session_detail`, `open_in`, `open_recent`, `recent_detail`)는 세션 `key`를 받는다.
알림·예산 설정은 page의 localStorage가 편집 원본이고, 바뀔 때마다 `set_notify_prefs`로 Rust에 넘겨 `prefs.json`의 `notify`에 검증된 사본을 둔다(page가 뜨기 전에도 그 사본으로 판정). 도구 이름은 `ui/lib/agents.ts`와 `providers::label`이 같아야 한다.

## 데이터 사실 (2026-12 Windows 실측, macOS는 Claude Code·Codex만 확인, Linux 미검증)
- 실데이터로 확인한 도구는 Claude Code, Codex CLI(끝난 세션·사용량), Qwen Code(끝난 세션·사용량), Antigravity(파일 구조)뿐이다. 나머지는 upstream 소스나 서드파티 파서를 근거로 합성 fixture로만 검증했다(근거는 각 provider 파일 doc, 사용자용 표는 README).
- Codex: `sessions/YYYY/MM/DD/rollout-*-<thread id>.jsonl`, 일주일 지나면 `.jsonl.zst`(수백 MB로 풀리므로 반드시 스트리밍). 실행 중 판정은 `thread-writer-locks/<id>.lock`의 **파일 이름**(열면 writer가 깨진다)이나 그 폴더의 `codex` 프로세스. 승인 대기는 rollout에 없어 `busy`/`idle`만 추정한다. 제목은 `session_index.jsonl`에 있을 때만. 사용자 턴에는 `<environment_context>`, `<image …>`, `</image>`, "Codex could not read the local image at …" 같은 표식이 섞여 있어 프롬프트에서 뺀다. `session_meta`의 `creator_user_id`·`creator_account_id`는 읽지 않는다.
- Codex 토큰 누적(rollout 644개·`token_count` 4,434개 실측): thread id 하나에 파일 하나, 누적(`total_token_usage`)이 줄어든 기록 0건. fork된 서브에이전트(`forked_from_id`, 11개)의 rollout은 부모 기록 9–26줄(`ordinal` < `subagent_history_start_ordinal`: `session_meta`·메시지·tool call)을 다시 적지만 `token_count`는 다시 적지 않고 누적도 0에서 시작한다 → 사용량 중복 없음, 인덱스에 dedupe를 두지 않는다. 사용자 수준 `codex fork`·resume 세션은 이 데이터에 없어 미검증. 누적이 줄면(`Stats::set_cumulative`) 다시 세기 시작한 것으로 보고 새 누적 전체를 더한다.
- macOS 실측(2026-12-28): Claude Code와 Codex CLI 0.154–0.166이 `--verify`에서 `ok`. Codex 새 버전은 응답마다 `token_usage_record`도 적는데 누적값이 `token_count`와 같다(표본 117개 모두 일치) → 읽지 않는다. 둘 다 세면 두 배가 된다.
- Codex 0.173(macOS 실측 2026-12-28)은 `codex app-server` 데몬을 홈 폴더에 상시 띄운다. 이름이 `codex`라 세션 프로세스로 잡히므로 `is_server`(`app-server`·`mcp-server` 인자)로 뺀다. rollout은 천 개가 넘을 수 있어, 프로세스 시작 뒤에 쓰인 것만 head를 읽는다.
- Codex 한도(macOS 실측 2026-12-28): `token_count`의 `rate_limits`에 `primary`(주간, `window_minutes` 10080)만 있고 `secondary`와 `rate_limit_reached_type`은 모두 null이었다(그 둘은 upstream 정의에만 근거). `resets_at`은 같은 창에서도 보고마다 몇 초씩 흔들린다 → 값이 달라졌다고 새 창으로 보지 말고 `new_window`(창 길이의 절반 넘게 이동)로 판정한다. `plan_type`·`credits`는 계정 정보라 읽지 않는다.
- 조용함(`Attention::Quiet`)은 서브에이전트 파일까지 포함한 마지막 활동(`Stats::latest_activity`)으로 잰다. `last_activity`는 본 파일만 움직여서 서브에이전트를 돌리는 세션이 조용해 보인다. `Monitor`를 새로 만들 때는 `set_quiet_minutes`도 다시 넣는다.
- Antigravity: `conversations/<id>.pb`는 암호화돼 있어 열지 않는다(이름·수정 시각만). 제목과 타임라인은 `brain/<id>/*.md`와 `*.md.metadata.json`에서만 온다. cwd·pid·토큰이 없어 `match_running`을 쓰지 않고 "가장 먼저 뜬 `antigravity` 프로세스 뒤에 쓰였다"로 판정한다. macOS의 프로세스 이름은 미확인. 읽을 수 없는 도구는 `Provider::opaque`가 true이고 프롬프트가 없어도 끝난 세션 목록에 나온다.
- 상태를 기록하지 않는 도구(Codex, Qwen, Gemini 등 대부분)는 "그 도구의 프로세스가 세션 폴더에 있고 파일이 프로세스 시작 뒤에 쓰였다"로 실행 중을 판정하고 상태는 마지막 레코드로 추정한다(`status_inferred`, UI는 속이 빈 램프).
- 첫 사용량 인덱싱은 다른 도구 694파일·1.4GB에 약 39초(백그라운드 1회), 끝난 세션 목록 첫 호출은 2–4초, 이후는 캐시로 100ms 안쪽이다.
- `sessions/<pid>.json`의 `status`: `busy`, `idle`, `waiting`(입력·승인 대기). 모르는 값은 그대로 표시.
- transcript는 응답 블록마다 레코드가 하나씩이고 같은 `message.id`의 usage가 반복된다 → 반드시 id로 중복 제거. fork된 서브에이전트는 부모의 메시지를 다시 적으므로 인덱스는 먼저 보고한 파일 것으로 센다.
- `projects/` 폴더명은 cwd를 `-`로 치환한 것이라 되돌릴 수 없다(원래 `-`와 구분 불가). 경로는 항상 레지스트리 `cwd`(끝난 세션은 `history.jsonl`의 `project`)를 쓰고, transcript는 `projects/*/<sessionId>.jsonl`로 찾는다.
- `history.jsonl`은 프롬프트마다 한 줄: `display`, `timestamp`(ms), `project`(cwd), `sessionId`. 옛 버전 줄에는 `sessionId`가 없다 → 건너뛴다.
- `system` 레코드의 `subtype`: `turn_duration`(`durationMs`), `compact_boundary`(`compactMetadata.preTokens`/`postTokens`). context 크기는 마지막 응답의 input + cache read + cache write.
- 스킬 호출은 `Skill` tool_use의 `input.skill`, 에이전트 호출은 `Agent`/`Task`의 `input.subagent_type`. 슬래시 명령으로 직접 실행한 스킬은 tool_use가 없어 `history.jsonl`의 `display`(`/이름 …`)에서 센다(`ToolUses.typed`). 내장 명령도 섞여 있어 설치된 이름과 맞춰 봐야 하고, 이름이 같으면 구분할 수 없다.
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
- 인덱스 캐시의 `VERSION`(`usage.rs`)을 올리면 처음부터 다시 만든다. 이미 지워진 transcript의 사용량은 되찾을 수 없으므로, 필드 추가는 `#[serde(default)]`로 한다.
- UI 도구(vitest/rolldown)는 Node `^20.19 || >=22.12`가 필요하다. 낮으면 optional 네이티브 바인딩이 설치되지 않아 vitest가 `rolldown-binding` 에러로 죽는다.
- `tauri-plugin-dialog`·`tauri-plugin-window-state`는 Rust 1.94를 요구해 쓰지 않는다. 다이얼로그는 `rfd`, 창 위치는 `shell.rs`가 직접 저장한다.

## 규칙
- 파일 읽기·프로세스 조회·외부 실행·파일 이동은 `crates/core`에만 둔다. UI는 id만 넘기고, Rust가 목록을 다시 만들어 그 id를 찾는다(임의 경로 접근 방지).
- 어느 도구의 파일에도 쓰지 않는다. 예외는 Claude Code 스킬·에이전트 삭제/복원(같은 볼륨 안 `agent-dash-trash/`로 rename)뿐이다. 영구 삭제 기능은 두지 않는다. 다른 도구의 항목은 읽기 전용이다.
- 인증·자격 증명·key·lock 파일은 열지 않는다(Codex `auth.json`, Qwen `oauth_creds.json`, Cursor `store.db` 등). lock은 `read_dir`로 파일 이름만 본다. 계정 id는 어떤 형태로도 UI·export에 내보내지 않는다.
- SQLite는 `providers/sqlite.rs`의 `open`으로만 연다(읽기 전용, 옆에 파일을 만들지 않음, query마다 짧은 트랜잭션). `sqlite`·`zstd` cargo feature는 기본으로 켜져 있고 bundled sqlite라 3 OS CI에서 그대로 빌드된다. 끄고도(`--no-default-features`) 빌드·테스트가 통과해야 한다.
- provider를 추가할 때: 형식의 근거를 모듈 doc에 적고, 합성 fixture 테스트를 붙이고(실제 내용 복사 금지), 모르는 필드는 무시하고, 추정한 상태는 `status: None`으로 넘겨 inferred가 되게 하고, 확인된 resume 명령만 넣는다. 토큰이 없거나 단가를 모르면 비용은 "—"다. `others()`와 `ui/lib/agents.ts`의 순서를 맞춘다.
- 앱이 쓰는 파일(사용량 캐시 `usage-<hash>.json`, 환경설정, 창 위치)은 Tauri 앱 데이터 폴더에만 둔다. 설정 디렉터리(`~/.claude`) 아래에는 절대 두지 않는다.
- 링크로 설치된 스킬은 링크만 옮긴다. 플러그인 항목은 삭제하지 않고 `claude plugin uninstall` 명령만 안내한다.
- 내부 pipe/소켓(`messagingSocketPath`)에 연결하지 않는다. `sessions/*.key`는 읽지 않는다.
- 네트워크 요청은 업데이트 확인(GitHub releases API, 사용자가 버튼을 눌렀을 때)뿐이다. 세션·경로·사용량을 밖으로 보내지 않는다.
- 비공식 형식이므로 모르는 필드·`type`은 무시하고 에러로 만들지 않는다. 형식이 바뀌면 테스트 fixture부터 고친다.
- 비용은 항상 "추정(API 단가)"으로 표시한다. 단가는 `pricing.rs` 한 곳에서 관리한다(사용자가 고친 단가 포함). 크레딧 과금 도구나 단가를 모르는 모델은 "—".
- 화면에 보이는 파생 값(합계, 비율, 시리즈, 상태 판정)은 `crates/core`에서 계산하고 테스트한다. UI는 표시용 변환만 한다.
- Rust가 필요한 설정(갱신 주기, autostart, 트레이, 설정 폴더, zoom, 도구별 on/off)은 Tauri 커맨드를 거치고 값은 Rust에서 검증한다.
- 색: 파랑은 선택·live, amber는 needs-input 전용(속이 빈 amber는 조용해진 세션: 기다린다고 추정), working은 `--work`, 빨강은 실패·한계. 좁은 패널은 가로 스크롤을 만들지 않는다(`min-w-0` + 고정 grid + 말줄임, 경로는 `MiddleEllipsis`).
- 글자: 라벨·탭·버튼·제목·문장은 sans(Inter) + sentence case. 독립 수치·id·경로·코드·타임라인만 mono(`num` 또는 `font-mono`), 문장 속 숫자는 sans + `tabular-nums`. 대문자는 `micro`(= `caption`)와 표 헤더 `dataHead`뿐이다. 글자 크기는 `text-2xs`(11)부터 `text-2xl`(32)까지의 scale만 쓰고 `text-[13px]` 같은 임의 값을 만들지 않는다.
- 면: `bg` 위에 `.panel`, 그 안에 `.card`, 떠 있는 것은 `.pop`. 상자 테두리를 더하지 말고 여백과 면으로 묶는다. glow는 헤더 live lamp 하나뿐이다. 데이터 마크는 `text-data`/`bg-data`(파랑은 선택·live·primary 전용).
- 스타일(`Settings.style`: `classic` 기본·`terminal`·`soft`, `data-style`)은 모양·글꼴·면만 바꾸고 색의 뜻은 바꾸지 않는다. 토큰(`--radius-*`, `--font-sans`, `--font-num`, `--caps`)과 `globals.css` 맨 끝의 레이어 밖 규칙으로만 만들고, 컴포넌트에서 스타일을 분기하지 않는다. 그래서 `rounded-[…]` 같은 고정 모서리를 쓰지 않는다(막대·칩은 `rounded-pill`, 상태 램프만 `rounded-full`). 위의 글자·면 규칙은 `classic` 기준이다. 스타일을 더하거나 면 색을 바꾸면 `ui/lib/styles.test.ts`가 대비를 검사한다.
- 색 토큰을 바꾸면 `ui/lib/agents.test.ts`의 대비 검사(모든 테마·accent·모드에서 4.5:1)와 `assets/brand/palette.json` 일치 검사가 지켜야 할 기준이다.
- 표의 열 폭은 px로 준다(`ch`는 sans에서 숫자보다 좁다). 오른쪽 정렬 셀은 `dataTable`이 mono로 만든다.
- 저장된 환경설정이 따라와야 하는 기본값 변경은 `ui/lib/settings.ts`의 `SETTINGS_REVISION`을 올리고 `migrate`에 넣는다(scanlines 기본 꺼짐이 revision 2).
- Rust 2024, rustfmt max_width 140. TS 2칸. 새 순수 함수에는 테스트를 붙인다 (Rust `#[cfg(test)]`, UI `ui/lib/*.test.ts`).
- 화면 용어: 도구(Claude Code, Codex …)는 **CLI**, 세션이 부른 것은 **subagent**, 설치된 정의는 **agent**(Skills & agents)다. 섞어 쓰지 않는다.
- 릴리즈 워크플로의 서드파티 action은 커밋 SHA로 고정한다. macOS 빌드 둘은 한 job이다(runner 부족). 태그는 `tauri.conf.json`의 version과 같아야 한다.
- 버전은 `Cargo.toml`·`src-tauri/tauri.conf.json`·`package.json`·`ui/package.json`(+두 lockfile 루트 version, `Cargo.lock`)을 함께 올린다.
