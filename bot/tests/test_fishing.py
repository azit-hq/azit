import json

import httpx
import pytest
from sale_status import full, sale_status

from azit_bot.api import ApiError, AzitClient
from azit_bot.fishing_api import (
    Bottle,
    CaughtFish,
    Dex,
    DexEntry,
    Duel,
    Enhancement,
    FishingApi,
    Ranking,
    RankingEntry,
    Reel,
    Sale,
    SalePart,
    Species,
)
from azit_bot.fishing_text import (
    GRADE_ACCENTS,
    angler_header,
    dex_card,
    duel_card,
    duel_progress,
    format_bps,
    format_enhancement,
    format_length,
    format_sale,
    is_notable,
    parse_stack_value,
    ranking_card,
    reel_card,
    species_label,
)
from azit_bot.ui import ACCENT_DANGER, ACCENT_MUTED

KEY = "k" * 32
HEADER = "🎣 <@1>님의 낚시 · 강"
USER = 123456789012345678


def money(amount: int) -> str:
    return f"{amount:,}톨"


def species(**overrides: object) -> Species:
    fields: dict[str, object] = {
        "id": 7,
        "name": "잉어",
        "description": "",
        "grade": "rare",
        "spot": "river",
        "min_length": 100,
        "max_length": 500,
        "is_variant": False,
        "is_junk": False,
    }
    fields.update(overrides)
    return Species.model_validate(fields)


def fishing_api(handler: object) -> tuple[FishingApi, list[httpx.Request]]:
    seen: list[httpx.Request] = []

    def record(request: httpx.Request) -> httpx.Response:
        seen.append(request)
        return handler(request)  # type: ignore[operator]

    api = AzitClient("http://api", KEY, transport=httpx.MockTransport(record))
    return FishingApi(api), seen


async def test_cast_sends_spot_and_idempotency_key() -> None:
    body = {
        "cast_id": "c1",
        "spot_name": "강",
        "rod_level": 0,
        "rod_granted": True,
        "wait_ms": 1500,
        "bite_at": "2026-12-11T00:00:00Z",
        "duel_id": None,
    }
    fishing, seen = fishing_api(lambda _: httpx.Response(200, json=body))

    cast = await fishing.cast(USER, "interaction-1", "river")

    assert seen[0].url.path == "/v1/fishing/casts"
    assert seen[0].headers["Idempotency-Key"] == "interaction-1"
    assert json.loads(seen[0].content) == {"spot": "river"}
    assert cast.rod_granted


async def test_unlock_spot_escapes_key() -> None:
    body = {"level": 1, "cost": 10, "balance": 0}
    fishing, seen = fishing_api(lambda _: httpx.Response(200, json=body))

    await fishing.unlock_spot(USER, "k1", "a/b")

    assert seen[0].url.raw_path == b"/v1/fishing/spots/a%2Fb/unlock"


async def test_delete_bottle_accepts_empty_response() -> None:
    fishing, seen = fishing_api(lambda _: httpx.Response(204))

    await fishing.delete_bottle(USER, 3)

    assert seen[0].method == "DELETE"
    assert seen[0].url.path == "/v1/fishing/bottles/3"


async def test_error_message_is_passed_through() -> None:
    body = {"error": {"code": "STORAGE_FULL", "message": "보관함이 가득 찼습니다."}}
    fishing, _ = fishing_api(lambda _: httpx.Response(422, json=body))

    with pytest.raises(ApiError) as err:
        await fishing.cast(USER, "k")

    assert err.value.code == "STORAGE_FULL"


@pytest.mark.parametrize(
    ("length", "expected"),
    [
        (123, "12.3cm"),
        (5, "0.5cm"),
        (999, "99.9cm"),
        (1000, "1m"),
        (1234, "1.23m"),
        (1200, "1.2m"),
        (999_999, "999.99m"),
        (1_000_000, "1km"),
        (12_345_678, "12.34km"),
    ],
)
def test_format_length(length: int, expected: str) -> None:
    assert format_length(length) == expected


@pytest.mark.parametrize(("bps", "expected"), [(10000, "100%"), (2550, "25.5%"), (5, "0.05%")])
def test_format_bps(bps: int, expected: str) -> None:
    assert format_bps(bps) == expected


