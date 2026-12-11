-- 아이템 카탈로그. key는 코드에서 아이템을 가리킬 때 쓰는 고정 식별자입니다.
-- 행을 지우지 않고 is_active로 지급을 막습니다. 이미 가진 아이템은 그대로 남습니다.
CREATE TABLE items (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    key         TEXT NOT NULL UNIQUE CHECK (key ~ '^[a-z0-9_]{1,64}$'),
    name        TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    description TEXT NOT NULL DEFAULT '' CHECK (length(description) <= 1000),
    -- 한 유저가 가질 수 있는 최대 수량입니다. NULL이면 제한이 없습니다.
    max_stack   BIGINT CHECK (max_stack > 0),
    is_active   BOOLEAN NOT NULL DEFAULT TRUE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE inventories (
    user_id    BIGINT NOT NULL REFERENCES users (id),
    item_id    BIGINT NOT NULL REFERENCES items (id),
    quantity   BIGINT NOT NULL DEFAULT 0 CHECK (quantity >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, item_id)
);

-- 아이템 거래 내역. 돈과 함께 움직이는 작업은 거래 내역(ledger)과 같은 ref_id를 가집니다.
CREATE TABLE item_ledger (
    id             BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id        BIGINT NOT NULL REFERENCES users (id),
    item_id        BIGINT NOT NULL REFERENCES items (id),
    delta          BIGINT NOT NULL CHECK (delta <> 0),
    quantity_after BIGINT NOT NULL CHECK (quantity_after >= 0),
    reason         TEXT NOT NULL CHECK (reason IN ('grant', 'revoke')),
    ref_id         UUID NOT NULL,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX item_ledger_user_id_id_idx ON item_ledger (user_id, id DESC);
CREATE INDEX item_ledger_ref_id_idx ON item_ledger (ref_id);
