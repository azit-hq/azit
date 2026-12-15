# Azit

지인 Discord 서버를 위한 플랫폼. 지갑·미니게임·편의 기능을 Discord 봇, 웹, Activity에서 함께 쓴다.

## 구조

| 경로 | 내용 |
| --- | --- |
| `crates/azit-core` | I/O 없는 도메인 규칙 (지갑, 게임 규칙, 권한, 설정 스키마) |
| `crates/azit-db` | sqlx + PostgreSQL 저장소, 마이그레이션 |
| `crates/azit-api` | axum API 서버 (public / internal 라우터) |
| `crates/azit-catalog` | 낚시 어종 CSV 가져오기·내보내기 도구 |
| `bot/` | discord.py 봇 — API 클라이언트일 뿐 규칙 없음 |
| `deploy/` | 운영용 Docker Compose (api·봇·PostgreSQL) |
| `web/`, `activity/`, `games/` | TypeScript 클라이언트 *(Phase 2~3)* |

모든 클라이언트는 API로만 Core에 접근한다. 자세한 설계는 [docs/plan.md](docs/plan.md).

## 빠른 시작

```sh
cp .env.example .env
docker compose -f compose.dev.yml up -d --wait
cargo test --workspace
cargo run -p azit-api
```

`.env`의 `AZIT_SERVICE_KEY`는 32바이트 이상 임의 문자열로 채운다(예: `openssl rand -hex 32`). DB 테스트는 `.env`의 `DATABASE_URL`(compose의 PostgreSQL)을 쓴다.

SQL을 바꾸면 `crates/azit-db`에서 `cargo sqlx prepare`로 `.sqlx/`를, API를 바꾸면 `AZIT_UPDATE_OPENAPI=1 cargo test -p azit-api --test openapi`로 `openapi/azit.json`을 갱신한다.

어종은 CSV로 관리한다. `DATABASE_URL`을 운영 DB(SSH 터널)로 두고 `cargo run -p azit-catalog -- export fish.csv`로 지금 목록을 받아 고친 뒤, `cargo run -p azit-catalog -- import fish.csv --dry-run`으로 확인하고 `--dry-run` 없이 반영한다. key가 같으면 고치고 없으면 추가하며, 파일에 없는 어종은 지우지 않는다. 길이는 0.1cm, 가격은 1cm당 가격 × 1000 단위다.

툴체인은 `rust-toolchain.toml`(stable)을 따른다. 봇은 [bot/README.md](bot/README.md), 운영 배포는 [deploy/README.md](deploy/README.md)를 본다.

## 기여

작업 규칙은 [CLAUDE.md](CLAUDE.md)를 따른다.

## 라이선스

[MIT](LICENSE)