def test_species_label() -> None:
    assert species_label(species()) == "잉어 [희귀]"
    assert species_label(species(is_variant=True)) == "잉어 ✨ [희귀]"
    assert species_label(species(name="장화", is_junk=True)) == "장화"


@pytest.mark.parametrize(
    ("text", "expected"), [("7:123", (7, 123)), (" 7:5 ", (7, 5)), ("7", None), ("a:1", None)]
)
def test_parse_stack_value(text: str, expected: tuple[int, int] | None) -> None:
    assert parse_stack_value(text) == expected


def test_angler_header_mentions_owner_and_spot() -> None:
    assert angler_header(1, "강") == "🎣 <@1>님의 낚시 · 강"
    assert angler_header(1, "강", 2) == "🎣 <@1>님의 낚시 · 강 · 낚싯대 +2"


def test_reel_card_for_misses() -> None:
    early = Reel(
        sale=sale_status(), outcome="too_early", fish=None, bottle=None, duel_id=None, balance=None
    )
    missed = Reel(
        sale=sale_status(), outcome="missed", fish=None, bottle=None, duel_id=None, balance=None
    )

    early_card = reel_card(early, money, HEADER)
    missed_card = reel_card(missed, money, HEADER)

    assert "너무 일찍" in early_card.title
    assert "놓쳤습니다" in missed_card.title
    assert early_card.accent == ACCENT_DANGER == missed_card.accent


def caught(**overrides: object) -> CaughtFish:
    fields: dict[str, object] = {
        "species": species(description="강에 사는 물고기.\n잉어 왕이라는 소문이 있다."),
        "length": 12345,
        "value": 50,
        "first_catch": True,
        "personal_record": True,
        "server_record": True,
        "first_catch_bonus": 250,
        "todays_fish_bonus": 0,
        "sale_value": 50,
        "sale_parts": [{"raw": 50, "bps": 10_000}],
        "announce": False,
    }
    fields.update(overrides)
    return CaughtFish.model_validate(fields)


def test_reel_card_for_catch() -> None:
    reel = Reel(
        sale=sale_status(), outcome="caught", fish=caught(), bottle=None, duel_id=None, balance=300
    )

    card = reel_card(reel, money, HEADER)

    assert card.title == "🐠 잉어"
    assert card.accent == GRADE_ACCENTS["rare"]
    assert card.body is not None
    assert "> 강에 사는 물고기.\n> 잉어 왕이라는 소문이 있다." in card.body
    assert "**길이** 12.34m" in card.body
    assert "**등급** 희귀" in card.body
    assert "보너스 **250톨**" in card.body
    assert "서버 최고 기록" in card.body
    assert "내 최고 기록" not in card.body
    assert card.footer == "잔액 300톨"
    assert card.header == HEADER
    assert "지금 팔면 50톨" in card.body
    assert "넘게 팔아서" not in card.body
    assert not card.large


def test_reel_card_warns_when_sale_is_diminished() -> None:
    reel = Reel(
        sale=sale_status(7000, 5_000),
        outcome="caught",
        fish=caught(value=1000, sale_value=500, sale_parts=[{"raw": 1000, "bps": 5_000}]),
        bottle=None,
        duel_id=None,
        balance=None,
    )

    body = reel_card(reel, money, HEADER).body

    assert body is not None
    assert "**가치** 1,000톨" in body
    assert "지금 팔면 500톨" in body
    assert "오늘 6,000톨 넘게 팔아서 50%만 받아요" in body
    assert "<t:" in body


def test_reel_card_is_large_for_high_grades_and_announcements() -> None:
    legendary = caught(species=species(grade="legendary"))
    announced = caught(announce=True)

    for fish in (legendary, announced):
        reel = Reel(
            sale=sale_status(), outcome="caught", fish=fish, bottle=None, duel_id=None, balance=None
        )
        assert reel_card(reel, money, HEADER).large


def test_reel_card_for_junk_hides_grade() -> None:
    junk = caught(species=species(name="장화", grade="epic", is_junk=True, description=""))
    reel = Reel(
        sale=sale_status(), outcome="caught", fish=junk, bottle=None, duel_id=None, balance=None
    )

    card = reel_card(reel, money, HEADER)

    assert card.title == "🥾 장화"
    assert card.accent == ACCENT_MUTED
    assert card.body is not None and "등급" not in card.body and ">" not in card.body
    assert not card.large


