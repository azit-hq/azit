import logging

import discord
from discord import app_commands
from discord.ext import commands

from azit_bot.api import ApiError, AzitClient, CheckinOdds, CheckinResult, LedgerItem
from azit_bot.currency import Currency
from azit_bot.odds_text import checkin_odds_line
from azit_bot.transfer import TransferModal, ask_transfer
from azit_bot.ui import ACCENT_GOLD, ACCENT_SUCCESS, Card, send_card, send_error
from azit_bot.wallet_view import WalletView

# Discord 정수 옵션의 최댓값(2^53 - 1)입니다. 넘으면 명령어 등록이 400으로 실패합니다.
DISCORD_MAX_INT = 2**53 - 1
MAX_TRANSFER_AMOUNT = DISCORD_MAX_INT
# 한 줄이 70자 안팎이라 Discord 메시지 한도(2000자)를 넘지 않는 개수입니다.
MAX_LEDGER_COUNT = 25

_ = app_commands.locale_str
log = logging.getLogger(__name__)


class Wallet(commands.Cog):
    """지갑 명령어"""

    def __init__(self, api: AzitClient, currency: Currency) -> None:
        self.api = api
        self.currency = currency
        # 유저 우클릭 → 앱 메뉴입니다. Cog 안에는 둘 수 없어서 봇이 트리에 직접 등록합니다.
        self.send_menu = app_commands.ContextMenu(name=_("Send money"), callback=self.send_to)

    @app_commands.command(name=_("ping"), description=_("Check that the bot is alive"))
    async def ping(self, interaction: discord.Interaction) -> None:
        await interaction.response.send_message("퐁!", ephemeral=True)

    @app_commands.command(name=_("wallet"), description=_("Show your balance"))
    async def wallet(self, interaction: discord.Interaction) -> None:
        await self.open_hub(interaction)

    async def open_hub(self, interaction: discord.Interaction, kind: str = "wallet") -> None:
        """누른 사람의 지갑 허브를 새로 엽니다. [다시 열기] 버튼도 이걸 씁니다."""
        try:
            wallet = await self.api.wallet(interaction.user.id)
            await self.currency.refresh(interaction.user.id)
        except ApiError as err:
            await _reply_error(interaction, err)
            return
        await self.open_view(interaction, WalletView(self, interaction.user, wallet.balance))

    @app_commands.command(name=_("checkin"), description=_("Check in for today's reward"))
    async def checkin(self, interaction: discord.Interaction) -> None:
        try:
            result = await self.api.checkin(interaction.user.id, str(interaction.id))
            await self.currency.refresh(interaction.user.id)
        except ApiError as err:
            await _reply_error(interaction, err)
            return
        await send_card(
            interaction, self.format_checkin(result, await self.checkin_odds(interaction))
        )

    @app_commands.command(name=_("transfer"), description=_("Send money to another member"))
    @app_commands.describe(user=_("Member to receive the money"), amount=_("Amount to send"))
    @app_commands.rename(user=_("user"), amount=_("amount"))
    async def transfer(
        self,
        interaction: discord.Interaction,
        user: discord.User | None = None,
        amount: app_commands.Range[int, 1, MAX_TRANSFER_AMOUNT] | None = None,
    ) -> None:
        """둘 다 주면 바로 확인 화면을, 하나라도 비우면 입력창을 엽니다."""
        if user is None or amount is None:
            await interaction.response.send_modal(TransferModal(self, user))
            return
        await ask_transfer(self, interaction, user, amount)

    async def send_to(
        self, interaction: discord.Interaction, user: discord.User | discord.Member
    ) -> None:
        """유저 우클릭 메뉴의 쌀 보내기입니다."""
        await interaction.response.send_modal(TransferModal(self, user))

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
            wallet = await self.api.wallet(interaction.user.id)
            await self.currency.refresh(interaction.user.id)
        except ApiError as err:
            await _reply_error(interaction, err)
            return
        view = WalletView(self, interaction.user, wallet.balance, screen="ledger", ledger=page)
        await self.open_view(interaction, view)

    async def open_view(self, interaction: discord.Interaction, view: WalletView) -> None:
        await interaction.response.send_message(
            view=view, allowed_mentions=discord.AllowedMentions.none()
        )
        view.message = await interaction.original_response()

    async def checkin_odds(self, interaction: discord.Interaction) -> CheckinOdds | None:
        """출석 카드 꼬리말에 붙일 보상 범위입니다. 못 받아 오면 빼고 보여 줍니다."""
        try:
            return (await self.api.odds(interaction.user.id)).checkin
        except ApiError as err:
            log.warning("failed to load checkin odds: %s", err.code)
            return None

    def format_checkin(self, result: CheckinResult, odds: CheckinOdds | None = None) -> Card:
        """출석 결과를 표시합니다."""
        reward = self.format_amount(result.reward)
        balance = f"잔액 {self.format_amount(result.balance)}"
        if odds is not None:
            balance += f" · {checkin_odds_line(odds, self.format_amount)}"
        if result.bonus:
            return Card(
                "🎉 보너스 당첨!", f"출석 보상으로 **{reward}**을 받았습니다.", ACCENT_GOLD, balance
            )
        return Card("✅ 출석 완료", f"**{reward}**을 받았습니다.", ACCENT_SUCCESS, balance)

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
    "fish_theft": "물고기에게 뺏김",
}


async def _reply_error(interaction: discord.Interaction, err: ApiError) -> None:
    await send_error(interaction, err.message)
