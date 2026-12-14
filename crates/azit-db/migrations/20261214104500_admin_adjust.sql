-- 관리자가 쌀을 직접 지급·회수한 기록입니다.
ALTER TABLE ledger DROP CONSTRAINT ledger_reason_check;
ALTER TABLE ledger ADD CONSTRAINT ledger_reason_check
    CHECK (reason IN (
        'checkin', 'transfer', 'game_bet', 'game_payout',
        'fish_sale', 'fishing_reward', 'rod_enhance', 'fishing_upgrade',
        'bottle_throw', 'duel_stake', 'duel_payout', 'fish_theft', 'admin_adjust'
    ));
