from datetime import date

import httpx

from azit_bot.api import AzitClient, CheckinOdds, CheckinResult
from azit_bot.currency import Currency
from azit_bot.ui import ACCENT_GOLD
from azit_bot.wallet import DISCORD_MAX_INT, Wallet


def make_wallet() -> Wallet:
    api = AzitClient("http://api", "k" * 32)
    return Wallet(api, Currency(api))


def checkin_result(reward: int, bonus: bool) -> CheckinResult:
    return CheckinResult(date=date(2026, 12, 11), reward=reward, bonus=bonus, balance=1_500)


def test_integer_options_fit_discord_limits() -> None:
    for command in Wallet.__cog_app_commands__:
        for param in command.parameters:
            for bound in (param.min_value, param.max_value):
                if isinstance(bound, int):
                    assert -DISCORD_MAX_INT <= bound <= DISCORD_MAX_INT, (command.name, param.name)


def test_checkin_message_without_bonus() -> None:
    card = make_wallet().format_checkin(checkin_result(80, bonus=False))
    assert card.title == "✅ 출석 완료"
    assert card.body == "**80톨**을 받았습니다."
    assert card.footer == "잔액 1,500톨"


def test_checkin_message_shows_reward_range() -> None:
    odds = CheckinOdds(reward_min=1000, reward_max=2000, reward_step=10, bonus=50000, bonus_bps=30)
    card = make_wallet().format_checkin(checkin_result(80, bonus=False), odds)
    assert card.footer == "잔액 1,500톨 · 보상 1,000톨~2,000톨 · 0.3% 확률로 50,000톨"


def test_checkin_message_celebrates_bonus() -> None:
    card = make_wallet().format_checkin(checkin_result(1_000, bonus=True))
    assert card.title.startswith("🎉 보너스 당첨!")
    assert card.accent == ACCENT_GOLD
    assert card.body is not None and "1,000톨" in card.body


async def test_checkin_parses_bonus_flag() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        body = {"date": "2026-12-11", "reward": 1000, "bonus": True, "balance": 1000}
        return httpx.Response(200, json=body)

    api = AzitClient("http://api", "k" * 32, transport=httpx.MockTransport(handler))
    result = await api.checkin(1, "interaction-1")
    assert result.bonus is True


async def test_ledger_without_count_uses_api_default() -> None:
    seen: list[httpx.Request] = []

    def handler(request: httpx.Request) -> httpx.Response:
        seen.append(request)
        return httpx.Response(200, json={"entries": [], "next_before": None})

    api = AzitClient("http://api", "k" * 32, transport=httpx.MockTransport(handler))
    await api.ledger(1)
    await api.ledger(1, 5)
    await api.ledger(1, before=42)
    assert "limit" not in seen[0].url.params
    assert seen[1].url.params["limit"] == "5"
    assert seen[2].url.params["before"] == "42"
    assert "limit" not in seen[2].url.params
