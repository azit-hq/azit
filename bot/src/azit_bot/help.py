import logging

import discord
from discord import app_commands
from discord.ext import commands

from azit_bot.api import ApiError, GameOdds
from azit_bot.fishing_api import FishingOdds
from azit_bot.odds_text import odds_card
from azit_bot.router import Deps, Key, Press, Router, select
from azit_bot.ui import ACCENT_INFO, Card, container

APP = "help"
ODDS_SECTION = "odds"
# 도움말 주제: key → (이름, 이모지, 본문)
SECTIONS: dict[str, tuple[str, str, str]] = {
    "start": (
        "처음이라면",
        "👋",
        "1. `/출석`으로 매일 쌀을 받으세요.\n"
        "2. `/낚시 시작`으로 낚싯대를 던지고, 입질이 오면 초록색 **낚싯대 들기**를 누르세요.\n"
        "3. 잡은 물고기는 **보관함 → 판매**에서 기준을 정해 한 번에 팔 수 있어요.\n"
        "4. 모은 쌀로 낚싯대를 강화하면 희귀한 물고기가 더 잘 나와요.\n\n"
        "지갑·낚시는 첫 화면(허브)에서 들어갔다가 [돌아가기]로 나와요. "
        "초록 버튼은 실행, 파랑은 고르기, 회색은 이동이에요. ❔ 버튼은 나에게만 보이는 설명이에요.",
    ),
    "wallet": (
        "지갑",
        "💰",
        "`/지갑` 잔액·최근 거래, [출석하기]·[송금], [거래 내역]·[가방]\n"
        "`/출석` 하루 한 번 보상 받기\n"
        "`/송금` 다른 멤버에게 보내기 (멤버 우클릭 → 앱 → **송금하기**도 돼요)\n"
        "`/거래내역` 최근 거래 내역",
    ),
    "game": (
        "동전",
        "🪙",
        "`/동전` 금액은 숫자·`30%`·`절반`·`올인`으로 적어요. [앞면]·[뒷면]을 누르면 바로 던지고, "
        "결과 카드에서 ½·2배·10%·올인으로 금액을 바꿔 계속할 수 있어요.\n"
        "-# 크게 걸수록 졌을 때 덜 잃어요. 자세한 배당은 확률 정보에 있어요.",
    ),
    "fishing": (
        "낚시",
        "🎣",
        "`/낚시 시작` 낚시 카드를 열고 바로 던지기. 결과가 나오면 [다시 던지기]\n"
        "`/낚시 홈` 낚시 허브: 보관함 · 도감 · 순위 · 병 편지 · 낚싯대 · 낚시터\n"
        "보관함 → [판매]: 등급·가격 기준으로 한 번에 팔기, 어종별 가장 긴 1마리는 지켜요\n"
        "도감에서 잡은 물고기를 고르면 길이·가치 범위와 서버 기록을 볼 수 있어요\n"
        "`/낚시 보관함` · `/낚시 도감` · `/낚시 수족관` · `/낚시 랭킹` 바로 열기\n"
        "`/낚시 대결` 대결 신청 (멤버 우클릭 → 앱 → **낚시 대결 신청**도 돼요)\n"
        "-# 낚시 카드는 한 사람당 하나라서, 새로 열면 옛 카드는 접혀요.",
    ),
    ODDS_SECTION: ("확률 정보", "🎲", ""),
}

_ = app_commands.locale_str
log = logging.getLogger(__name__)


class Help(commands.Cog):
    """도움말 명령어"""

    def __init__(self, deps: Deps) -> None:
        self.deps = deps

    @app_commands.command(name=_("help"), description=_("Show how to use the bot"))
    async def help(self, interaction: discord.Interaction) -> None:
        await interaction.response.send_message(
            view=help_view(interaction.user.id, "start", section_card("start")), ephemeral=True
        )


def help_view(owner: int, section: str, card: Card) -> discord.ui.LayoutView:
    """주제 메뉴가 붙은 도움말입니다. 본인에게만 보입니다."""
    menu = select(
        Key(APP, "topic", owner, ""),
        [
            discord.SelectOption(label=label, value=key, emoji=emoji, default=key == section)
            for key, (label, emoji, _) in SECTIONS.items()
        ],
        placeholder="주제 고르기",
    )
    view = discord.ui.LayoutView(timeout=None)
    view.add_item(container(card, discord.ui.ActionRow(menu)))
    return view


def section_card(key: str) -> Card:
    label, emoji, body = SECTIONS.get(key, SECTIONS["start"])
    return Card(f"{emoji} 도움말 · {label}", body, ACCENT_INFO)


async def odds(deps: Deps, user_id: int) -> Card:
    """확률 정보 카드입니다. 한쪽을 못 불러오면 그쪽만 빼고 보여 줍니다."""
    game: GameOdds | None = None
    fishing: FishingOdds | None = None
    try:
        game = await deps.api.odds(user_id)
    except ApiError as err:
        log.warning("failed to load game odds: %s", err.code)
    try:
        fishing = await deps.fishing.odds(user_id)
    except ApiError as err:
        log.warning("failed to load fishing odds: %s", err.code)
    return odds_card(game, fishing, deps.money)


@Router.route(APP, "topic")
async def on_topic(press: Press) -> None:
    section = press.values[0] if press.values else "start"
    if section not in SECTIONS:
        section = "start"
    card = (
        await odds(press.deps, press.user.id) if section == ODDS_SECTION else section_card(section)
    )
    await press.show(help_view(press.user.id, section, card))
