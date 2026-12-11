-- 같은 아이템이라도 variant가 다르면 따로 쌓습니다. (예: 물고기 길이, 낚싯대 강화 단계)
-- max_stack은 variant를 모두 더한 수량에 적용합니다.
ALTER TABLE inventories ADD COLUMN variant BIGINT NOT NULL DEFAULT 0;
ALTER TABLE inventories DROP CONSTRAINT inventories_pkey;
ALTER TABLE inventories ADD PRIMARY KEY (user_id, item_id, variant);

ALTER TABLE item_ledger ADD COLUMN variant BIGINT NOT NULL DEFAULT 0;
