from __future__ import annotations

import logging
from typing import TYPE_CHECKING

import discord
from discord import app_commands
from discord.ext import commands

from azit_bot.api import ApiError, AzitClient, GameOdds
from azit_bot.fishing_api import FishingOdds
from azit_bot.fishing_views import VIEW_TIMEOUT
from azit_bot.odds_text import odds_card
from azit_bot.ui import ACCENT_INFO, Card, OwnedLayoutView, container

if TYPE_CHECKING:
    from azit_bot.fishing import Fishing

_ = app_commands.locale_str
log = logging.getLogger(__name__)
NO_MENTIONS = discord.AllowedMentions.none()
ODDS_SECTION = "odds"
# 도움말 메뉴: key → (이름, 이모지, 본문)
SECTIONS: dict[str, tuple[str, str, str]] = {
    "start": (
        "처음이라면",
        "👋",
        "1. `/출석`으로 매일 쌀을 받으세요.\n"
        "2. `/낚시 시작`으로 낚싯대를 던지고, 찌가 움직이면 **챔질** 버튼을 누르세요.\n"
        "3. 잡은 물고기는 `/낚시 보관함`에서 팔거나 수족관에 넣을 수 있어요.\n"
        "4. 모은 쌀로 낚싯대를 강화하면 희귀한 물고기가 더 잘 나와요.\n\n"
        "아래 메뉴에서 명령어별 설명과 확률 정보를 볼 수 있어요.",
    ),
    "wallet": (
        "지갑",
        "💰",
        "`/잔액` 내 잔액\n"
        "`/출석` 하루 한 번 보상 받기\n"
        "`/송금` 다른 멤버에게 보내기\n"
        "`/내역` 최근 거래 내역\n"
        "`/인벤토리` 가진 아이템과 물고기 요약",
    ),
    "game": (
        "게임",
        "🪙",
        "`/동전` 금액 버튼(10%·30%·50%·올인·직접 입력)을 고르고 앞이나 뒤를 누르면 바로 던져요. "
        "결과가 나와도 판이 남아서 계속 할 수 있어요.\n"
        "-# 크게 걸수록 졌을 때 덜 잃어요. 자세한 배당은 확률 정보에 있어요.",
    ),
    "fishing": (
        "낚시",
        "🎣",
        "`/낚시 홈` 던지기·낚시터·보관함·도감·수족관을 버튼으로 (처음이면 여기서)\n"
        "`/낚시 시작` 낚싯대 던지기\n"
        "`/낚시 보관함` 잡은 물고기 보기·팔기·강화\n"
        "`/낚시 판매` 물고기 팔기 (비우면 전부)\n"
        "`/낚시 강화` 낚싯대 강화\n"
        "`/낚시 업그레이드` 보관함·수족관 넓히기\n"
        "`/낚시 도감` · `/낚시 랭킹` · `/낚시 오늘`\n"
        "`/낚시 낚시터목록` · `/낚시 낚시터열기`\n"
        "`/낚시 수족관` · `/낚시 전시` · `/낚시 꺼내기`\n"
        "`/낚시 편지` 병 편지 띄우기\n"
        "`/낚시 대결` · `/낚시 대결현황`\n"
        "-# 하루에 많이 팔수록 받는 값이 줄어요. 보관함의 **지금 팔면** 값을 보세요.",
    ),
    ODDS_SECTION: ("확률 정보", "🎲", ""),
}


class Help(commands.Cog):
    """도움말 명령어"""

    def __init__(self, api: AzitClient, fishing: Fishing) -> None:
        self.api = api
        self.fishing = fishing

    @app_commands.command(name=_("help"), description=_("Show how to use the bot"))
    async def help(self, interaction: discord.Interaction) -> None:
        view = HelpView(self, interaction.user)
        await interaction.response.send_message(view=view, allowed_mentions=NO_MENTIONS)
        view.message = await interaction.original_response()

    async def odds(self, user_id: int) -> Card:
        """확률 정보 카드입니다. 한쪽을 못 불러오면 그쪽만 빼고 보여 줍니다."""
        game: GameOdds | None = None
        fishing: FishingOdds | None = None
        try:
            game = await self.api.odds(user_id)
        except ApiError as err:
            log.warning("failed to load game odds: %s", err.code)
        try:
            fishing = await self.fishing.fishing.odds(user_id)
        except ApiError as err:
            log.warning("failed to load fishing odds: %s", err.code)
        return odds_card(game, fishing, self.fishing.money)


class HelpView(OwnedLayoutView):
    """메뉴로 주제를 고르는 도움말"""

    def __init__(self, cog: Help, owner: discord.User | discord.Member) -> None:
        super().__init__(owner.id, timeout=VIEW_TIMEOUT)
        self.cog = cog
        self.section = "start"
        self.card = section_card(self.section)
        self.message: discord.InteractionMessage | None = None
        self.render(menu=True)

    def render(self, *, menu: bool) -> None:
        self.clear_items()
        extra: list[discord.ui.Item] = [discord.ui.ActionRow(self.menu())] if menu else []
        self.add_item(container(self.card, *extra))

    def menu(self) -> discord.ui.Select:
        select: discord.ui.Select = discord.ui.Select(
            placeholder="주제 고르기",
            options=[
                discord.SelectOption(
                    label=label, value=key, emoji=emoji, default=key == self.section
                )
                for key, (label, emoji, _) in SECTIONS.items()
            ],
        )

        async def pick(interaction: discord.Interaction) -> None:
            await self.show(interaction, select.values[0])

        select.callback = pick
        return select

    async def show(self, interaction: discord.Interaction, section: str) -> None:
        self.section = section
        if section != ODDS_SECTION:
            self.card = section_card(section)
            self.render(menu=True)
            await interaction.response.edit_message(view=self, allowed_mentions=NO_MENTIONS)
            return
        await interaction.response.defer()
        self.card = await self.cog.odds(self.owner_id)
        self.render(menu=True)
        await interaction.edit_original_response(view=self, allowed_mentions=NO_MENTIONS)

    async def on_timeout(self) -> None:
        if self.message is None:
            return
        self.render(menu=False)
        try:
            await self.message.edit(view=self, allowed_mentions=NO_MENTIONS)
        except discord.HTTPException as err:
            log.warning("failed to close help: %s", err.status)


def section_card(key: str) -> Card:
    label, emoji, body = SECTIONS.get(key, SECTIONS["start"])
    return Card(f"{emoji} 도움말 · {label}", body, ACCENT_INFO)
