import json

import httpx
import pytest
from fakes import buttons, texts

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
    Species,
)
from azit_bot.fishing_text import (
    GRADE_ACCENTS,
    dex_card,
    duel_card,
    duel_progress,
    format_enhancement,
    format_length,
    letter_page,
    ranking_card,
    reel_page,
    species_label,
)
from azit_bot.ui import ACCENT_DANGER, ACCENT_MUTED
from azit_bot.units import format_bps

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


def test_reel_page_for_misses() -> None:
    early = Reel(outcome="too_early", fish=None, bottle=None, duel_id=None, balance=None)
    missed = Reel(outcome="missed", fish=None, bottle=None, duel_id=None, balance=None)

    early_page = reel_page(early, money)
    missed_page = reel_page(missed, money)

    assert "너무 일찍" in early_page.title
    assert "도망갔다" in missed_page.title
    assert early_page.accent == ACCENT_DANGER == missed_page.accent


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
        "announce": False,
    }
    fields.update(overrides)
    return CaughtFish.model_validate(fields)


def reel_text(reel: Reel, **kwargs: object) -> str:
    return texts(reel_page(reel, money, **kwargs).view())  # type: ignore[arg-type]


def caught_reel(fish: CaughtFish | None = None, **overrides: object) -> Reel:
    fields: dict[str, object] = {
        "outcome": "caught",
        "fish": fish or caught(),
        "bottle": None,
        "duel_id": None,
        "balance": None,
    }
    fields.update(overrides)
    return Reel(**fields)  # type: ignore[arg-type]


def test_reel_page_for_catch() -> None:
    page = reel_page(caught_reel(balance=300), money, round_text="3번째")
    text = texts(page.view())

    assert page.title == "🔵 잉어를 낚았다!"
    assert page.accent == GRADE_ACCENTS["rare"]
    assert page.body == (
        "**12.34m** · **50톨**\n-# 🔵 희귀 · 3번째\n"
        "> 강에 사는 물고기.\n> 잉어 왕이라는 소문이 있다."
    )
    assert "📖 처음 잡음 **+250톨**" in text
    assert "🏆 서버 신기록" in text
    assert "내 최고 기록" not in text
    assert "> 강에 사는 물고기.\n> 잉어 왕이라는 소문이 있다." in text
    assert "잔액 : **300톨** (+250톨)" in text
    assert "지금 팔면" not in text
    assert page.large


def test_reel_page_always_shows_description() -> None:
    plain = caught(first_catch=False, personal_record=False, server_record=False)

    assert "> 강에 사는 물고기." in reel_text(caught_reel(plain))


def test_reel_page_for_junk_hides_grade() -> None:
    junk = caught(species=species(name="장화", grade="epic", is_junk=True, description=""))

    page = reel_page(caught_reel(junk), money)

    assert page.title == "🥾 장화를 낚았다!"
    assert page.accent == ACCENT_MUTED
    assert page.body is not None and "영웅" not in page.body
    assert "-# 🥾 쓰레기" in page.body


def test_reel_page_for_thief_shows_stolen_rice() -> None:
    thief = species(name="성마이너스", grade="common", steals=True)
    reel = caught_reel(caught(species=thief, value=0, stolen=300), balance=700)

    page = reel_page(reel, money)
    text = texts(page.view())

    assert page.accent == ACCENT_DANGER
    assert "지갑을 물고 도망갔다! **-300톨**" in text
    assert "**12.34m** · 지갑을" in text
    assert "잔액 : **700톨** (-50톨)" in text

    broke = caught_reel(caught(species=thief, value=0, stolen=0))
    broke_text = reel_text(broke)
    assert "텅 비어" in broke_text
    assert "**12.34m** · 지갑이 텅" in broke_text
    assert "-0" not in broke_text


