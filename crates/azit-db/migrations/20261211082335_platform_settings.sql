-- 운영 설정. API가 요청마다 읽으므로 값을 바꾸면 재시작 없이 다음 요청부터 반영됩니다.
-- 행이 없으면 코드의 기본값을 쓰고, 형식이 잘못된 값이면 해당 기능이 오류를 냅니다.
CREATE TABLE platform_settings (
    key         TEXT PRIMARY KEY CHECK (key ~ '^[a-z0-9_.]{1,64}$'),
    value       TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE FUNCTION touch_updated_at() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    NEW.updated_at = now();
    RETURN NEW;
END;
$$;

CREATE TRIGGER platform_settings_touch_updated_at
    BEFORE UPDATE ON platform_settings
    FOR EACH ROW EXECUTE FUNCTION touch_updated_at();

-- 코드의 기본값과 같습니다. azit-db 테스트가 둘이 같은지 확인합니다.
INSERT INTO platform_settings (key, value, description) VALUES
    ('checkin.reward_min', '1', '출석 보상 최솟값 (reward_multiple을 곱하기 전)'),
    ('checkin.reward_max', '8', '출석 보상 최댓값 (reward_multiple을 곱하기 전)'),
    ('checkin.reward_multiple', '20', '출석 보상에 곱하는 수 (1 이상)'),
    ('checkin.bonus', '1000', '보너스 당첨 시 주는 금액'),
    ('checkin.bonus_bps', '100', '보너스 당첨 확률 (bps, 10000 = 100%)'),
    ('checkin.day_offset', '+09:00', '출석 하루 경계 UTC 오프셋. 바꾼 날에는 출석 판정이 어긋날 수 있습니다'),
    ('coinflip.bet_min', '1', '동전 뒤집기 최소 배팅액'),
    ('coinflip.bet_max', '9223372036854775807', '동전 뒤집기 최대 배팅액'),
    ('coinflip.win_bonus_bps', '5000', '이겼을 때 배팅액에 더해 주는 비율 (bps, 5000 = 50%)'),
    ('coinflip.loss_divisor_min', '1', '졌을 때 잃는 몫 1/k의 k 상한 (배팅 비율 0일 때, 1 이상)'),
    ('coinflip.loss_divisor_max', '10', '졌을 때 잃는 몫 1/k의 k 상한 (올인일 때)'),
    ('currency.name', '쌀', '화폐 이름 (1~16자)'),
    ('currency.unit', '톨', '금액 뒤에 붙는 단위 (1~16자)');
