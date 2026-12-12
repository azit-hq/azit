import discord
from discord import app_commands
from discord.ext import commands

from azit_bot import coin_app
from azit_bot.router import Deps, open_card

_ = app_commands.locale_str


class Game(commands.Cog):
    """동전 앱을 여는 명령어"""

    def __init__(self, deps: Deps) -> None:
        self.deps = deps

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
        """둘 다 주면 바로 한 판 던진 결과로, 아니면 게임판으로 엽니다."""
        code = coin_app.DEFAULT_BET
        if bet is not None:
            parsed = coin_app.parse_bet(bet)
            if parsed is None:
                await interaction.response.send_message(
                    coin_app.INVALID_BET_MESSAGE, ephemeral=True
                )
                return
            code = parsed
        nonce = str(interaction.id)
        user = interaction.user
        if side is not None and bet is not None:
            face: coin_app.Side = "heads" if side.value == "heads" else "tails"
            await open_card(
                interaction,
                lambda: coin_app.flip(self.deps, user, face, code, f"coin-{nonce}", nonce),
            )
            return
        await open_card(interaction, lambda: coin_app.board(self.deps, user, code, nonce=nonce))
