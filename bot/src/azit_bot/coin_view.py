from __future__ import annotations

import logging
import re
from collections.abc import Awaitable, Callable
from typing import TYPE_CHECKING

import discord

from azit_bot.api import ApiError, Bet, CoinflipResult, Side
from azit_bot.ui import (
    ACCENT_INFO,
    Card,
    OwnedLayoutView,
    avatar_url,
    container,
    reopen_row,
    send_error,
)

if TYPE_CHECKING:
    from azit_bot.game import Game

ALL_IN_WORDS = frozenset({"올인", "모두", "전부", "all", "ㅇㅇ", "ㅁㄷ"})
INVALID_BET_MESSAGE = "금액은 `1000`, `30%`, `올인` 중 하나로 입력해 주세요."
# 빠른 금액 버튼입니다. 화폐 단위가 운영 설정으로 바뀌어도 맞도록 잔액 비율로만 둡니다.
QUICK_BETS: dict[str, Bet] = {
    "10%": {"kind": "percent", "percent": 10},
    "30%": {"kind": "percent", "percent": 30},
    "50%": {"kind": "percent", "percent": 50},
    "올인": {"kind": "all"},
}
DEFAULT_BET = "10%"
SIDE_EMOJIS = {"heads": "🌕", "tails": "🌑"}
HISTORY_LIMIT = 5
VIEW_TIMEOUT = 300.0
NO_MENTIONS = discord.AllowedMentions.none()

log = logging.getLogger(__name__)

type Callback = Callable[[discord.Interaction], Awaitable[None]]


class CoinView(OwnedLayoutView):
    """금액을 고르고 앞뒤 버튼으로 바로 거는 동전 판. 결과도 같은 카드에 남습니다."""

    reopen_kind = "coin"

    def __init__(
        self,
        cog: Game,
        owner: discord.User | discord.Member,
        *,
        bet: Bet | None = None,
        bet_label: str = DEFAULT_BET,
    ) -> None:
        super().__init__(owner.id, timeout=VIEW_TIMEOUT)
        self.cog = cog
        self.owner = owner
        self.bet: Bet = bet or QUICK_BETS[DEFAULT_BET]
        self.bet_label = bet_label
        self.last: CoinflipResult | None = None
        # 최근 판 결과 (이겼으면 True)
        self.history: list[bool] = []
        self.message: discord.InteractionMessage | None = None
        self.render()

    def card(self) -> Card:
        money = self.cog.format_amount
        bet = f"걸 금액 **{self.bet_label}**"
        if self.last is None:
            return Card(
                f"🪙 {self.owner.display_name}님의 동전",
                f"{bet}\n앞이나 뒤를 누르면 바로 던집니다.",
                ACCENT_INFO,
                thumbnail=avatar_url(self.owner),
            )
        result = self.cog.format_result(self.last)
        streak = "".join("✅" if won else "❌" for won in self.history[-HISTORY_LIMIT:])
        return Card(
            result.title,
            f"{result.body}\n{bet}",
            result.accent,
            f"잔액 {money(self.last.balance)} · 최근 {streak}",
            thumbnail=avatar_url(self.owner),
        )

    def render(self, *, controls: bool = True) -> None:
        extra: list[discord.ui.Item] = []
        if controls:
            extra.extend([self.bet_row(), self.side_row()])
        else:
            extra.append(reopen_row("coin"))
        self.clear_items()
        self.add_item(container(self.card(), *extra))

    def bet_row(self) -> discord.ui.ActionRow:
        row: discord.ui.ActionRow = discord.ui.ActionRow()
        for label in QUICK_BETS:
            button = discord.ui.Button(
                label=label,
                style=discord.ButtonStyle.primary
                if label == self.bet_label
                else discord.ButtonStyle.secondary,
            )
            button.callback = self.pick(label)
            row.add_item(button)
        custom = discord.ui.Button(
            label="직접 입력" if self.bet_label in QUICK_BETS else self.bet_label,
            emoji="✏️",
            style=discord.ButtonStyle.secondary
            if self.bet_label in QUICK_BETS
            else discord.ButtonStyle.primary,
        )
        custom.callback = self.ask_amount
        row.add_item(custom)
        return row

    def side_row(self) -> discord.ui.ActionRow:
        row: discord.ui.ActionRow = discord.ui.ActionRow()
        for side, label in (("heads", "앞에 걸기"), ("tails", "뒤에 걸기")):
            button = discord.ui.Button(
                label=label, emoji=SIDE_EMOJIS[side], style=discord.ButtonStyle.success
            )
            button.callback = self.flip(side)  # type: ignore[arg-type]
            row.add_item(button)
        return row

    def pick(self, label: str) -> Callback:
        async def callback(interaction: discord.Interaction) -> None:
            self.bet = QUICK_BETS[label]
            self.bet_label = label
            await self.redraw(interaction)

        return callback

    async def ask_amount(self, interaction: discord.Interaction) -> None:
        await interaction.response.send_modal(BetModal(self))

    async def set_custom(self, interaction: discord.Interaction, bet: Bet, label: str) -> None:
        self.bet = bet
        self.bet_label = label
        await self.redraw(interaction)

    def flip(self, side: Side) -> Callback:
        async def callback(interaction: discord.Interaction) -> None:
            await self.exclusive(lambda: self.play(interaction, side))

        return callback

    async def play(self, interaction: discord.Interaction, side: Side) -> None:
        try:
            result = await self.cog.api.coinflip(self.owner_id, str(interaction.id), side, self.bet)
            await self.cog.currency.refresh(self.owner_id)
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        self.record(result)
        await self.redraw(interaction)

    def record(self, result: CoinflipResult) -> None:
        self.last = result
        self.history.append(result.won)

    async def redraw(self, interaction: discord.Interaction) -> None:
        self.render()
        await interaction.response.edit_message(view=self, allowed_mentions=NO_MENTIONS)

    async def on_timeout(self) -> None:
        if self.message is None:
            return
        self.render(controls=False)
        try:
            await self.message.edit(view=self, allowed_mentions=NO_MENTIONS)
        except discord.HTTPException as err:
            log.warning("failed to close coin view: %s", err.status)


