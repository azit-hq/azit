# Azit 설계·계획

> 이 문서는 설계 결정과 그 이유를 기록한다. 세부 작업 진행은 GitHub Issues로 관리한다.

## 1. 개요

- 지인 Discord 서버를 위한 플랫폼. 이전 discord.py 봇(Project-D)을 재설계한다.
- 목표
  - 친구들이 실제로 쓰는 지갑·미니게임·편의 기능
  - Discord 봇 / OAuth2 웹 / Activity / Social SDK 학습
  - Rust·웹 공부
- 진행 방식: 작은 PR 단위. 레포는 public, MIT.
- 이전 프로젝트의 데이터 이전은 하지 않는다.

## 2. 아키텍처

백엔드 중심 **모듈러 모놀리스**. 모든 클라이언트는 API를 통해서만 Core에 접근하고, DB에 직접 접근하지 않는다.

```
 Discord 봇 ──(internal 8081, 서비스 키)──┐
 웹 / Activity ──(public 8080, 세션)──────┤
                                          ▼
                              azit-api (axum)
                                │        │
                                ▼        ▼
                          azit-db ──▶ azit-core (순수 규칙)
                                │
                                ▼
                           PostgreSQL
```

### 2.1 Rust workspace

| crate | 종류 | 책임 |
|---|---|---|
| `azit-core` | lib | I/O 없는 순수 로직: 지갑, 게임 규칙, 권한, 설정 스키마, 도메인 오류 |
| `azit-db` | lib | sqlx + PostgreSQL, 마이그레이션, 저장소 |
| `azit-api` | bin | axum 서버, 인증, 오류 변환, OpenAPI |

- 의존 방향: `api → db → core`, `api → core`. core는 다른 crate에 의존하지 않는다.
- core의 `Cargo.toml`에 tokio·sqlx·axum을 넣지 않아 "I/O 없음"을 컴파일러가 강제한다.
- db는 core 타입을 반환한다. repository trait를 core에 두는 헥사고날 구조는 쓰지 않는다. 돈 로직의 핵심 위험(동시성·잠금)은 mock으로 검증할 수 없어 실제 PostgreSQL로 테스트하기 때문이다. 필요해지면 그때 도입한다.
- 오류: core가 도메인 오류 enum을 정의하고, api가 HTTP 상태와 응답 형식으로 변환한다. 한국어 메시지는 api 계층에 둔다.

### 2.2 API

- 서버 하나에 리스너 둘, `AppState` 공유.
  - **public (8080)**: Cloudflare 터널로 외부 노출. 인증은 세션(Phase 2).
  - **internal (8081)**: docker 네트워크 안에서 봇 전용. compose에서 `ports:`로 publish하지 않는다. admin 엔드포인트는 여기에만.
- 엔드포인트는 `/v1/me/...` 형태. "나"는 인증 계층이 결정한다.
  - internal: 서비스 키 + `X-Azit-Act-As: <discord_id>`
  - public: 세션
- admin 권한은 서비스 키만으로 부여하지 않는다. Act-As 유저의 `user_roles`를 Core 권한 규칙으로 검사하고, 그 유저를 `actor_id`로 기록한다.
- 오류 형식:
  ```json
  {"error": {"code": "INSUFFICIENT_FUNDS", "message": "잔액이 부족합니다."}}
  ```
- OpenAPI(utoipa) → `openapi/azit.json` → 클라이언트 생성(Python 봇, 이후 TS). CI에서 스펙 diff를 검사한다. 생성기 선택은 API 첫 PR에서 정한다.

### 2.3 클라이언트

