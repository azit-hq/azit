-- 낚싯대 강화 천장. 연속 실패 횟수는 단계가 내려가도 유지되고 성공하면 0이 됩니다.
ALTER TABLE fishers ADD COLUMN rod_fail_streak INT NOT NULL DEFAULT 0 CHECK (rod_fail_streak >= 0);
