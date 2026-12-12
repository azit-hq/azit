import discord
from discord import app_commands
from discord.ext import commands

from azit_bot import wallet_app
from azit_bot.router import Deps, open_card

# Discord 정수 옵션의 최댓값(2^53 - 1)입니다. 넘으면 명령어 등록이 400으로 실패합니다.
MAX_TRANSFER_AMOUNT = 2**53 - 1

_ = app_commands.locale_str


class Wallet(commands.Cog):
    """지갑 앱을 여는 명령어"""

    def __init__(self, deps: Deps) -> None:
        self.deps = deps
        # 유저 우클릭 → 앱 메뉴입니다. Cog 안에는 둘 수 없어서 봇이 트리에 직접 등록합니다.
        self.send_menu = app_commands.ContextMenu(name=_("Send money"), callback=self.send_to)

    @app_commands.command(name=_("ping"), description=_("Check that the bot is alive"))
    async def ping(self, interaction: discord.Interaction) -> None:
        await interaction.response.send_message("퐁!", ephemeral=True)

    @app_commands.command(name=_("wallet"), description=_("Show your balance"))
    async def wallet(self, interaction: discord.Interaction) -> None:
        await open_card(interaction, lambda: wallet_app.home(self.deps, interaction.user))

    @app_commands.command(name=_("checkin"), description=_("Check in for today's reward"))
    async def checkin(self, interaction: discord.Interaction) -> None:
        await open_card(
            interaction,
            lambda: wallet_app.checkin(self.deps, interaction.user, str(interaction.id)),
        )

    @app_commands.command(name=_("ledger"), description=_("Show your recent transactions"))
    async def ledger(self, interaction: discord.Interaction) -> None:
        await open_card(interaction, lambda: wallet_app.ledger(self.deps, interaction.user))

    @app_commands.command(name=_("transfer"), description=_("Send money to another member"))
    @app_commands.describe(user=_("Member to receive the money"), amount=_("Amount to send"))
    @app_commands.rename(user=_("user"), amount=_("amount"))
    async def transfer(
        self,
        interaction: discord.Interaction,
        user: discord.User | None = None,
        amount: app_commands.Range[int, 1, MAX_TRANSFER_AMOUNT] | None = None,
    ) -> None:
        """둘 다 주면 바로 확인 카드를, 하나라도 비우면 입력창을 엽니다."""
        if user is None or amount is None:
            await interaction.response.send_modal(wallet_app.TransferModal(self.deps, user))
            return
        await wallet_app.ask_transfer(self.deps, interaction, user, amount)

    async def send_to(
        self, interaction: discord.Interaction, user: discord.User | discord.Member
    ) -> None:
        """유저 우클릭 메뉴의 송금하기입니다."""
        await interaction.response.send_modal(wallet_app.TransferModal(self.deps, user))
