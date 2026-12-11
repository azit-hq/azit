-- 낚시터. unlock_cost가 0인 낚시터는 누구나 쓸 수 있습니다.
CREATE TABLE fishing_spots (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    key         TEXT NOT NULL UNIQUE CHECK (key ~ '^[a-z0-9_]{1,64}$'),
    name        TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    unlock_cost BIGINT NOT NULL DEFAULT 0 CHECK (unlock_cost >= 0),
    sort_order  INT NOT NULL DEFAULT 0,
    is_active   BOOLEAN NOT NULL DEFAULT TRUE
);

INSERT INTO fishing_spots (key, name, unlock_cost, sort_order) VALUES ('river', '강', 0, 0);

-- 어종. 이름·설명은 items에 두고, 잡은 물고기는 inventories에 variant = 길이(0.1cm)로 쌓습니다.
CREATE TABLE fish_species (
    item_id            BIGINT PRIMARY KEY REFERENCES items (id),
    spot_id            BIGINT NOT NULL REFERENCES fishing_spots (id),
    grade              TEXT NOT NULL
        CHECK (grade IN ('common', 'uncommon', 'rare', 'epic', 'legendary', 'mythic')),
    min_length         INT NOT NULL CHECK (min_length > 0),
    max_length         INT NOT NULL,
    -- 1cm당 가격 × 1000. 가치 = 이 값 × 길이(0.1cm) × (1 + 길이 비율) / 10000
    price_per_cm_milli BIGINT NOT NULL CHECK (price_per_cm_milli >= 0),
    weight             INT NOT NULL DEFAULT 100 CHECK (weight >= 0),
    -- NULL이면 운영 설정의 기본 지수를 씁니다.
    length_exponent    INT CHECK (length_exponent BETWEEN 1 AND 5),
    variant_of         BIGINT REFERENCES fish_species (item_id),
    is_junk            BOOLEAN NOT NULL DEFAULT FALSE,
    CHECK (min_length <= max_length),
    CHECK (variant_of IS NULL OR variant_of <> item_id)
);

CREATE INDEX fish_species_spot_id_idx ON fish_species (spot_id);

-- 낚시꾼마다 하나. 보관함·수족관 단계를 담습니다.
CREATE TABLE fishers (
    user_id        BIGINT PRIMARY KEY REFERENCES users (id),
    storage_level  INT NOT NULL DEFAULT 0 CHECK (storage_level >= 0),
    aquarium_level INT NOT NULL DEFAULT 0 CHECK (aquarium_level >= 0),
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE fisher_spots (
    user_id     BIGINT NOT NULL REFERENCES fishers (user_id),
    spot_id     BIGINT NOT NULL REFERENCES fishing_spots (id),
    unlocked_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, spot_id)
);

-- 병 편지. 다른 사람이 건지면 found_by가 채워집니다.
CREATE TABLE bottles (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    thrower_id BIGINT NOT NULL REFERENCES users (id),
    message    TEXT NOT NULL CHECK (length(message) BETWEEN 1 AND 2000),
    thrown_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    found_by   BIGINT REFERENCES users (id),
    found_at   TIMESTAMPTZ,
    is_deleted BOOLEAN NOT NULL DEFAULT FALSE,
    CHECK ((found_by IS NULL) = (found_at IS NULL))
);

CREATE INDEX bottles_unfound_idx ON bottles (id) WHERE found_by IS NULL AND NOT is_deleted;

-- 낚시 대결. 수락하면 양쪽 판돈을 거래 내역(ref_id = id)으로 떼어 둡니다.
CREATE TABLE fishing_duels (
    id               UUID PRIMARY KEY,
    challenger_id    BIGINT NOT NULL REFERENCES users (id),
    opponent_id      BIGINT NOT NULL REFERENCES users (id),
    stake            BIGINT NOT NULL CHECK (stake >= 0),
    casts            INT NOT NULL CHECK (casts > 0),
    status           TEXT NOT NULL
        CHECK (status IN ('pending', 'active', 'settled', 'declined', 'expired')),
    challenger_score BIGINT NOT NULL DEFAULT 0,
    opponent_score   BIGINT NOT NULL DEFAULT 0,
    challenger_casts INT NOT NULL DEFAULT 0,
    opponent_casts   INT NOT NULL DEFAULT 0,
    winner_id        BIGINT REFERENCES users (id),
    created_at       TIMESTAMPTZ NOT NULL,
    accept_by        TIMESTAMPTZ NOT NULL,
    ends_at          TIMESTAMPTZ,
    settled_at       TIMESTAMPTZ,
    CHECK (challenger_id <> opponent_id)
);

