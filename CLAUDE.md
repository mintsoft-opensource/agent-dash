# agent-gui

로컬 Claude Code 세션 전체와 스킬·에이전트를 보는 크로스플랫폼(macOS·Windows·Linux) 데스크톱 GUI. 스택·디자인·규칙은 형제 프로젝트 `pm2-gui`, `btop-gui`와 같다.
사용자용 설명은 `README.md`, 요구사항은 `docs/PRD.md`, 이 파일은 구조와 개발 규칙·함정만 둔다.

## 구조
| 경로 | 역할 |
|---|---|
| `crates/core/src/config.rs` | 설정 디렉터리 (`$CLAUDE_CONFIG_DIR` → `~/.claude`) |
| `crates/core/src/registry.rs` | `sessions/<pid>.json` 파싱, PID 재사용 판정(프로세스 시작 시각 ≤ `startedAt`+5초) |
| `crates/core/src/transcript.rs` | `Tail`(바이트 offset 증분 읽기, 파일이 줄면 처음부터) + `Stats`(usage를 message id로 중복 제거, 타임라인 최근 400개) |
| `crates/core/src/monitor.rs` | 레지스트리 + 프로세스 생존 + 세션별 transcript/subagents 추적 → `Snapshot` |
| `crates/core/src/pricing.rs` | 모델별 API 단가 (캐시 쓰기 5분 1.25배·1시간 2배, 캐시 읽기는 모델별) |
| `crates/core/src/extensions.rs` | 스킬·에이전트 목록(사용자·실행 중 세션의 프로젝트·플러그인), 휴지통 이동·복원 |
| `crates/core/src/open.rs` | 터미널/폴더 열기 (OS별 후보를 `Command::args`로 순서대로 시도) |
| `crates/core/examples/snapshot.rs` | 실데이터 확인용: `cargo run -p agent-gui-core --example snapshot` |
| `src-tauri` | Tauri 2 셸. 수집 스레드가 `snapshot` emit. 커맨드 `set_interval`, `timeline`, `open_in`, `list_extensions`, `remove_extension`, `list_trash`, `restore_extension` |
| `ui` | Next.js 정적 export + Tailwind v4. `components/Dashboard.tsx`가 탭(세션 / 스킬·에이전트)을 가진 단일 화면 |

## 데이터 사실 (2026-12 Windows 실측, macOS·Linux 미검증)
- `sessions/<pid>.json`의 `status`: `busy`, `idle`, `waiting`(입력·승인 대기). 모르는 값은 그대로 표시.
- transcript는 응답 블록마다 레코드가 하나씩이고 같은 `message.id`의 usage가 반복된다 → 반드시 id로 중복 제거.
- `projects/` 폴더명은 cwd를 `-`로 치환한 것이라 되돌릴 수 없다(원래 `-`와 구분 불가). 경로는 항상 레지스트리 `cwd`를 쓰고, transcript는 `projects/*/<sessionId>.jsonl`로 찾는다.
- 사용자 스킬 대부분이 `~/.agents/skills/*`를 가리키는 심볼릭 링크다. `skills/.trash` 같은 점(.) 폴더는 무시한다.
- 900MB가 넘는 transcript도 있다. 실행 중 세션만 읽고, 전체를 메모리에 올리지 않는다.

## 명령
```bash
npm ci && npm --prefix ui ci
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
npm --prefix ui run typecheck && npm --prefix ui test
npm run dev                              # Next dev :3458 + Tauri
npx tauri build
```
- `src-tauri`는 `ui/out`을 임베드한다. Rust만 빌드할 때도 `npm --prefix ui run build`가 먼저 필요하다.
- UI 도구(vitest/rolldown)는 Node `^20.19 || >=22.12`가 필요하다. 낮으면 optional 네이티브 바인딩이 설치되지 않아 vitest가 `rolldown-binding` 에러로 죽는다.

## 규칙
- 파일 읽기·프로세스 조회·외부 실행·파일 이동은 `crates/core`에만 둔다. UI는 id만 넘기고, Rust가 목록을 다시 만들어 그 id를 찾는다(임의 경로 접근 방지).
- Claude Code 파일에는 쓰지 않는다. 예외는 스킬·에이전트 삭제/복원(같은 볼륨 안 `agent-gui-trash/`로 rename)뿐이다. 영구 삭제 기능은 두지 않는다.
- 링크로 설치된 스킬은 링크만 옮긴다. 플러그인 항목은 삭제하지 않고 `claude plugin uninstall` 명령만 안내한다.
- 내부 pipe/소켓(`messagingSocketPath`)에 연결하지 않는다. `sessions/*.key`는 읽지 않는다.
- 비공식 형식이므로 모르는 필드·`type`은 무시하고 에러로 만들지 않는다. 형식이 바뀌면 테스트 fixture부터 고친다.
- 비용은 항상 "추정(API 단가)"으로 표시한다. 단가는 `pricing.rs` 한 곳에서 관리한다.
- Rust 2024, rustfmt max_width 140. TS 2칸. 새 순수 함수에는 테스트를 붙인다 (Rust `#[cfg(test)]`, UI `ui/lib/lib.test.ts`).
- 버전은 `Cargo.toml`·`src-tauri/tauri.conf.json`·`package.json`·`ui/package.json`(+두 lockfile 루트 version)을 함께 올린다.
