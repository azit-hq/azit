ALTER TABLE ledger DROP CONSTRAINT ledger_reason_check;
ALTER TABLE ledger ADD CONSTRAINT ledger_reason_check
    CHECK (reason IN (
        'checkin', 'transfer', 'game_bet', 'game_payout',
        'fish_sale', 'fishing_reward', 'rod_enhance', 'fishing_upgrade',
        'bottle_throw', 'duel_stake', 'duel_payout'
    ));

ALTER TABLE item_ledger DROP CONSTRAINT item_ledger_reason_check;
ALTER TABLE item_ledger ADD CONSTRAINT item_ledger_reason_check
    CHECK (reason IN (
        'grant', 'revoke',
        'catch', 'sell', 'starter', 'enhance', 'aquarium_in', 'aquarium_out'
    ));
