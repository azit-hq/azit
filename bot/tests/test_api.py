import json

import httpx
import pytest

from azit_bot.api import UNAVAILABLE_MESSAGE, ApiError, AzitClient

KEY = "k" * 32
USER = 123456789012345678


def client(handler) -> AzitClient:
    return AzitClient("http://api", KEY, transport=httpx.MockTransport(handler))


async def test_transfer_sends_auth_act_as_and_idempotency_key() -> None:
    seen: list[httpx.Request] = []

    def handler(request: httpx.Request) -> httpx.Response:
        seen.append(request)
        return httpx.Response(200, json={"ref_id": "x", "amount": 30, "balance": 70})

    result = await client(handler).transfer(USER, "interaction-1", 42, 30, to_is_bot=False)

    request = seen[0]
    assert request.headers["Authorization"] == f"Bearer {KEY}"
    assert request.headers["X-Azit-Act-As"] == str(USER)
    assert request.headers["Idempotency-Key"] == "interaction-1"
    assert json.loads(request.content) == {"to_user_id": "42", "amount": 30, "to_is_bot": False}
    assert result.balance == 70


async def test_api_error_message_is_passed_through() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        body = {"error": {"code": "INSUFFICIENT_FUNDS", "message": "잔액이 부족합니다."}}
        return httpx.Response(422, json=body)

    with pytest.raises(ApiError) as err:
        await client(handler).transfer(USER, "interaction-1", 42, 30, to_is_bot=False)
    assert err.value.code == "INSUFFICIENT_FUNDS"
    assert err.value.message == "잔액이 부족합니다."


async def test_connection_failure_becomes_friendly_error() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        raise httpx.ConnectError("refused", request=request)

    with pytest.raises(ApiError) as err:
        await client(handler).wallet(USER)
    assert err.value.message == UNAVAILABLE_MESSAGE


async def test_adjust_sends_signed_amount_as_admin() -> None:
    seen: list[httpx.Request] = []

    def handler(request: httpx.Request) -> httpx.Response:
        seen.append(request)
        return httpx.Response(200, json={"user_id": "42", "amount": -30, "balance": 70})

    result = await client(handler).adjust(USER, "interaction-1", 42, -30)

    request = seen[0]
    assert request.url.path == "/v1/admin/wallet/adjust"
    assert request.headers["X-Azit-Act-As"] == str(USER)
    assert json.loads(request.content) == {"user_id": "42", "amount": -30}
    assert result.balance == 70
