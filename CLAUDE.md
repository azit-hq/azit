# CLAUDE.md

Azit 레포에서 작업하는 AI 어시스턴트용 지침. 설계 전체는 [docs/plan.md](docs/plan.md).

## 프로젝트 한 줄

지인 Discord 서버용 플랫폼. Rust 백엔드(모듈러 모놀리스)가 지갑·게임 규칙을 소유하고, 봇·웹·Activity는 API만 호출하는 얇은 클라이언트다.

## 디렉터리

- `crates/azit-core` — I/O 없는 순수 로직. tokio·sqlx·axum 등 I/O 의존성 추가 금지.
- `crates/azit-db` — sqlx + PostgreSQL, 마이그레이션, `.sqlx/` 오프라인 데이터.
- `crates/azit-api` — axum. public(8080)·internal(8081) 라우터. admin은 internal에만.
- `bot/` — discord.py + httpx + pydantic-settings (uv). 규칙·잔액 계산 금지.
- `web/`, `activity/`, `games/`, `packages/` — TypeScript (Phase 2~3).

의존 방향: `api → db → core`, `api → core`. core는 다른 crate에 의존하지 않는다.

## 역할 분담

- 모든 구현(`azit-core` 도메인 규칙, axum 핸들러 포함)은 Claude가 작성하고, 메인테이너는 리뷰한다.
- 서버 접속이 필요한 배포 작업만 메인테이너가 직접 한다.

## 작업 규칙

- main 직접 푸시 금지. 작업 하나 = PR 하나(30분 안에 리뷰 가능한 크기).
- 브랜치 접두사는 Conventional Commits 타입을 그대로 쓴다: `feat/` `fix/` `chore/` `docs/` `ci/` `refactor/` `test/` `perf/` `build/`. 커밋: Conventional Commits. 머지: squash.
- PR은 Draft로 올린다. 본문에 요약과 검증 결과를 적는다.
- Core부터, 테스트부터.
- CI 통과 필수: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, `ruff`, `pytest`.
- 시크릿·도메인·서버/채널 ID 하드코딩 금지. 운영 값은 설정으로, 문서·예시는 `example.com`, `<guild_id>` 같은 자리표시자.
- API를 바꾸면 `openapi/azit.json`과 생성 클라이언트를 함께 갱신한다.
- 스캐폴딩·의존성은 명령어 우선: `cargo new`, `cargo add`, `uv init`, `uv add` 등. 생성기가 없는 파일만 직접 쓴다.
- GitHub Actions: `pull_request_target` 사용 금지. 이미지 푸시는 main 머지 때만. 서드파티 action은 커밋 SHA로 고정하고 태그는 뒤에 주석으로 적는다. 기본 권한은 `contents: read`.
- 코드 주석은 정말 필요할 때만 단다. 코드·crate 이름·문서가 이미 말하는 내용(예: crate 역할 설명)은 쓰지 않는다. 주석 문체는 "~입니다"체.
- 로그·panic 메시지는 영어, 사용자에게 보이는 메시지(API 오류)만 한국어.
- 봇 화면은 앱(지갑·동전·낚시)마다 공개 카드 한 장을 고쳐 쓴다(`azit_bot.ui.Page`). 한 번에 끝나는 일은 결과 카드, 지갑·낚시는 허브에서 들어갔다가 [돌아가기]로 나온다(탭 줄 없음). 버튼 색은 초록 실행·파랑 고르기·회색 이동, 결과는 `잔액 : N (+변동)` 줄로 끝낸다. 오류, 아직 아무도 안 건진 병 편지 내용, 회색 ❔ 설명 창, 도움말만 본인에게만 보인다.
- 버튼·메뉴는 전부 `azit_bot.router`의 영구 버튼(`az1:앱:동작:주인:인자`, 100자 이하)으로 만들고 `@Router.route`로 처리한다. 누를 때마다 API에서 다시 불러온다. 남의 화면은 조용히 무시되고(주인 없는 `-` 버튼만 누구나), 돈이 움직이는 버튼은 custom_id에 멱등키 조각을 넣는다.
- 공개 구조체·열거형에는 무엇인지 한 줄 doc 주석만 단다. 필드·variant는 이름만으로 알 수 없을 때만 짧게. 사용자가 쓴 주석은 지우거나 바꾸지 않는다.
- Rust 파일 안의 배치 순서:
  1. `use` (표준 라이브러리 → 외부 crate → `crate::`)
  2. 공개 상수 (`pub const`)
  3. 핵심 도메인 타입 (`pub struct`, `pub enum`)과 `impl` 블록
  4. 핵심 공개 함수
  5. 보조 공개 함수
  6. 내부 전용 상수·헬퍼 (`const`, `fn`)
  7. `#[cfg(test)] mod tests`
- 같은 실수를 반복하면 이 파일에 규칙을 추가한다.

## 돈 규칙 (가장 중요)

- 화폐는 정수(`BIGINT`/`i64`). 지갑은 유저 단위 전역. 유저 = Discord ID.
- 용어: 코드 식별자는 `ledger`, 사용자에게 보이는 말과 주석은 "거래 내역"("원장"은 쓰지 않는다).
- 모든 잔액 변경은 Core 규칙 + ledger 기록을 거친다. 설정으로 끌 수 없다.
- 돈이 움직이는 요청: `Idempotency-Key` 필수 → 트랜잭션 → 멱등키 선점(기존 키면 저장 응답 반환 또는 422) → 지갑 보장(`INSERT ... ON CONFLICT DO NOTHING`) → ID 오름차순 `SELECT ... FOR UPDATE` → Core 검사 → ledger + 잔액 갱신.
- 불변식 테스트 상시 유지: 잔액 == ledger 합, 송금 ref_id 합 == 0, 잔액 >= 0(DB CHECK 포함), 멱등키 중복 처리 없음, 동시 송금에도 음수 없음.
- 클라이언트를 믿지 않는다: 유저 ID는 인증에서만, 게임 결과는 서버가 결정.

## 설정 3층

1. 인프라·시크릿: 환경변수(`AZIT_*`, `DISCORD_*`). `.env` 커밋 금지, `.env.example`만. 시작 시 검증(fail fast).
2. 운영 설정: DB(`platform_settings`, `guild_settings`, `settings_history`). 기본값은 `crates/azit-api/defaults.toml`에만 두고, API가 시작할 때 DB에 없는 키만 채운다. 코드에는 키만 둔다. 테스트는 `azit_core::fixtures`의 고정값을 쓴다.
3. 규칙·구조: 코드에만.

## 검증 명령어

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## 반복 실수 기록

<!-- 같은 실수가 반복되면 여기에 규칙으로 추가 -->
