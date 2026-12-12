from types import SimpleNamespace
from unittest.mock import AsyncMock

import discord

from azit_bot.api import ApiError, CoinflipResult
from azit_bot.coin_view import CoinView, bet_label
from azit_bot.game import Game

OWNER = SimpleNamespace(
    id=1,
    display_name="시우",
    display_avatar=SimpleNamespace(
        with_size=lambda size: SimpleNamespace(url="https://cdn.example.com/a.png")
    ),
)


def money(amount: int) -> str:
    return f"{amount:,}톨"


def game(coinflip: AsyncMock | None = None) -> Game:
    cog = Game.__new__(Game)
    cog.api = SimpleNamespace(coinflip=coinflip or AsyncMock())  # type: ignore[assignment]
    cog.currency = SimpleNamespace(refresh=AsyncMock(), format=money)  # type: ignore[assignment]
    return cog


def won(balance: int) -> CoinflipResult:
    return CoinflipResult(
        choice="heads",
        outcome="heads",
        won=True,
        bet=1_000,
        net=1_000,
        loss_divisor=None,
        balance=balance,
    )


def interaction() -> SimpleNamespace:
    return SimpleNamespace(
        id=9, response=SimpleNamespace(edit_message=AsyncMock(), send_message=AsyncMock())
    )


def buttons(view: discord.ui.LayoutView) -> list[discord.ui.Button]:
    return [i for i in view.walk_children() if isinstance(i, discord.ui.Button)]


def texts(view: discord.ui.LayoutView) -> list[str]:
    return [i.content for i in view.walk_children() if isinstance(i, discord.ui.TextDisplay)]


async def test_panel_offers_quick_bets_and_sides() -> None:
    view = CoinView(game(), OWNER)  # type: ignore[arg-type]

    assert [b.label for b in buttons(view)] == [
        "10%",
        "30%",
        "50%",
        "올인",
        "직접 입력",
        "앞에 걸기",
        "뒤에 걸기",
    ]
    assert buttons(view)[0].style is discord.ButtonStyle.primary


async def test_picking_a_bet_highlights_it() -> None:
    view = CoinView(game(), OWNER)  # type: ignore[arg-type]

    await view.pick("올인")(interaction())  # type: ignore[arg-type]

    assert view.bet == {"kind": "all"}
    styles = {b.label: b.style for b in buttons(view)}
    assert styles["올인"] is discord.ButtonStyle.primary
    assert styles["10%"] is discord.ButtonStyle.secondary


async def test_flip_shows_result_and_keeps_buttons() -> None:
    coinflip = AsyncMock(side_effect=[won(2_000), won(3_000)])
    view = CoinView(game(coinflip), OWNER)  # type: ignore[arg-type]

    await view.flip("heads")(interaction())  # type: ignore[arg-type]
    await view.flip("tails")(interaction())  # type: ignore[arg-type]

    assert coinflip.await_args.args[2:] == ("tails", {"kind": "percent", "percent": 10})
    assert "-# 잔액 3,000톨 · 최근 ✅✅" in texts(view)
    assert "뒤에 걸기" in [b.label for b in buttons(view)]


async def test_flip_error_is_private_and_keeps_state() -> None:
    failing = AsyncMock(side_effect=ApiError("INSUFFICIENT", "잔액이 부족합니다."))
    view = CoinView(game(failing), OWNER)  # type: ignore[arg-type]
    click = interaction()

    await view.flip("heads")(click)  # type: ignore[arg-type]

    click.response.send_message.assert_awaited_once_with("잔액이 부족합니다.", ephemeral=True)
    assert view.last is None and not view.busy


def test_bet_label() -> None:
    assert bet_label({"kind": "exact", "amount": 1000}, money) == "1,000톨"
    assert bet_label({"kind": "percent", "percent": 30}, money) == "30%"
    assert bet_label({"kind": "all"}, money) == "올인"