CREATE INDEX fishing_duels_challenger_idx ON fishing_duels (challenger_id)
    WHERE status IN ('pending', 'active');
CREATE INDEX fishing_duels_opponent_idx ON fishing_duels (opponent_id)
    WHERE status IN ('pending', 'active');

-- 한 번 던진 낚싯대. 결과(어종·길이)와 입질 시각은 던질 때 서버가 정합니다.
CREATE TABLE fishing_casts (
    id          UUID PRIMARY KEY,
    user_id     BIGINT NOT NULL REFERENCES fishers (user_id),
    spot_id     BIGINT NOT NULL REFERENCES fishing_spots (id),
    species_id  BIGINT NOT NULL REFERENCES fish_species (item_id),
    length      INT NOT NULL CHECK (length > 0),
    value       BIGINT NOT NULL CHECK (value >= 0),
    rod_level   INT NOT NULL CHECK (rod_level >= 0),
    started_at  TIMESTAMPTZ NOT NULL,
    bite_at     TIMESTAMPTZ NOT NULL,
    shown_at    TIMESTAMPTZ,
    window_ms   BIGINT NOT NULL CHECK (window_ms > 0),
    expires_at  TIMESTAMPTZ NOT NULL,
    status      TEXT NOT NULL
        CHECK (status IN ('active', 'caught', 'missed', 'early', 'abandoned')),
    bottle_id   BIGINT REFERENCES bottles (id),
    bottle_gift BIGINT NOT NULL DEFAULT 0 CHECK (bottle_gift >= 0),
    duel_id     UUID REFERENCES fishing_duels (id),
    resolved_at TIMESTAMPTZ
);

-- 한 사람이 동시에 던질 수 있는 낚싯대는 하나입니다.
CREATE UNIQUE INDEX fishing_casts_one_active_idx ON fishing_casts (user_id) WHERE status = 'active';
CREATE INDEX fishing_casts_duel_idx ON fishing_casts (duel_id) WHERE status = 'active';

-- 도감. 최대 길이 랭킹과 첫 발견자도 여기서 구합니다.
CREATE TABLE fish_dex (
    user_id         BIGINT NOT NULL REFERENCES users (id),
    species_id      BIGINT NOT NULL REFERENCES fish_species (item_id),
    caught_count    BIGINT NOT NULL CHECK (caught_count > 0),
    max_length      INT NOT NULL CHECK (max_length > 0),
    max_length_at   TIMESTAMPTZ NOT NULL,
    first_caught_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (user_id, species_id)
);

CREATE INDEX fish_dex_ranking_idx ON fish_dex (species_id, max_length DESC, max_length_at);
CREATE INDEX fish_dex_first_idx ON fish_dex (species_id, first_caught_at);

-- 하루 단위 기록. day는 출석과 같은 기준 시간대의 날짜입니다.
CREATE TABLE fishing_daily (
    user_id             BIGINT NOT NULL REFERENCES users (id),
    day                 DATE NOT NULL,
    sold_raw            BIGINT NOT NULL DEFAULT 0 CHECK (sold_raw >= 0),
    todays_fish_claimed BOOLEAN NOT NULL DEFAULT FALSE,
    PRIMARY KEY (user_id, day)
);