def test_reel_card_for_thief_shows_stolen_rice() -> None:
    thief = species(name="성마이너스", grade="common", steals=True)
    reel = Reel(
        sale=sale_status(),
        outcome="caught",
        fish=caught(species=thief, value=0, stolen=300),
        bottle=None,
        duel_id=None,
        balance=700,
    )

    card = reel_card(reel, money, HEADER)

    assert card.accent == ACCENT_DANGER
    assert card.body is not None
    assert "지갑을 물고 도망갔습니다! **-300톨**" in card.body
    assert "**가치**" not in card.body
    assert "지금 팔면" not in card.body
    assert card.footer == "잔액 700톨"

    broke = Reel(
        sale=sale_status(),
        outcome="caught",
        fish=caught(species=thief, value=0, stolen=0),
        bottle=None,
        duel_id=None,
        balance=None,
    )
    body = reel_card(broke, money, HEADER).body
    assert body is not None and "텅 비어" in body


def test_reel_card_quotes_bottle_letter() -> None:
    bottle = Bottle(id=1, thrower_id="42", message="안녕\n잘 지내?", gift=100)
    reel = Reel(
        sale=sale_status(),
        outcome="caught",
        fish=caught(),
        bottle=bottle,
        duel_id=None,
        balance=None,
    )

    card = reel_card(reel, money, HEADER)

    assert card.body is not None
    assert "<@42>님이 띄운 병 편지" in card.body
    assert "> 안녕\n> 잘 지내?" in card.body
    assert "**100톨**" in card.body


def test_format_sale_leads_with_payout_and_explains_tiers() -> None:
    parts = [SalePart(raw=500, bps=10_000), SalePart(raw=500, bps=5_000)]
    sale = Sale(
        sold=3, raw=1000, payout=750, balance=800, parts=parts, sale=sale_status(6500, 5_000)
    )

    text = format_sale(sale, money)

    assert text.startswith("💰 물고기 3마리를 **750톨**에 팔았습니다.")
    assert "가치 1,000톨 · 판매 구간에 걸쳐 나눠 계산해요 (가치 500톨 100% + 500톨 50%)" in text
    assert "다음 판매부터 50%만 받아요" in text
    assert "→" not in text

    plain = Sale(sold=1, raw=10, payout=10, balance=10, parts=full(10), sale=sale_status(10))
    assert format_sale(plain, money) == "💰 물고기 1마리를 **10톨**에 팔았습니다. (잔액: 10톨)"


@pytest.mark.parametrize(
    ("from_level", "to_level", "success", "expected"),
    [(4, 5, True, "강화 성공"), (6, 5, False, "+6 → +5"), (2, 2, False, "그대로")],
)
def test_format_enhancement(from_level: int, to_level: int, success: bool, expected: str) -> None:
    result = Enhancement(
        from_level=from_level, to_level=to_level, success=success, cost=100, balance=0
    )
    assert expected in format_enhancement(result, money)


def test_ranking_card_gives_medals_to_top_three() -> None:
    entries = [
        RankingEntry(user_id=str(i), max_length=1000 - i, caught_at="2026-12-12T00:00:00Z")
        for i in range(4)
    ]

    card = ranking_card(Ranking(species=species(), entries=entries))

    assert card.body is not None
    lines = card.body.splitlines()
    assert [line.split()[0] for line in lines] == ["🥇", "🥈", "🥉", "`4.`"]
    assert "**1m**" in lines[0]


def test_ranking_card_when_empty() -> None:
    card = ranking_card(Ranking(species=species(), entries=[]))
    assert card.body == "아직 잡은 사람이 없습니다."


def test_duel_card_crowns_the_winner() -> None:
    duel = Duel(
        id="d1",
        challenger_id="1",
        opponent_id="2",
        stake=100,
        casts=3,
        status="settled",
        challenger_score=50,
        opponent_score=80,
        challenger_casts=3,
        opponent_casts=3,
        winner_id="2",
        accept_by="2026-12-12T00:00:00Z",
        ends_at=None,
    )

    card = duel_card(duel, money)

    assert card.body is not None
    assert "👑 <@2>" in card.body and "▫️ <@1>" in card.body
    assert card.footer == "판돈 100톨씩 · 각자 3번"
    assert "👑 <@2>님 승리! 판돈 **200톨**을 가져갑니다." in card.body
    assert card.large


