from datetime import UTC, date, datetime
from types import SimpleNamespace
from unittest.mock import AsyncMock

import discord

from azit_bot.api import ApiError, CheckinResult, LedgerItem, LedgerPage, Wallet
from azit_bot.ui import ReopenButton
from azit_bot.wallet_view import WalletView

OWNER = SimpleNamespace(
    id=1,
    display_name="시우",
    display_avatar=SimpleNamespace(
        with_size=lambda size: SimpleNamespace(url="https://cdn.example.com/a.png")
    ),
)


def cog(**api: object) -> SimpleNamespace:
    return SimpleNamespace(
        api=SimpleNamespace(**api),
        currency=SimpleNamespace(refresh=AsyncMock()),
        format_amount=lambda amount: f"{amount:,}톨",
        format_entry=lambda entry: f"#{entry.id}",
    )


def interaction() -> SimpleNamespace:
    return SimpleNamespace(
        id=9,
        response=SimpleNamespace(edit_message=AsyncMock(), send_message=AsyncMock()),
    )


def page(ids: list[int], next_before: int | None) -> LedgerPage:
    entries = [
        LedgerItem(
            id=i,
            amount=10,
            balance_after=100,
            reason="checkin",
            created_at=datetime(2026, 12, 12, tzinfo=UTC),
        )
        for i in ids
    ]
    return LedgerPage(entries=entries, next_before=next_before)


def labels(view: discord.ui.LayoutView) -> list[str | None]:
    return [i.label for i in view.walk_children() if isinstance(i, discord.ui.Button)]


def texts(view: discord.ui.LayoutView) -> list[str]:
    return [i.content for i in view.walk_children() if isinstance(i, discord.ui.TextDisplay)]


async def test_home_shows_balance_and_actions() -> None:
    view = WalletView(cog(), OWNER, 12_340)  # type: ignore[arg-type]

    assert "## 12,340톨" in texts(view)
    assert labels(view) == ["출석하기", "송금", "거래 내역"]


async def test_checkin_updates_balance_on_the_same_card() -> None:
    result = CheckinResult(date=date(2026, 12, 12), reward=1_520, bonus=False, balance=13_860)
    view = WalletView(cog(checkin=AsyncMock(return_value=result)), OWNER, 12_340)  # type: ignore[arg-type]
    click = interaction()

    await view.checkin(click)  # type: ignore[arg-type]

    click.response.edit_message.assert_awaited_once()
    assert "## 13,860톨" in texts(view)
    assert "✅ 출석 완료! **1,520톨**을 받았습니다." in texts(view)


async def test_checkin_error_is_private() -> None:
    failing = AsyncMock(side_effect=ApiError("ALREADY", "오늘은 이미 출석했습니다."))
    view = WalletView(cog(checkin=failing), OWNER, 100)  # type: ignore[arg-type]
    click = interaction()

    await view.checkin(click)  # type: ignore[arg-type]

    click.response.send_message.assert_awaited_once_with(
        "오늘은 이미 출석했습니다.", ephemeral=True
    )
    assert not view.busy


async def test_ledger_pages_back_and_forth() -> None:
    ledger = AsyncMock(side_effect=[page([3, 2], 2), page([1], None), page([3, 2], 2)])
    wallet = AsyncMock(return_value=Wallet(user_id="1", balance=100))
    view = WalletView(cog(ledger=ledger, wallet=wallet), OWNER, 100)  # type: ignore[arg-type]

    await view.show_ledger(interaction())  # type: ignore[arg-type]
    assert labels(view) == ["최근", "이전", "지갑"]
    assert "#3\n#2" in texts(view)

    await view.older(interaction())  # type: ignore[arg-type]
    assert "#1" in texts(view)
    older = [i for i in view.walk_children() if isinstance(i, discord.ui.Button)][1]
    assert older.disabled

    await view.newer(interaction())  # type: ignore[arg-type]
    assert [c.kwargs["before"] for c in ledger.await_args_list] == [None, 2, None]

    await view.home(interaction())  # type: ignore[arg-type]
    assert labels(view) == ["출석하기", "송금", "거래 내역"]


async def test_expired_wallet_leaves_a_reopen_button() -> None:
    view = WalletView(cog(), OWNER, 12_340)  # type: ignore[arg-type]

    view.render(controls=False)

    assert labels(view) == []
    reopen = [i for i in view.walk_children() if isinstance(i, ReopenButton)]
    assert [i.custom_id for i in reopen] == ["azit:open:wallet"]
