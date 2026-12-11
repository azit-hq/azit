from datetime import date

import httpx
from pydantic import SecretStr

from azit_bot.api import AzitClient, CheckinResult
from azit_bot.config import Settings
from azit_bot.wallet import DISCORD_MAX_INT, Wallet


def make_wallet() -> Wallet:
    settings = Settings(
        _env_file=None,  # type: ignore[call-arg]
        discord_token=SecretStr("token"),
        azit_api_url="http://api",
        azit_service_key=SecretStr("k" * 32),
    )
    return Wallet(AzitClient("http://api", "k" * 32), settings)


def checkin_result(reward: int, bonus: bool) -> CheckinResult:
    return CheckinResult(date=date(2026, 12, 11), reward=reward, bonus=bonus, balance=1_500)


def test_integer_options_fit_discord_limits() -> None:
    for command in Wallet.__cog_app_commands__:
        for param in command.parameters:
            for bound in (param.min_value, param.max_value):
                if isinstance(bound, int):
                    assert -DISCORD_MAX_INT <= bound <= DISCORD_MAX_INT, (command.name, param.name)


def test_checkin_message_without_bonus() -> None:
    message = make_wallet().format_checkin(checkin_result(80, bonus=False))
    assert message == "출석했습니다! 80톨을 받았습니다. 잔액: 1,500톨"


def test_checkin_message_celebrates_bonus() -> None:
    message = make_wallet().format_checkin(checkin_result(1_000, bonus=True))
    assert message.startswith("🎉 보너스 당첨!")
    assert "1,000톨" in message


async def test_checkin_parses_bonus_flag() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        body = {"date": "2026-12-11", "reward": 1000, "bonus": True, "balance": 1000}
        return httpx.Response(200, json=body)

    api = AzitClient("http://api", "k" * 32, transport=httpx.MockTransport(handler))
    result = await api.checkin(1, "interaction-1")
    assert result.bonus is True
