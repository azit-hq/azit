from datetime import datetime
from typing import Literal
from urllib.parse import quote

from pydantic import BaseModel

from azit_bot.api import AzitClient

type Grade = Literal["common", "uncommon", "rare", "epic", "legendary", "mythic"]
type SellTarget = dict[str, object]


class Species(BaseModel):
    """어종"""

    id: int
    name: str
    description: str
    grade: Grade
    spot: str
    min_length: int
    max_length: int
    is_variant: bool
    is_junk: bool
    steals: bool = False


class Cast(BaseModel):
    """던진 낚싯대"""

    cast_id: str
    spot_name: str
    rod_level: int
    rod_granted: bool
    wait_ms: int
    # 옛 API 응답에는 없어서 기본값(운영 기본 판정 시간)을 둡니다.
    window_ms: int = 5000
    bite_at: datetime
    duel_id: str | None


class Shown(BaseModel):
    """입질 표시 결과"""

    shown_at: datetime


class SaleTierInfo(BaseModel):
    """하루 판매 체감 구간"""

    up_to: int | None
    bps: int


class SalePart(BaseModel):
    """판매 가치 중 한 체감 구간에 들어간 몫"""

    raw: int
    bps: int


class SaleStatus(BaseModel):
    """오늘 판매 체감 상태"""

    sold_today: int
    # 다음에 파는 물고기가 받는 비율
    current_bps: int
    tiers: list[SaleTierInfo]
    resets_at: datetime


class CaughtFish(BaseModel):
    """낚아 올린 물고기"""

    species: Species
    length: int
    value: int
    first_catch: bool
    personal_record: bool
    server_record: bool
    first_catch_bonus: int
    todays_fish_bonus: int
    stolen: int = 0
    # 지금 이 한 마리만 팔면 받는 금액 (오늘 판매 체감 적용)
    sale_value: int
    sale_parts: list[SalePart]
    announce: bool


class Bottle(BaseModel):
    """함께 건진 병 편지"""

    id: int
    thrower_id: str
    message: str
    gift: int


class Reel(BaseModel):
    """챔질 결과"""

    outcome: Literal["too_early", "caught", "missed"]
    fish: CaughtFish | None
    bottle: Bottle | None
    duel_id: str | None
    balance: int | None
    sale: SaleStatus


class Stack(BaseModel):
    """보관함의 물고기 한 묶음"""

    species: Species
    length: int
    quantity: int
    value: int
    # 지금 한 마리만 팔면 받는 금액 (오늘 판매 체감 적용)
    sale_value: int


class EnhanceInfo(BaseModel):
    """다음 강화 정보"""

    cost: int
    success_bps: int
    drops_on_failure: bool


class Storage(BaseModel):
    """보관함과 낚싯대"""

    level: int
    name: str
    capacity: int
    held: int
    next_upgrade_cost: int | None
    rod_level: int | None
    next_enhance: EnhanceInfo | None
    sale: SaleStatus
    # 지금 전부 팔면 받는 금액
    sell_all_value: int
    sell_all_parts: list[SalePart]
    stacks: list[Stack]


class Sale(BaseModel):
    """판매 결과"""

    sold: int
    raw: int
    payout: int
    balance: int
    parts: list[SalePart]
    # 판매 뒤 상태
    sale: SaleStatus


class SaleGrade(BaseModel):
    """판매 계획의 등급 한 줄"""

    grade: Grade
    # 규칙에 들어 있는 등급인지
    included: bool
    count: int
    raw: int


class SalePlan(BaseModel):
    """기준을 보관함에 적용한 판매 계획"""

    grades: list[SaleGrade]
    # 어종별 제일 긴 1마리라서 남기는 수
    protected: int
    count: int
    raw: int
    payout: int
    parts: list[SalePart]
    sale: SaleStatus
    # 판매 요청에 그대로 넣는 표식
    token: str


class Upgrade(BaseModel):
    """업그레이드·구매 결과"""

    level: int
    cost: int
    balance: int


class Enhancement(BaseModel):
    """낚싯대 강화 결과"""

    from_level: int
    to_level: int
    success: bool
    cost: int
    balance: int


class AquariumFish(BaseModel):
    """수족관의 물고기"""

    id: int
    species: Species
    length: int
    placed_at: datetime


class Aquarium(BaseModel):
    """수족관"""

    level: int
    slots: int
    next_expand_cost: int | None
    fish: list[AquariumFish]


class AquariumSlot(BaseModel):
    """수족관 칸"""

    id: int


