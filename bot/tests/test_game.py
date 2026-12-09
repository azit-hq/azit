import json

import httpx
import pytest

from azit_bot.api import AzitClient
from azit_bot.game import parse_bet

USER = 123456789012345678


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("1000", {"kind": "exact", "amount": 1000}),
        ("1,000", {"kind": "exact", "amount": 1000}),
        ("30%", {"kind": "percent", "percent": 30}),
        (" 100 % ", {"kind": "percent", "percent": 100}),
        ("올인", {"kind": "all"}),
        ("ALL", {"kind": "all"}),
        ("0", None),
        ("0%", None),
        ("101%", None),
        ("-5", None),
        ("1.5", None),
        ("99999999999999999999", None),
        ("abc", None),
    ],
)
def test_parse_bet(text: str, expected: dict[str, object] | None) -> None:
    assert parse_bet(text) == expected


async def test_coinflip_sends_choice_and_bet() -> None:
    seen: list[httpx.Request] = []

    def handler(request: httpx.Request) -> httpx.Response:
        seen.append(request)
        body = {
            "round_id": "00000000-0000-0000-0000-000000000000",
            "choice": "heads",
            "outcome": "tails",
            "won": False,
            "bet": 100,
            "net": -25,
            "loss_divisor": 4,
            "balance": 75,
        }
        return httpx.Response(200, json=body)

    api = AzitClient("http://api", "k" * 32, transport=httpx.MockTransport(handler))
    result = await api.coinflip(USER, "interaction-1", "heads", {"kind": "all"})

    request = seen[0]
    assert request.url.path == "/v1/games/coinflip"
    assert request.headers["Idempotency-Key"] == "interaction-1"
    assert json.loads(request.content) == {"choice": "heads", "bet": {"kind": "all"}}
    assert result.loss_divisor == 4
