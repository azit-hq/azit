-- 코드의 기본값과 같습니다. azit-db 테스트가 둘이 같은지 확인합니다.
INSERT INTO platform_settings (key, value, description) VALUES
    ('transfer.min', '1', '한 번에 보낼 수 있는 최소 금액 (1 이상)'),
    ('transfer.max', '9223372036854775807', '한 번에 보낼 수 있는 최대 금액'),
    ('ledger.default_limit', '20', '거래 내역 조회 개수를 정하지 않았을 때 보여 주는 개수 (max_limit 이하)'),
    ('ledger.max_limit', '100', '거래 내역을 한 번에 조회할 수 있는 최대 개수'),
    ('idempotency.retention_hours', '24', '같은 요청 재시도를 한 번만 처리하는 기간 (시간, 1 이상)');
