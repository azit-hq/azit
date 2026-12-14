import discord
from discord import app_commands
from discord.ext import commands

from azit_bot.router import Deps, open_card
from azit_bot.ui import ACCENT_BAD, ACCENT_OK, Card, balance_line, card_view

# Discord 정수 옵션의 최댓값(2^53 - 1)입니다. 넘으면 명령어 등록이 400으로 실패합니다.
MAX_AMOUNT = 2**53 - 1

_ = app_commands.locale_str


@app_commands.guild_only()
@app_commands.default_permissions(administrator=True)
class Admin(commands.GroupCog, group_name=_("admin"), group_description=_("Admin tools")):
    """관리자 명령어. 실제 권한은 API가 관리자 목록으로 확인합니다."""

    def __init__(self, deps: Deps) -> None:
        self.deps = deps
        super().__init__()

    @app_commands.command(name=_("grant"), description=_("Give money to a member"))
    @app_commands.describe(user=_("Member to adjust"), amount=_("Amount to adjust"))
    @app_commands.rename(user=_("user"), amount=_("amount"))
    async def grant(
        self,
        interaction: discord.Interaction,
        user: discord.User,
        amount: app_commands.Range[int, 1, MAX_AMOUNT],
    ) -> None:
        await open_card(interaction, lambda: self.adjust(interaction, user, amount))

    @app_commands.command(name=_("revoke"), description=_("Take money back from a member"))
    @app_commands.describe(user=_("Member to adjust"), amount=_("Amount to adjust"))
    @app_commands.rename(user=_("user"), amount=_("amount"))
    async def revoke(
        self,
        interaction: discord.Interaction,
        user: discord.User,
        amount: app_commands.Range[int, 1, MAX_AMOUNT],
    ) -> None:
        await open_card(interaction, lambda: self.adjust(interaction, user, -amount))

    async def adjust(
        self, interaction: discord.Interaction, user: discord.User, delta: int
    ) -> discord.ui.LayoutView:
        result = await self.deps.api.adjust(
            interaction.user.id, str(interaction.id), user.id, delta
        )
        await self.deps.currency.refresh(interaction.user.id)
        return adjust_card(user.id, delta, result.balance, self.deps.money)


def adjust_card(target: int, delta: int, balance: int, money) -> discord.ui.LayoutView:
    """지급·회수 결과 카드입니다."""
    amount = money(abs(delta))
    if delta > 0:
        title, accent, verb = f"🎁 관리자 지급 +{amount}", ACCENT_OK, "지급했습니다"
    else:
        title, accent, verb = f"🧹 관리자 회수 -{amount}", ACCENT_BAD, "회수했습니다"
    body = f"<@{target}>님에게 {amount}을(를) {verb}.\n{balance_line(money(balance), delta, money)}"
    return card_view(
        Card(title=title, body=body, accent=accent, footer="거래 내역에 관리자 조정으로 남습니다")
    )
