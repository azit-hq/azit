import json

import httpx
import pytest

from azit_bot.api import ApiError, AzitClient
from azit_bot.fishing_api import CaughtFish, Enhancement, FishingApi, Reel, Sale, Species
from azit_bot.fishing_text import (
    format_bps,
    format_enhancement,
    format_length,
    format_reel,
    format_sale,
    parse_stack_value,
    species_label,
)

KEY = "k" * 32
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
    ("length", "expected"), [(123, "12.3cm"), (5, "0.5cm"), (12000, "1,200.0cm")]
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


def test_format_reel_for_misses() -> None:
    early = Reel(outcome="too_early", fish=None, bottle=None, duel_id=None, balance=None)
    missed = Reel(outcome="missed", fish=None, bottle=None, duel_id=None, balance=None)
    assert "너무 일찍" in format_reel(early, money)
    assert "놓쳤습니다" in format_reel(missed, money)


def test_format_reel_for_catch() -> None:
    fish = CaughtFish(
        species=species(),
        length=123,
        value=50,
        first_catch=True,
        personal_record=True,
        server_record=True,
        first_catch_bonus=250,
        todays_fish_bonus=0,
        announce=False,
    )
    reel = Reel(outcome="caught", fish=fish, bottle=None, duel_id=None, balance=300)

    text = format_reel(reel, money)

    assert "**잉어 [희귀]** 12.3cm" in text
    assert "보너스 250톨" in text
    assert "서버 최고 기록" in text
    assert "내 최고 기록" not in text
    assert "잔액: 300톨" in text


def test_format_sale_mentions_discount() -> None:
    sale = Sale(sold=3, raw=1000, payout=800, balance=800, sold_today=1000)
    assert "1,000톨 → 800톨" in format_sale(sale, money)
    full = Sale(sold=1, raw=10, payout=10, balance=10, sold_today=10)
    assert "→" not in format_sale(full, money)


@pytest.mark.parametrize(
    ("from_level", "to_level", "success", "expected"),
    [(4, 5, True, "강화 성공"), (6, 5, False, "+6 → +5"), (2, 2, False, "그대로")],
)
def test_format_enhancement(from_level: int, to_level: int, success: bool, expected: str) -> None:
    result = Enhancement(
        from_level=from_level, to_level=to_level, success=success, cost=100, balance=0
    )
    assert expected in format_enhancement(result, money)
