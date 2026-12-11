import discord
from discord import app_commands
from discord.ext import commands

from azit_bot.api import ApiError, AzitClient, CheckinResult, LedgerItem
from azit_bot.currency import Currency

# Discord 정수 옵션의 최댓값(2^53 - 1)입니다. 넘으면 명령어 등록이 400으로 실패합니다.
DISCORD_MAX_INT = 2**53 - 1
MAX_TRANSFER_AMOUNT = DISCORD_MAX_INT
# 한 줄이 70자 안팎이라 Discord 메시지 한도(2000자)를 넘지 않는 개수입니다.
MAX_LEDGER_COUNT = 25

_ = app_commands.locale_str


class Wallet(commands.Cog):
    """지갑 명령어"""

    def __init__(self, api: AzitClient, currency: Currency) -> None:
        self.api = api
        self.currency = currency

    @app_commands.command(name=_("ping"), description=_("Check that the bot is alive"))
    async def ping(self, interaction: discord.Interaction) -> None:
        await interaction.response.send_message("퐁!", ephemeral=True)

    @app_commands.command(name=_("wallet"), description=_("Show your balance"))
    async def wallet(self, interaction: discord.Interaction) -> None:
        try:
            wallet = await self.api.wallet(interaction.user.id)
            await self.currency.refresh(interaction.user.id)
        except ApiError as err:
            await _reply_error(interaction, err)
            return
        await interaction.response.send_message(
            f"잔액: {self.format_amount(wallet.balance)}", ephemeral=True
        )

    @app_commands.command(name=_("checkin"), description=_("Check in for today's reward"))
    async def checkin(self, interaction: discord.Interaction) -> None:
        try:
            result = await self.api.checkin(interaction.user.id, str(interaction.id))
            await self.currency.refresh(interaction.user.id)
        except ApiError as err:
            await _reply_error(interaction, err)
            return
        await interaction.response.send_message(self.format_checkin(result))

    @app_commands.command(name=_("transfer"), description=_("Send money to another member"))
    @app_commands.describe(user=_("Member to receive the money"), amount=_("Amount to send"))
    @app_commands.rename(user=_("user"), amount=_("amount"))
    async def transfer(
        self,
        interaction: discord.Interaction,
        user: discord.User,
        amount: app_commands.Range[int, 1, MAX_TRANSFER_AMOUNT],
    ) -> None:
        try:
            result = await self.api.transfer(
                interaction.user.id, str(interaction.id), user.id, amount, user.bot
            )
            await self.currency.refresh(interaction.user.id)
        except ApiError as err:
            await _reply_error(interaction, err)
            return
        await interaction.response.send_message(
            f"{user.mention}에게 {self.format_amount(result.amount)}을 보냈습니다. "
            f"잔액: {self.format_amount(result.balance)}",
            allowed_mentions=discord.AllowedMentions(users=[user]),
        )

    @app_commands.command(name=_("ledger"), description=_("Show your recent transactions"))
    @app_commands.describe(count=_("Number of entries to show"))
    @app_commands.rename(count=_("count"))
    async def ledger(
        self,
        interaction: discord.Interaction,
        count: app_commands.Range[int, 1, MAX_LEDGER_COUNT] | None = None,
    ) -> None:
        try:
            page = await self.api.ledger(interaction.user.id, count)
            await self.currency.refresh(interaction.user.id)
        except ApiError as err:
            await _reply_error(interaction, err)
            return
        if not page.entries:
            await interaction.response.send_message("거래 내역이 없습니다.", ephemeral=True)
            return
        lines = [self.format_entry(entry) for entry in page.entries[:MAX_LEDGER_COUNT]]
        await interaction.response.send_message("\n".join(lines), ephemeral=True)

    def format_checkin(self, result: CheckinResult) -> str:
        """출석 결과를 표시합니다."""
        reward = self.format_amount(result.reward)
        balance = f"잔액: {self.format_amount(result.balance)}"
        if result.bonus:
            return f"🎉 보너스 당첨! 출석 보상으로 {reward}을 받았습니다. {balance}"
        return f"출석했습니다! {reward}을 받았습니다. {balance}"

    def format_amount(self, amount: int) -> str:
        return self.currency.format(amount)

    def format_entry(self, entry: LedgerItem) -> str:
        """거래 내역 한 줄을 표시합니다."""
        sign = "+" if entry.amount > 0 else ""
        reason = REASON_LABELS[entry.reason]
        timestamp = discord.utils.format_dt(entry.created_at, style="f")
        return (
            f"{timestamp} {reason} {sign}{self.format_amount(entry.amount)} "
            f"(잔액 {self.format_amount(entry.balance_after)})"
        )


REASON_LABELS = {
    "checkin": "출석",
    "transfer": "송금",
    "game_bet": "게임 배팅",
    "game_payout": "게임 지급",
    "fish_sale": "낚시 판매",
    "fishing_reward": "낚시 보상",
    "rod_enhance": "낚싯대 강화",
    "fishing_upgrade": "낚시 업그레이드",
    "bottle_throw": "병 편지",
    "duel_stake": "대결 판돈",
    "duel_payout": "대결 정산",
}


async def _reply_error(interaction: discord.Interaction, err: ApiError) -> None:
    await interaction.response.send_message(err.message, ephemeral=True)
