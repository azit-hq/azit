from unittest.mock import AsyncMock

from fakes import deps, interaction, texts, user

from azit_bot.admin import Admin
from azit_bot.api import AdjustResult, ApiError


def admin_deps(**extra: object):
    result = AdjustResult(user_id="2", amount=500, balance=1_500)
    return deps(adjust=AsyncMock(return_value=result), **extra)


async def test_grant_sends_positive_amount_and_shows_balance() -> None:
    d = admin_deps()
    i = interaction(1, 77)
    await Admin(d).grant.callback(Admin(d), i, user(2), 500)  # type: ignore[arg-type]

    d.api.adjust.assert_awaited_once_with(1, "77", 2, 500)
    view = i.response.send_message.await_args.kwargs["view"]
    assert "관리자 지급 +500톨" in texts(view)
    assert "<@2>" in texts(view)
    assert "잔액 : **1,500톨** (+500톨)" in texts(view)


async def test_revoke_sends_negative_amount() -> None:
    d = admin_deps()
    i = interaction(1, 78)
    await Admin(d).revoke.callback(Admin(d), i, user(2), 200)  # type: ignore[arg-type]

    d.api.adjust.assert_awaited_once_with(1, "78", 2, -200)
    assert "관리자 회수 -200톨" in texts(i.response.send_message.await_args.kwargs["view"])


async def test_forbidden_is_shown_only_to_the_caller() -> None:
    d = deps(adjust=AsyncMock(side_effect=ApiError("FORBIDDEN", "관리자만 쓸 수 있는 기능입니다.")))
    i = interaction(1)
    await Admin(d).grant.callback(Admin(d), i, user(2), 5)  # type: ignore[arg-type]

    i.response.send_message.assert_awaited_once_with(
        "관리자만 쓸 수 있는 기능입니다.", ephemeral=True
    )
