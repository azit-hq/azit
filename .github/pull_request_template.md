## 요약

<!-- 무엇을, 왜 바꿨는지 2~3줄 -->

관련 작업: <!-- 예: P0-3, #12 -->

## 변경 유형

- [ ] feat
- [ ] fix
- [ ] refactor
- [ ] docs
- [ ] chore / ci

## 검증

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `ruff check` / `ruff format --check` (bot 변경 시)
- [ ] `pytest` (bot 변경 시)

## 돈 규칙 체크리스트 (잔액·ledger를 건드리면 필수)

- [ ] 모든 잔액 변경이 Core 규칙과 ledger 기록을 거친다
- [ ] 돈이 움직이는 요청은 `Idempotency-Key`를 요구하고, 같은 키·다른 본문은 거부한다
- [ ] 트랜잭션 안에서 지갑을 ID 오름차순으로 `SELECT ... FOR UPDATE` 한다
- [ ] 유저 ID는 인증 계층에서만 얻는다 (요청 본문·쿼리 신뢰 안 함)
- [ ] 게임 결과는 서버가 결정한다
- [ ] 불변식 테스트 통과: 잔액 == ledger 합, 송금 ref_id 합 == 0, 잔액 >= 0, 멱등키 중복 처리 없음, 동시 송금에도 음수 없음
- [ ] 해당 없음

## 보안·설정

- [ ] 시크릿·도메인·서버/채널 ID 하드코딩 없음 (설정 또는 자리표시자)
- [ ] API 변경 시 `openapi/azit.json`과 생성 클라이언트 갱신
- [ ] 새 환경변수는 `.env.example`에 반영
