-- 잡으면 보관함에 넣지 않고 가치만큼 쌀을 뺏어 가는 어종입니다.
ALTER TABLE fish_species ADD COLUMN steals BOOLEAN NOT NULL DEFAULT FALSE;

-- Project-D에서 옮긴 성마이너스(원래 가격 계수 -1, 이전 때 0)를 뺏어 가는 물고기로 바꾸고,
-- 평균 300톨을 뺏도록 1cm당 가격을 정합니다. 없으면 아무것도 바꾸지 않습니다.
-- 길이 위치 t = u^k일 때 평균 가치 = 가격 × (최소 × (1 + 1/(k+1)) + 폭 × (1/(k+1) + 1/(2k+1))) / 10000
WITH target AS (
    SELECT f.item_id, f.min_length, f.max_length,
           coalesce(f.length_exponent, (
               SELECT value::INT FROM platform_settings WHERE key = 'fishing.length_exponent'
           ), 2) AS k
    FROM fish_species f
    JOIN items i ON i.id = f.item_id
    WHERE i.key = 'fish_66'
)
UPDATE fish_species f
SET steals = TRUE,
    price_per_cm_milli = round(
        3000000 / (t.min_length * (1 + 1.0 / (t.k + 1))
                   + (t.max_length - t.min_length) * (1.0 / (t.k + 1) + 1.0 / (2 * t.k + 1)))
    )
FROM target t
WHERE f.item_id = t.item_id;

ALTER TABLE ledger DROP CONSTRAINT ledger_reason_check;
ALTER TABLE ledger ADD CONSTRAINT ledger_reason_check
    CHECK (reason IN (
        'checkin', 'transfer', 'game_bet', 'game_payout',
        'fish_sale', 'fishing_reward', 'rod_enhance', 'fishing_upgrade',
        'bottle_throw', 'duel_stake', 'duel_payout', 'fish_theft'
    ));