class Spot(BaseModel):
    """낚시터"""

    key: str
    name: str
    unlock_cost: int
    unlocked: bool


class Spots(BaseModel):
    """낚시터 목록"""

    spots: list[Spot]


class DexEntry(BaseModel):
    """도감 한 줄"""

    species: Species
    caught_count: int
    max_length: int | None
    first_caught_at: datetime | None
    server_count: int
    first_discoverer: str | None


class Dex(BaseModel):
    """도감"""

    discovered: int
    total: int
    entries: list[DexEntry]


class RankingEntry(BaseModel):
    """랭킹 한 줄"""

    user_id: str
    max_length: int
    caught_at: datetime


class Ranking(BaseModel):
    """어종별 최대 길이 랭킹"""

    species: Species
    entries: list[RankingEntry]


class RecordHolder(BaseModel):
    """기록 보유자 (길이는 0.1cm, 포획은 마리 수)"""

    user_id: str
    value: int


class SpeciesStats(BaseModel):
    """물고기 정보 카드에 쓰는 범위와 서버 기록"""

    species: Species
    min_value: int
    max_value: int
    server_count: int
    my_count: int
    first_discoverer: str | None
    most_caught: RecordHolder | None
    longest: RecordHolder | None
    shortest: RecordHolder | None


class BottleRecord(BaseModel):
    """내가 띄웠거나 건진 병 편지"""

    id: int
    thrower_id: str
    message: str
    thrown_at: datetime
    found_by: str | None
    found_at: datetime | None


class Bottles(BaseModel):
    """병 편지 목록"""

    bottles: list[BottleRecord]


class Today(BaseModel):
    """오늘의 물고기"""

    species: Species | None
    bonus: int
    caught: bool = False


class ThrownBottle(BaseModel):
    """던진 병 편지"""

    id: int
    cost: int
    balance: int


class Duel(BaseModel):
    """낚시 대결"""

    id: str
    challenger_id: str
    opponent_id: str
    stake: int
    casts: int
    status: Literal["pending", "active", "settled", "declined", "expired"]
    challenger_score: int
    opponent_score: int
    challenger_casts: int
    opponent_casts: int
    winner_id: str | None
    accept_by: datetime
    ends_at: datetime | None


class LatestDuel(BaseModel):
    """내 최근 대결"""

    duel: Duel | None


class GradeOdds(BaseModel):
    """등급 하나가 나올 확률"""

    grade: Grade
    # 1,000,000 = 100%
    ppm: int


class FishingOdds(BaseModel):
    """낚시터와 내 낚싯대에 맞춘 확률 안내"""

    spot_name: str
    rod_level: int
    rod_rare_bonus_bps: int
    grades: list[GradeOdds]
    variant_bps: int
    bottle_catch_bps: int
    next_enhance: EnhanceInfo | None
    sale_tiers: list[SaleTierInfo]


