-- 유저 ID는 Discord ID입니다.
CREATE TABLE users (
    id         BIGINT PRIMARY KEY CHECK (id > 0),
    is_bot     BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE wallets (
    user_id    BIGINT PRIMARY KEY REFERENCES users (id),
    balance    BIGINT NOT NULL DEFAULT 0 CHECK (balance >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- 거래 내역. 송금은 보내는 쪽과 받는 쪽이 같은 ref_id를 가집니다.
CREATE TABLE ledger (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id       BIGINT NOT NULL REFERENCES users (id),
    amount        BIGINT NOT NULL CHECK (amount <> 0),
    balance_after BIGINT NOT NULL CHECK (balance_after >= 0),
    reason        TEXT NOT NULL CHECK (reason IN ('checkin', 'transfer')),
    ref_id        UUID NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX ledger_user_id_id_idx ON ledger (user_id, id DESC);
CREATE INDEX ledger_ref_id_idx ON ledger (ref_id);

-- checkin_date는 출석 기준 시간대(KST)의 날짜입니다.
CREATE TABLE daily_checkins (
    user_id      BIGINT NOT NULL REFERENCES users (id),
    checkin_date DATE NOT NULL,
    ledger_id    BIGINT NOT NULL REFERENCES ledger (id),
    created_at   TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (user_id, checkin_date)
);

-- 키를 선점한 트랜잭션이 응답까지 함께 저장하므로, 커밋된 행에는 응답이 있습니다.
CREATE TABLE idempotency_keys (
    user_id         BIGINT NOT NULL,
    key             TEXT NOT NULL CHECK (length(key) BETWEEN 1 AND 255),
    request_hash    BYTEA NOT NULL,
    response_status SMALLINT,
    response_body   JSONB,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, key)
);

CREATE INDEX idempotency_keys_created_at_idx ON idempotency_keys (created_at);