class BetModal(discord.ui.Modal, title="🪙 걸 금액"):
    """금액·백분율·올인을 직접 적는 입력창"""

    def __init__(self, view: CoinView) -> None:
        super().__init__()
        self.view = view
        self.amount = discord.ui.TextInput(placeholder="1000, 30%, 올인", max_length=25)
        self.add_item(discord.ui.Label(text="금액", component=self.amount))

    async def on_submit(self, interaction: discord.Interaction) -> None:
        bet = parse_bet(self.amount.value)
        if bet is None:
            await send_error(interaction, INVALID_BET_MESSAGE)
            return
        await self.view.set_custom(interaction, bet, bet_label(bet, self.view.cog.format_amount))


def bet_label(bet: Bet, money: Callable[[int], str]) -> str:
    """(예: 1,000톨, 30%, 올인)"""
    if bet["kind"] == "all":
        return "올인"
    if bet["kind"] == "percent":
        return f"{bet['percent']}%"
    return money(int(bet["amount"]))


def parse_bet(text: str) -> Bet | None:
    """배팅 입력을 API 형식으로 바꿉니다. 잔액 계산은 API가 합니다."""
    text = text.strip().replace(",", "").lower()
    if text in ALL_IN_WORDS:
        return {"kind": "all"}
    if match := re.fullmatch(r"(\d{1,3})\s*%", text):
        percent = int(match.group(1))
        return {"kind": "percent", "percent": percent} if 1 <= percent <= 100 else None
    if re.fullmatch(r"\d{1,19}", text):
        amount = int(text)
        return {"kind": "exact", "amount": amount} if 0 < amount < 2**63 else None
    return None