class FishingApi:
    """낚시 API 클라이언트"""

    def __init__(self, api: AzitClient) -> None:
        self.api = api

    async def cast(self, user_id: int, key: str, spot: str | None = None) -> Cast:
        body: dict[str, object] = {} if spot is None else {"spot": spot}
        return await self.api.request(
            Cast, "POST", "/v1/fishing/casts", user_id, idempotency_key=key, json=body
        )

    async def shown(self, user_id: int, cast_id: str) -> Shown:
        return await self.api.request(Shown, "POST", f"/v1/fishing/casts/{cast_id}/shown", user_id)

    async def reel(self, user_id: int, key: str, cast_id: str) -> Reel:
        return await self.api.request(
            Reel, "POST", f"/v1/fishing/casts/{cast_id}/reel", user_id, idempotency_key=key
        )

    async def storage(self, user_id: int) -> Storage:
        return await self.api.request(Storage, "GET", "/v1/fishing/storage", user_id)

    async def sell(self, user_id: int, key: str, target: SellTarget) -> Sale:
        return await self.api.request(
            Sale, "POST", "/v1/fishing/sell", user_id, idempotency_key=key, json=target
        )

    async def plan_sale(
        self, user_id: int, grades: list[str], max_value: int | None, keep_best: bool
    ) -> SalePlan:
        rule = {"grades": grades, "max_value": max_value, "keep_best": keep_best}
        return await self.api.request(SalePlan, "POST", "/v1/fishing/sell/plan", user_id, json=rule)

    async def sell_by_rule(
        self,
        user_id: int,
        key: str,
        grades: list[str],
        max_value: int | None,
        keep_best: bool,
        token: str,
    ) -> Sale:
        rule = {"grades": grades, "max_value": max_value, "keep_best": keep_best}
        return await self.sell(user_id, key, {"kind": "rule", "rule": rule, "token": token})

    async def upgrade_storage(self, user_id: int, key: str) -> Upgrade:
        return await self.api.request(
            Upgrade, "POST", "/v1/fishing/storage/upgrade", user_id, idempotency_key=key
        )

    async def enhance_rod(self, user_id: int, key: str) -> Enhancement:
        return await self.api.request(
            Enhancement, "POST", "/v1/fishing/rod/enhance", user_id, idempotency_key=key
        )

    async def aquarium(self, user_id: int) -> Aquarium:
        return await self.api.request(Aquarium, "GET", "/v1/fishing/aquarium", user_id)

    async def expand_aquarium(self, user_id: int, key: str) -> Upgrade:
        return await self.api.request(
            Upgrade, "POST", "/v1/fishing/aquarium/expand", user_id, idempotency_key=key
        )

    async def put_in_aquarium(
        self, user_id: int, key: str, species_id: int, length: int
    ) -> AquariumSlot:
        return await self.api.request(
            AquariumSlot,
            "POST",
            "/v1/fishing/aquarium",
            user_id,
            idempotency_key=key,
            json={"species_id": species_id, "length": length},
        )

    async def take_from_aquarium(self, user_id: int, key: str, slot_id: int) -> AquariumSlot:
        return await self.api.request(
            AquariumSlot,
            "POST",
            f"/v1/fishing/aquarium/{slot_id}/take",
            user_id,
            idempotency_key=key,
        )

    async def spots(self, user_id: int) -> Spots:
        return await self.api.request(Spots, "GET", "/v1/fishing/spots", user_id)

    async def unlock_spot(self, user_id: int, key: str, spot: str) -> Upgrade:
        return await self.api.request(
            Upgrade,
            "POST",
            f"/v1/fishing/spots/{quote(spot, safe='')}/unlock",
            user_id,
            idempotency_key=key,
        )

    async def dex(self, user_id: int) -> Dex:
        return await self.api.request(Dex, "GET", "/v1/fishing/dex", user_id)

    async def ranking(self, user_id: int, species_id: int, limit: int = 10) -> Ranking:
        return await self.api.request(
            Ranking,
            "GET",
            f"/v1/fishing/species/{species_id}/ranking",
            user_id,
            params={"limit": limit},
        )

    async def species(self, user_id: int, species_id: int) -> SpeciesStats:
        return await self.api.request(
            SpeciesStats, "GET", f"/v1/fishing/species/{species_id}", user_id
        )

    async def bottles(self, user_id: int, limit: int = 20) -> Bottles:
        return await self.api.request(
            Bottles, "GET", "/v1/fishing/bottles", user_id, params={"limit": limit}
        )

    async def odds(self, user_id: int, spot: str | None = None) -> FishingOdds:
        params = None if spot is None else {"spot": spot}
        return await self.api.request(
            FishingOdds, "GET", "/v1/fishing/odds", user_id, params=params
        )

    async def today(self, user_id: int) -> Today:
        return await self.api.request(Today, "GET", "/v1/fishing/today", user_id)

    async def throw_bottle(self, user_id: int, key: str, message: str) -> ThrownBottle:
        return await self.api.request(
            ThrownBottle,
            "POST",
            "/v1/fishing/bottles",
            user_id,
            idempotency_key=key,
            json={"message": message},
        )

    async def delete_bottle(self, user_id: int, bottle_id: int) -> None:
        await self.api.request_no_content("DELETE", f"/v1/fishing/bottles/{bottle_id}", user_id)

    async def challenge(self, user_id: int, key: str, opponent_id: int, stake: int) -> Duel:
        return await self.api.request(
            Duel,
            "POST",
            "/v1/fishing/duels",
            user_id,
            idempotency_key=key,
            json={"opponent_id": str(opponent_id), "stake": stake},
        )

    async def accept_duel(self, user_id: int, key: str, duel_id: str) -> Duel:
        return await self.api.request(
            Duel, "POST", f"/v1/fishing/duels/{duel_id}/accept", user_id, idempotency_key=key
        )

    async def decline_duel(self, user_id: int, duel_id: str) -> Duel:
        return await self.api.request(Duel, "POST", f"/v1/fishing/duels/{duel_id}/decline", user_id)

    async def latest_duel(self, user_id: int) -> LatestDuel:
        return await self.api.request(LatestDuel, "GET", "/v1/fishing/duels/latest", user_id)