def test_reel_page_announces_bottle_without_letter() -> None:
    bottle = Bottle(id=1, thrower_id="42", message="안녕\n잘 지내?", truncated=False, gift=100)
    reel = caught_reel(bottle=bottle)

    text = reel_text(reel)

    assert "병 편지를 건졌어요! <@42>님이 띄운 편지예요" in text
    assert "잘 지내?" not in text
    assert "🎁 병 속 선물 **+100톨**" in text


def test_letter_page_shows_read_button_only_for_truncated_letters() -> None:
    short = Bottle(id=1, thrower_id="42", message="안녕", truncated=False, gift=0)
    view = letter_page(short, 7).view()
    assert ">>> 안녕" in texts(view) and "<@7>님이 건졌어요 · #1" in texts(view)
    assert buttons(view) == []

    long = Bottle(id=2, thrower_id="42", message="앞부분", truncated=True, gift=0)
    view = letter_page(long, 7).view()
    assert ">>> 앞부분…" in texts(view)
    assert [cid for _, cid, _ in buttons(view)] == ["az1:fish:readletter:-:2"]


@pytest.mark.parametrize(
    ("from_level", "to_level", "success", "expected"),
    [(4, 5, True, "강화 성공"), (6, 5, False, "+6 → +5"), (2, 2, False, "그대로")],
)
def test_format_enhancement(from_level: int, to_level: int, success: bool, expected: str) -> None:
    result = Enhancement(
        from_level=from_level,
        to_level=to_level,
        success=success,
        pity=False,
        fail_streak=0 if success else 3,
        pity_limit=10,
        cost=100,
        balance=0,
    )
    text = format_enhancement(result, money)
    assert expected in text
    assert "천장 도달" not in text
    assert ("실패 3/10" in text) is (not success)


def test_format_enhancement_shows_pity_line() -> None:
    result = Enhancement(
        from_level=3,
        to_level=4,
        success=True,
        pity=True,
        fail_streak=0,
        pity_limit=10,
        cost=100,
        balance=0,
    )
    assert format_enhancement(result, money).endswith("🎯 천장 도달")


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
        "2. 각자 [내 차례 던지기]로 **3번** 낚시합니다.\n"
        "3. 잡은 물고기 가치 합이 큰 사람이 판돈 **200톨**을 가져갑니다. 비기면 돌려받아요."
    )
    assert card.footer == "<t:1797033600:R>까지 수락할 수 있어요"


def test_duel_offer_without_stake_skips_money_lines() -> None:
    body = duel_card(duel(status="pending", stake=0), money).body or ""

    assert "판돈" not in body
    assert "1. 각자 [내 차례 던지기]로 **3번** 낚시합니다." in body


def test_active_duel_shows_deadline() -> None:
    card = duel_card(duel(), money)

    assert card.footer == ("판돈 100톨씩 · 각자 3번 · <t:1797035400:R> 마감 · 팔아도 점수는 그대로")


def test_duel_draw_returns_stakes() -> None:
    body = duel_card(duel(status="settled", opponent_score=1200), money).body or ""

    assert body.startswith("🤝 무승부입니다. 판돈은 돌려받았습니다.")


def test_duel_progress_is_from_my_side() -> None:
    assert duel_progress(duel(), 2, money) == (
        "⚔️ 대결 1/3번째 · 나 **800톨** vs <@1> **1,200톨** (2/3번)"
    )


def test_reel_page_appends_duel_line() -> None:
    missed = Reel(outcome="missed", fish=None, bottle=None, duel_id="d1", balance=None)

    text = reel_text(missed, duel_line="⚔️ 점수")

    assert "너무 늦게 들었어요." in text
    assert "-# ⚔️ 점수" in text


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

    assert card.title == "📖 도감 1/2"
    assert card.body is not None
    assert "🔵 **잉어** · 4마리\n-# └ 내 최고 1.23m · 서버 9마리" in card.body
    assert "🔴 **???**" in card.body and "비밀" not in card.body
    assert card.footer == "🔵 1/1 · 🔴 0/1"
