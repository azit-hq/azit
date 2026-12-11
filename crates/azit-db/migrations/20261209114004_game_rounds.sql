ALTER TABLE ledger DROP CONSTRAINT ledger_reason_check;
ALTER TABLE ledger ADD CONSTRAINT ledger_reason_check
    CHECK (reason IN ('checkin', 'transfer', 'game_bet', 'game_payout'));

-- 게임 한 판의 기록입니다. 이 판의 거래 내역은 ref_id = id 로 묶입니다.
CREATE TABLE game_rounds (
    id         UUID PRIMARY KEY,
    user_id    BIGINT NOT NULL REFERENCES users (id),
    game       TEXT NOT NULL CHECK (game IN ('coinflip')),
    bet        BIGINT NOT NULL CHECK (bet > 0),
    payout     BIGINT NOT NULL CHECK (payout >= 0),
    -- 게임별 선택과 결과 (예: 동전 뒤집기는 choice, outcome, loss_divisor)
    detail     JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX game_rounds_user_id_created_at_idx ON game_rounds (user_id, created_at DESC);
