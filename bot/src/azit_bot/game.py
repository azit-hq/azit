import discord
from discord import app_commands
from discord.ext import commands

from azit_bot.api import ApiError, AzitClient, Bet, CoinflipResult
from azit_bot.coin_view import INVALID_BET_MESSAGE, CoinView, bet_label, parse_bet
from azit_bot.currency import Currency
from azit_bot.ui import ACCENT_DANGER, ACCENT_SUCCESS, Card, send_error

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
        side: app_commands.Choice[str] | None = None,
        bet: str | None = None,
    ) -> None:
        """둘 다 주면 바로 던지고, 아니면 동전 판을 엽니다. 결과 뒤에도 판이 남습니다."""
        parsed: Bet | None = None
        if bet is not None:
            parsed = parse_bet(bet)
            if parsed is None:
                await send_error(interaction, INVALID_BET_MESSAGE)
                return
        view = CoinView(self, interaction.user)
        if parsed is not None:
            view.bet = parsed
            view.bet_label = bet_label(parsed, self.format_amount)
        if side is not None and parsed is not None:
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
            view.record(result)
        view.render()
        await interaction.response.send_message(
            view=view, allowed_mentions=discord.AllowedMentions.none()
        )
        view.message = await interaction.original_response()

    async def open_panel(self, interaction: discord.Interaction, kind: str = "coin") -> None:
        """누른 사람의 동전 판을 새로 엽니다. [다시 열기] 버튼이 씁니다."""
        view = CoinView(self, interaction.user)
        await interaction.response.send_message(
            view=view, allowed_mentions=discord.AllowedMentions.none()
        )
        view.message = await interaction.original_response()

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
