import httpx

from azit_bot.api import AzitClient
from azit_bot.currency import DEFAULT_UNIT, Currency

USER = 123456789012345678


class FakeClock:
    def __init__(self) -> None:
        self.now = 0.0

    def __call__(self) -> float:
        return self.now


def make_currency(
    responses: list[httpx.Response], clock: FakeClock
) -> tuple[Currency, list[httpx.Request]]:
    seen: list[httpx.Request] = []

    def handler(request: httpx.Request) -> httpx.Response:
        seen.append(request)
        return responses.pop(0)

    api = AzitClient("http://api", "k" * 32, transport=httpx.MockTransport(handler))
    return Currency(api, refresh_interval=60.0, clock=clock), seen


def ok(name: str, unit: str) -> httpx.Response:
    return httpx.Response(200, json={"name": name, "unit": unit})


async def test_uses_defaults_before_first_refresh() -> None:
    currency, _ = make_currency([], FakeClock())
    assert currency.format(1234) == f"1,234{DEFAULT_UNIT}"


async def test_refresh_reads_api_and_caches() -> None:
    clock = FakeClock()
    currency, seen = make_currency([ok("보리", "알"), ok("밀", "kg")], clock)

    await currency.refresh(USER)
    assert (currency.name, currency.format(5)) == ("보리", "5알")
    assert seen[0].url.path == "/v1/settings/currency"
    assert seen[0].headers["X-Azit-Act-As"] == str(USER)

    clock.now = 59.0
    await currency.refresh(USER)
    assert len(seen) == 1

    clock.now = 60.0
    await currency.refresh(USER)
    assert len(seen) == 2
    assert currency.unit == "kg"


async def test_failed_refresh_keeps_previous_value_and_retries() -> None:
    clock = FakeClock()
    error = httpx.Response(500, json={"error": {"code": "INTERNAL", "message": "x"}})
    currency, seen = make_currency([ok("보리", "알"), error, ok("밀", "kg")], clock)

    await currency.refresh(USER)
    clock.now = 100.0
    await currency.refresh(USER)
    assert currency.unit == "알"

    await currency.refresh(USER)
    assert currency.unit == "kg"
    assert len(seen) == 3
