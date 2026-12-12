from types import SimpleNamespace
from unittest.mock import AsyncMock

import httpx
import pytest

from azit_bot.api import ApiError, AzitClient, CheckinOdds, CoinflipOdds, GameOdds
from azit_bot.fishing_api import EnhanceInfo, FishingApi, FishingOdds, GradeOdds, SaleTierInfo
from azit_bot.help import SECTIONS, section_card
from azit_bot.help import odds as help_odds
from azit_bot.odds_text import checkin_odds_line, format_ppm, odds_card

KEY = "k" * 32
USER = 123456789012345678


def money(amount: int) -> str:
    return f"{amount:,}톨"


CHECKIN = CheckinOdds(reward_min=1000, reward_max=2000, reward_step=10, bonus=50000, bonus_bps=30)
GAME = GameOdds(
    checkin=CHECKIN,
    coinflip=CoinflipOdds(win_bonus_bps=5000, loss_divisor_min=1, loss_divisor_max=10),
)
FISHING = FishingOdds(
    spot_name="강",
    rod_level=1,
    rod_rare_bonus_bps=500,
    grades=[GradeOdds(grade="common", ppm=626_330), GradeOdds(grade="mythic", ppm=259)],
    variant_bps=100,
    bottle_catch_bps=300,
    next_enhance=EnhanceInfo(cost=2000, success_bps=8000, drops_on_failure=False),
    sale_tiers=[
        SaleTierInfo(up_to=6000, bps=10000),
        SaleTierInfo(up_to=12000, bps=5000),
        SaleTierInfo(up_to=None, bps=2000),
    ],
)


@pytest.mark.parametrize(
    ("ppm", "expected"),
    [(626_330, "62.63%"), (250, "0.025%"), (10_000, "1%"), (1, "0.0001%"), (0, "0%")],
)
def test_format_ppm(ppm: int, expected: str) -> None:
    assert format_ppm(ppm) == expected


def test_checkin_odds_line() -> None:
    assert checkin_odds_line(CHECKIN, money) == "보상 1,000톨~2,000톨 · 0.3% 확률로 50,000톨"
    no_bonus = CHECKIN.model_copy(update={"bonus_bps": 0})
    assert checkin_odds_line(no_bonus, money) == "보상 1,000톨~2,000톨"


def test_odds_card_shows_everything() -> None:
    body = odds_card(GAME, FISHING, money).body

    assert body is not None
    assert "1,000톨~2,000톨 (10톨 단위)" in body
    assert "0.3% 확률로 대신 **50,000톨**" in body
    assert "맞히면 배팅액 + 50%" in body
    assert "올인하면 10" in body
    assert "강 · 낚싯대 +1 기준" in body
    assert "🐉 신화 **0.0259%**" in body
    assert "성공 80% · 비용 2,000톨 · 실패하면 단계 그대로" in body
    assert "오늘 판 가치 6,000톨까지 100% · 12,000톨까지 50% · 그 뒤 20%" in body


def test_odds_card_without_data() -> None:
    assert odds_card(None, None, money).body == "지금은 확률 정보를 불러올 수 없습니다."


async def test_odds_requests() -> None:
    seen: list[httpx.Request] = []

    def handler(request: httpx.Request) -> httpx.Response:
        seen.append(request)
        if request.url.path == "/v1/settings/odds":
            return httpx.Response(200, json=GAME.model_dump())
        return httpx.Response(200, json=FISHING.model_dump())

    api = AzitClient("http://api", KEY, transport=httpx.MockTransport(handler))
    assert await api.odds(USER) == GAME
    assert await FishingApi(api).odds(USER, "sea") == FISHING
    assert await FishingApi(api).odds(USER) == FISHING

    assert seen[1].url.params["spot"] == "sea"
    assert "spot" not in seen[2].url.params


async def test_help_odds_skips_the_part_that_failed() -> None:
    api = SimpleNamespace(odds=AsyncMock(side_effect=ApiError("UNAVAILABLE", "x")))
    fishing = SimpleNamespace(odds=AsyncMock(return_value=FISHING))
    deps = SimpleNamespace(api=api, fishing=fishing, money=money)

    body = (await help_odds(deps, USER)).body  # type: ignore[arg-type]

    assert body is not None
    assert "출석" not in body
    assert "신화" in body


def test_help_sections_have_titles() -> None:
    for key in SECTIONS:
        if key == "odds":
            continue
        card = section_card(key)
        assert card.title.startswith(SECTIONS[key][1])
        assert card.body