def duel(**overrides: object) -> Duel:
    fields: dict[str, object] = {
        "id": "d1",
        "challenger_id": "1",
        "opponent_id": "2",
        "stake": 100,
        "casts": 3,
        "status": "active",
        "challenger_score": 1200,
        "opponent_score": 800,
        "challenger_casts": 2,
        "opponent_casts": 1,
        "winner_id": None,
        "accept_by": "2026-12-12T00:00:00Z",
        "ends_at": "2026-12-12T00:30:00Z",
    }
    fields.update(overrides)
    return Duel.model_validate(fields)


def test_duel_offer_explains_the_rules() -> None:
    card = duel_card(duel(status="pending", ends_at=None), money)

    assert card.title == "⚔️ 낚시 대결 · 신청"
    assert card.body == (
        "<@1> → <@2>\n"
        "1. 수락하면 둘 다 판돈 **100톨**을 맡깁니다.\n"
        "2. 각자 `/낚시 시작`으로 **3번** 낚시합니다.\n"
        "3. 잡은 물고기 가치 합이 큰 사람이 판돈 **200톨**을 가져갑니다. 비기면 돌려받아요."
    )
    assert card.footer == "<t:1797033600:R>까지 수락할 수 있어요"


def test_duel_offer_without_stake_skips_money_lines() -> None:
    body = duel_card(duel(status="pending", stake=0), money).body or ""

    assert "판돈" not in body
    assert "1. 각자 `/낚시 시작`으로 **3번** 낚시합니다." in body


def test_active_duel_shows_deadline() -> None:
    card = duel_card(duel(), money)

    assert card.footer == (
        "판돈 100톨씩 · 각자 `/낚시 시작`으로 3번 · <t:1797035400:R> 마감 · 팔아도 점수는 그대로"
    )


def test_duel_draw_returns_stakes() -> None:
    body = duel_card(duel(status="settled", opponent_score=1200), money).body or ""

    assert body.startswith("🤝 무승부입니다. 판돈은 돌려받았습니다.")


def test_duel_progress_is_from_my_side() -> None:
    assert duel_progress(duel(), 2, money) == (
        "⚔️ 대결 1/3번째 · 나 **800톨** vs <@1> **1,200톨** (2/3번)"
    )


def test_reel_card_appends_duel_line() -> None:
    missed = Reel(
        sale=sale_status(), outcome="missed", fish=None, bottle=None, duel_id="d1", balance=None
    )

    card = reel_card(missed, money, HEADER, duel_line="⚔️ 점수")

    assert card.body == "입질이 오면 바로 챔질해 보세요.\n\n⚔️ 점수"


def test_dex_card_hides_undiscovered_species() -> None:
    dex = Dex(
        discovered=1,
        total=2,
        entries=[
            DexEntry(
                species=species(),
                caught_count=4,
                max_length=1234,
                first_caught_at=None,
                server_count=9,
                first_discoverer="42",
            ),
            DexEntry(
                species=species(id=8, name="비밀", grade="mythic"),
                caught_count=0,
                max_length=None,
                first_caught_at=None,
                server_count=0,
                first_discoverer=None,
            ),
        ],
    )

    card = dex_card(dex, "시우")

    assert card.title == "📖 시우님의 도감 · 1/2"
    assert card.body is not None
    assert "최고 1.23m" in card.body and "최초 발견 <@42>" in card.body
    assert "❔ ??? [신화]" in card.body and "비밀" not in card.body


def test_is_notable_keeps_records_and_high_grades() -> None:
    def reel(**overrides: object) -> Reel:
        return Reel(
            sale=sale_status(),
            outcome="caught",
            fish=caught(
                **{
                    "first_catch": False,
                    "personal_record": False,
                    "server_record": False,
                    **overrides,
                }
            ),
            bottle=None,
            duel_id=None,
            balance=None,
        )

    assert not is_notable(reel())
    assert not is_notable(reel(personal_record=True))
    assert is_notable(reel(server_record=True))
    assert is_notable(reel(first_catch=True))
    assert is_notable(reel(species=species(grade="epic")))
