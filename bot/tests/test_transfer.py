from types import SimpleNamespace
from unittest.mock import AsyncMock

import discord
import pytest

from azit_bot.api import TransferResult, Wallet
from azit_bot.transfer import (
    SELF_TRANSFER_MESSAGE,
    TransferConfirmView,
    TransferModal,
    ask_transfer,
    parse_amount,
)

SENDER = SimpleNamespace(id=1, mention="<@1>", display_name="시우", bot=False)
RECIPIENT = SimpleNamespace(id=2, mention="<@2>", display_name="민수", bot=False)


def cog(**api: object) -> SimpleNamespace:
    return SimpleNamespace(
        api=SimpleNamespace(**api),
        currency=SimpleNamespace(refresh=AsyncMock()),
        format_amount=lambda amount: f"{amount:,}톨",
    )


def interaction(user: SimpleNamespace = SENDER) -> SimpleNamespace:
    return SimpleNamespace(
        id=9,
        user=user,
        response=SimpleNamespace(send_message=AsyncMock(), edit_message=AsyncMock()),
        followup=SimpleNamespace(send=AsyncMock()),
    )


def texts(view: discord.ui.LayoutView) -> list[str]:
    return [i.content for i in view.walk_children() if isinstance(i, discord.ui.TextDisplay)]


@pytest.mark.parametrize(
    ("text", "expected"),
    [("5000", 5000), (" 5,000 ", 5000), ("0", None), ("-3", None), ("오천", None), ("1.5", None)],
)
def test_parse_amount(text: str, expected: int | None) -> None:
    assert parse_amount(text) == expected


async def test_modal_asks_recipient_only_when_missing() -> None:
    open_form = TransferModal(cog())  # type: ignore[arg-type]
    fixed = TransferModal(cog(), RECIPIENT)  # type: ignore[arg-type]

    assert [i.text for i in open_form.children] == ["받는 사람", "금액"]  # type: ignore[attr-defined]
    assert [i.text for i in fixed.children] == ["민수님에게 보낼 금액"]  # type: ignore[attr-defined]


async def test_ask_transfer_shows_private_confirm_with_balance_after() -> None:
    wallet = AsyncMock(return_value=Wallet(user_id="1", balance=12_340))
    click = interaction()

    await ask_transfer(cog(wallet=wallet), click, RECIPIENT, 5_000)  # type: ignore[arg-type]

    kwargs = click.response.send_message.await_args.kwargs
    assert kwargs["ephemeral"] is True
    assert "<@2>님에게 **5,000톨**" in "\n".join(texts(kwargs["view"]))
    assert "보낸 뒤 잔액 7,340톨" in "\n".join(texts(kwargs["view"]))


async def test_ask_transfer_rejects_self() -> None:
    click = interaction()

    await ask_transfer(cog(), click, SENDER, 5_000)  # type: ignore[arg-type]

    click.response.send_message.assert_awaited_once_with(SELF_TRANSFER_MESSAGE, ephemeral=True)


async def test_confirm_sends_and_pings_recipient() -> None:
    transfer = AsyncMock(return_value=TransferResult(amount=5_000, balance=7_340))
    on_sent = AsyncMock()
    view = TransferConfirmView(
        cog(transfer=transfer),  # type: ignore[arg-type]
        SENDER,  # type: ignore[arg-type]
        RECIPIENT,  # type: ignore[arg-type]
        5_000,
        12_340,
        on_sent,
    )
    click = interaction()

    await view.confirm(click)  # type: ignore[arg-type]

    transfer.assert_awaited_once_with(1, "9", 2, 5_000, False)
    click.response.edit_message.assert_awaited_once()
    kwargs = click.followup.send.await_args.kwargs
    assert [u.id for u in kwargs["allowed_mentions"].users] == [2]
    on_sent.assert_awaited_once_with(7_340)