-- 수족관에 넣은 물고기. 넣어 둔 동안 보관함에서는 빠집니다.
CREATE TABLE aquarium_fish (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id    BIGINT NOT NULL REFERENCES fishers (user_id),
    species_id BIGINT NOT NULL REFERENCES fish_species (item_id),
    length     INT NOT NULL CHECK (length > 0),
    placed_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX aquarium_fish_user_idx ON aquarium_fish (user_id);

-- 낚싯대. variant가 강화 단계이고 한 사람이 하나만 가집니다.
INSERT INTO items (key, name, description, max_stack)
VALUES ('fishing_rod', '낚싯대', '강화할수록 희귀한 물고기가 잘 잡히고 챔질 시간이 늘어납니다.', 1);

-- 코드의 기본값과 같습니다. azit-db 테스트가 둘이 같은지 확인합니다.
INSERT INTO platform_settings (key, value, description) VALUES
    ('fishing.grade_weights', '62825,30000,5000,2000,100,25', '등급별 가중치 (일반,고급,희귀,영웅,전설,신화)'),
    ('fishing.rod_rare_bonus_bps', '500', '낚싯대 레벨 1당 희귀 이상 가중치 증가율 (bps)'),
    ('fishing.variant_bps', '100', '변종이 있는 어종이 변종으로 바뀔 확률 (bps)'),
    ('fishing.length_exponent', '2', '길이 분포 기본 지수 (1~5, 클수록 큰 물고기가 드묾)'),
    ('fishing.wait_min_ms', '3000', '입질까지 최소 대기 시간 (밀리초)'),
    ('fishing.wait_max_ms', '10000', '입질까지 최대 대기 시간 (밀리초)'),
    ('fishing.window_ms', '2000', '입질 후 챔질할 수 있는 시간 (밀리초)'),
    ('fishing.window_ms_per_level', '100', '낚싯대 레벨 1당 늘어나는 챔질 시간 (밀리초)'),
    ('fishing.grace_ms', '5000', '화면 갱신 지연을 감안해 판을 더 살려 두는 시간 (밀리초)'),
    ('fishing.grade_values', '5,12,40,120,1500,5000', '등급별 평균 가치 (첫 발견 보너스 계산용)'),
    ('fishing.first_catch_multiplier', '5', '첫 발견 보너스 = 등급 평균 가치 × 이 값'),
    ('fishing.todays_fish_bonus', '100', '오늘의 물고기를 그날 처음 잡으면 주는 보너스'),
    ('fishing.sale_tier_limits', '400,800', '하루 판매액 체감 구간 경계 (오름차순)'),
    ('fishing.sale_tier_bps', '10000,5000,2000', '구간별 판매 배수 (bps, 경계 수 + 1개)'),
    ('fishing.enhance_base_cost', '200', '낚싯대 +0 강화 비용'),
    ('fishing.enhance_cost_growth_bps', '16000', '강화 단계마다 비용에 곱하는 배수 (bps)'),
    ('fishing.enhance_success_start_bps', '9000', '+0 강화 성공 확률 (bps)'),
    ('fishing.enhance_success_step_bps', '1000', '단계마다 줄어드는 성공 확률 (bps)'),
    ('fishing.enhance_success_min_bps', '3000', '최소 성공 확률 (bps)'),
    ('fishing.enhance_drop_from_level', '5', '이 단계부터 실패하면 1단계 내려감'),
    ('fishing.enhance_max_level', '30', '낚싯대 최대 강화 단계'),
    ('fishing.storage_capacities', '50,80,120,200', '보관함 단계별 용량'),
    ('fishing.storage_costs', '300,800,2000', '보관함 업그레이드 비용 (용량 수 - 1개)'),
    ('fishing.storage_names', '양동이,아이스박스,수조,대형 수조', '보관함 단계별 이름 (용량 수만큼)'),
    ('fishing.aquarium_base_slots', '3', '수족관 기본 칸 수'),
    ('fishing.aquarium_slot_costs', '500,1000,2000,4000,8000', '수족관 칸 확장 비용 (한 번에 한 칸)'),
    ('fishing.bottle_cost', '10', '병 편지를 던지는 비용'),
    ('fishing.bottle_max_chars', '300', '병 편지 최대 글자 수'),
    ('fishing.bottle_catch_bps', '300', '낚시할 때 병 편지를 함께 건질 확률 (bps)'),
    ('fishing.bottle_gift_bps', '1000', '건진 병에 보상이 들어 있을 확률 (bps)'),
    ('fishing.bottle_gift_amount', '50', '병에 들어 있는 보상 금액'),
    ('fishing.duel_casts', '3', '낚시 대결에서 각자 던지는 횟수'),
    ('fishing.duel_accept_seconds', '300', '대결 신청을 수락할 수 있는 시간 (초)'),
    ('fishing.duel_duration_seconds', '1800', '대결 제한 시간 (초)'),
    ('fishing.announce_min_grade', 'rare', '채널에 알릴 최소 등급');
