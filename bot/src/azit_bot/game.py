import re

import discord
from discord import app_commands
from discord.ext import commands

from azit_bot.api import ApiError, AzitClient, Bet, CoinflipResult
from azit_bot.currency import Currency
from azit_bot.ui import ACCENT_DANGER, ACCENT_SUCCESS, Card, send_card, send_error

ALL_IN_WORDS = frozenset({"올인", "모두", "전부", "all", "ㅇㅇ", "ㅁㄷ"})
INVALID_BET_MESSAGE = "금액은 `1000`, `30%`, `올인` 중 하나로 입력해 주세요."
SIDE_LABELS = {"heads": "앞", "tails": "뒤"}

_ = app_commands.locale_str


class Game(commands.Cog):
    """게임 명령어"""

    def __init__(self, api: AzitClient, currency: Currency) -> None:
        self.api = api
        self.currency = currency

    @app_commands.command(name=_("coinflip"), description=_("Bet on a coin flip"))
    @app_commands.describe(side=_("Side to bet on"), bet=_("Amount, percent (30%) or all-in"))
    @app_commands.rename(side=_("side"), bet=_("bet"))
    @app_commands.choices(
        side=[
            app_commands.Choice(name=_("heads"), value="heads"),
            app_commands.Choice(name=_("tails"), value="tails"),
        ]
    )
    async def coinflip(
        self,
        interaction: discord.Interaction,
        side: app_commands.Choice[str],
        bet: str,
    ) -> None:
        parsed = parse_bet(bet)
        if parsed is None:
            await send_error(interaction, INVALID_BET_MESSAGE)
            return
        try:
            result = await self.api.coinflip(
                interaction.user.id,
                str(interaction.id),
                "heads" if side.value == "heads" else "tails",
                parsed,
            )
            await self.currency.refresh(interaction.user.id)
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        await send_card(interaction, self.format_result(result))

    def format_result(self, result: CoinflipResult) -> Card:
        """동전 뒤집기 결과를 표시합니다."""
        face = SIDE_LABELS[result.outcome]
        balance = f"잔액 {self.format_amount(result.balance)}"
        if result.won:
            body = f"축하합니다, **{self.format_amount(result.net)}**을 받았습니다."
            return Card(f"🪙 {face}면!", body, ACCENT_SUCCESS, balance)
        lost = self.format_amount(-result.net)
        share = "전부" if result.net == -result.bet else f"1/{result.loss_divisor}"
        body = f"배팅한 돈의 {share}(**{lost}**)를 잃었습니다."
        return Card(f"🪙 {face}면...", body, ACCENT_DANGER, balance)

    def format_amount(self, amount: int) -> str:
        return self.currency.format(amount)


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