- **bot/**: discord.py + httpx + pydantic-settings, uv. 얇은 API 클라이언트로, 게임 규칙·잔액 계산이 없다.
  - 슬래시 명령어만 쓴다. 접두사 명령어는 없다(`command_prefix=commands.when_mentioned`).
  - Message Content 등 특권 인텐트는 모두 끈다.
  - 명령어 이름은 한국어 `name_localizations`를 붙인다.
- **web/** (Phase 2), **activity/** (Phase 3): TypeScript. Activity는 Phaser를 쓸 예정이다.

### 2.4 Activity: 런처 하나 + 게임 여러 개

- 기존 Discord 앱(운영용·테스트용)에 Activity를 켜고, 런처 안에서 게임을 고른다.
- 이 방식을 고른 이유
  - 게임마다 Discord 앱을 만들 필요가 없다. 앱마다 OAuth·URL 매핑·테스터 설정이 따로 필요하다.
  - 게임 추가가 코드 작업으로만 끝난다.
  - 인증·세션 교환·잔액 표시를 런처에서 한 번만 구현한다.
- 게임은 별도 패키지(`games/<name>`)로 두고 런처가 lazy import한다. 특정 게임을 독립 앱으로 분리해야 할 때는 껍데기 앱만 새로 만들면 된다.
- 같은 인스턴스 참가자의 "현재 게임" 상태는 서버가 관리한다.

## 3. 레포 구조

모노레포를 쓴다. 게임 하나를 추가하면 core 규칙 + API + 클라이언트가 함께 바뀌고, 클라이언트는 OpenAPI 스펙으로 묶여 있다. 레포를 나누면 기능 하나마다 여러 레포에 PR을 내고 스펙 버전을 맞춰야 한다. 나중에 필요해지면 `git filter-repo`로 디렉터리 단위로 분리할 수 있다.

```
azit/
├─ Cargo.toml · Cargo.lock · rust-toolchain.toml
├─ crates/
│  ├─ azit-core/
│  ├─ azit-db/          # migrations/, .sqlx/
│  └─ azit-api/
├─ bot/                 # uv 프로젝트, src/azit_bot/, tests/
├─ openapi/azit.json
├─ compose.dev.yml      # 로컬 PostgreSQL
├─ deploy/              # 운영 compose, env 예시
├─ package.json         # TS workspace 루트 (Phase 2~3)
├─ packages/            # api-client, activity-kit
├─ web/
├─ activity/            # 런처
├─ games/<name>/
├─ docs/                # plan.md, adr/
└─ .github/
```

각 디렉터리는 해당 작업 PR에서 만든다. 빈 디렉터리를 미리 만들지 않는다.

## 4. 돈 규칙 (가장 중요)

- 화폐는 정수 `BIGINT`. 지갑은 유저 단위 전역. 유저 = Discord ID(`BIGINT`).
- 모든 잔액 변경은 Core 규칙 + ledger 기록을 거친다.
- ledger 컬럼: `user_id`, `amount`, `balance_after`, `reason`, `source`(bot/web/activity/social/external), `actor_id`, `guild_id`, `ref_id`, `metadata`, `created_at`.
  - `balance_after`는 감사·디버깅용이다.

### 4.1 돈이 움직이는 요청의 처리 순서

1. `Idempotency-Key` 필수(봇은 interaction ID). 없으면 거부.
2. 트랜잭션 시작.
3. 멱등키 선점: `INSERT ... ON CONFLICT DO NOTHING`으로 키 행을 만든다.
   - 이미 있으면 그 행을 `FOR UPDATE`로 잠가 앞선 요청이 끝나길 기다린다.
   - 본문 해시가 같으면 저장된 응답을 그대로 돌려주고 끝낸다.
   - 본문 해시가 다르면 `422 IDEMPOTENCY_KEY_REUSED`.
4. 관련 지갑 보장: `INSERT ... ON CONFLICT DO NOTHING`. 행이 없으면 `FOR UPDATE`로 잠글 수 없기 때문이다.
5. 지갑을 user_id 오름차순으로 `SELECT ... FOR UPDATE`. 교착을 막기 위해서다.
6. Core 규칙 검사.
7. ledger 추가 + 잔액 갱신 + 멱등 응답 저장 → 커밋.

멱등키 선점과 잔액 변경이 같은 트랜잭션이므로, 중간에 실패하면 키도 함께 롤백되어 재시도할 수 있다.

### 4.2 멱등키

- 유일 범위
  - internal(봇): `(api_client_id, key)`
  - public(웹·Activity 세션): `(user_id, key)`
  - MVP는 `api_clients`가 없으므로 internal도 Act-As 유저 기준 `(user_id, key)`를 쓴다.
- 저장 내용: 요청 본문 해시, 최초 응답(상태 + 본문), 생성 시각.
- 같은 키 + 같은 본문이면 저장된 응답을 다시 돌려준다. 같은 키 + 다른 본문이면 `422 IDEMPOTENCY_KEY_REUSED`.
- 보존 기간: 24시간.

### 4.3 불변식 (테스트로 상시 유지)

- 지갑 잔액 == 해당 유저 ledger `amount` 합
- 송금(`reason = transfer`)의 같은 `ref_id` 합 == 0. 지급·회수·게임 보상은 대상이 아니다.
- 게임 한 판(`game_rounds`)의 `payout - bet` == 같은 `ref_id`(= 판 ID) 거래 내역 합. `game_bet`·`game_payout` 항목은 반드시 판 기록이 있다.
- 잔액 >= 0 (DB `CHECK` 포함)
- 같은 멱등키는 두 번 처리되지 않는다
- 동시 송금에도 음수 잔액이 생기지 않는다

### 4.4 신뢰 경계

- 유저 ID는 인증 계층에서만 얻는다.
- 게임 결과는 서버가 결정한다.

## 5. 설정값 3층

| 층 | 저장 위치 | 예 |
|---|---|---|
| 인프라·시크릿 | 환경변수 (`AZIT_*`, `DISCORD_*`) | DB URL, 봇 토큰, 서비스 키 |
| 운영 설정 | DB (`platform_settings` 전역, `guild_settings` 서버별, `settings_history` 변경 기록) | 화폐 표시 이름, 출첵 보상 |
| 규칙·구조 | 코드 | ledger, 음수 금지, 권한 |

- 환경변수
  - `.env`는 커밋하지 않고 `.env.example`만 커밋한다.
  - Rust는 시작 시 설정 구조체로 읽고 검증한다(fail fast). `dotenvy`는 개발 때만 쓴다.
  - Python은 pydantic-settings.
  - 서비스별로 env 파일을 나눈다. 예: 봇은 DB 비밀번호를 모른다.
- 운영 설정: 값은 DB, 기본값은 `crates/azit-api/defaults.toml`(시작할 때 DB에 없는 키만 채움). Core에 타입 있는 스키마를 둔다. 화폐 표시 이름 기본값은 화폐 "쌀", 단위 "톨".
- 규칙·구조: 설정으로 끌 수 없다.

## 6. 기술 결정

| 항목 | 결정 |
|---|---|
| Rust | edition 2024, `rust-toolchain.toml` = `stable`. 새 stable의 clippy 린트로 CI가 깨지면 fix PR로 대응 |
| Python | 3.15 + uv. 최신 문법을 적극 사용한다. 의존성(특히 aarch64 wheel) 설치가 안 되면 3.14로 내리고 사유를 PR에 적는다 |
| DB | PostgreSQL 17+ |
| 시간 | UTC 저장. 출첵 리셋은 KST 00:00. `daily_checkins`에 KST 기준 `checkin_date DATE` + `UNIQUE(user_id, checkin_date)` |
| 배포 | aarch64 홈서버 + docker compose. GitHub Actions에서 arm64로 빌드해 `ghcr.io/azit-hq/*`(public)에 푸시. 푸시는 main 머지 때만 |
| 외부 노출 | Cloudflare 터널로 public 라우터만. 도메인은 설정값(예: `azit.example.com`) |
| Discord 앱 | 테스트용(Azit Dev, 테스트 서버)과 운영용(Azit, 운영 서버) 2개 |

## 7. Phase 0: 기반

| ID | 작업 | 담당 | 완료 기준 |
|---|---|---|---|
| P0-1 | README, CLAUDE.md, docs/plan.md, .gitignore, .gitattributes, .editorconfig, rust-toolchain.toml, Cargo workspace(빈 crate 3개) | 위임 | `cargo build` 통과 |
| P0-2 | CI (Rust/Python, 경로 필터) | 위임 | PR에서 fmt·clippy·test·ruff·pytest 실행 |
| P0-3 | `compose.dev.yml`(PostgreSQL) + azit-api `/health`, `/ready`, 설정 로딩, 라우터 뼈대 | 위임 | 로컬에서 두 포트 응답 |
| P0-4 | azit-db 마이그레이션 v1 + sqlx offline | 위임 | 마이그레이션 적용, `.sqlx/` 커밋 |
| P0-5 | api Dockerfile(aarch64) + GHCR 푸시 | 위임 | main 머지 시 이미지 푸시 |
| P0-6 | 봇 뼈대(`/ping`, 내부 API `/health` 호출, Dockerfile) | 위임 | 테스트 서버에서 `/ping` 응답, pytest 테스트 1개 이상(없으면 CI의 pytest가 실패), `python.yml`의 paths에 `.github/workflows/python.yml` 추가 |
| P0-7 | 홈서버 배포, 외부 `/health` 확인 | 메인테이너 | 외부에서 `/health` 200 |

P0-4 테이블: `users`, `user_roles`, `guilds`, `guild_settings`, `platform_settings`, `settings_history`, `wallets`, `ledger`, `daily_checkins`, `idempotency_keys`, `api_clients`.

MVP(봇 지갑)는 이 중 `users`, `wallets`, `ledger`, `daily_checkins`, `idempotency_keys` 5개만 만들고, 리스너는 internal 하나만 연다. 서비스 키는 `api_clients` 대신 환경변수 하나로 둔다. 나머지 테이블과 public 리스너는 필요해질 때 추가한다.

## 8. Phase 1: 지갑 (요약)

1. core 지갑 도메인
2. db 지갑 저장소 + 동시성 테스트
3. API 인증·오류·멱등키·OpenAPI
4. `/v1/me/wallet`, `ledger`, `checkin`, `transfers`
5. 봇 명령어 `/wallet` `/checkin` `/transfer` `/ledger` (한국어 `name_localizations`)
6. admin grant/revoke (`actor_id` 기록)
7. 운영 설정 (`/admin settings`)
8. 동전 뒤집기
9. 운영 서버 투입

## 9. 미결정

- OpenAPI 클라이언트 생성기 (Python, TS)
- TS workspace 도구 (pnpm 또는 bun)
- 웹 세션 방식 (Phase 2)

## 10. 레포 설정 체크리스트 (GitHub에서 직접)

- [ ] 머지 방식: squash only
- [ ] Actions: fork PR 워크플로 승인 필요
- [ ] GHCR 패키지 public 설정
