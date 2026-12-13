from __future__ import annotations

import asyncio
import contextlib
from dataclasses import dataclass

import discord

from azit_bot.router import Key, button

ACCENT_INFO = discord.Colour(0x5865F2)
ACCENT_DANGER = discord.Colour(0xED4245)
ACCENT_GOLD = discord.Colour(0xF1C40F)
ACCENT_WATER = discord.Colour(0x3498DB)
ACCENT_MUTED = discord.Colour(0x99AAB5)
# 카드 띠 색은 앱을 뜻합니다. 결과의 좋고 나쁨은 제목 앞 이모지로 보여 줍니다.
ACCENT_WALLET = ACCENT_GOLD
ACCENT_COIN = discord.Colour(0x9B59B6)
ACCENT_FISHING = ACCENT_WATER
AVATAR_SIZE = 128
# 버튼 처리기는 이 시간 안에 응답합니다. 그때까지 응답이 없으면 봇이 모르는 버튼입니다.
UNHANDLED_GRACE = 2.5
EXPIRED_MESSAGE = "이 버튼은 더 이상 쓸 수 없습니다. 명령어로 다시 열어 주세요."


@dataclass(frozen=True)
class Card:
    """왼쪽 색 띠가 있는 응답 카드 한 장"""

    title: str
    body: str | None = None
    accent: discord.Colour = ACCENT_INFO
    footer: str | None = None
    # 희귀 물고기처럼 눈에 띄어야 하는 카드는 제목을 크게 씁니다.
    large: bool = False
    # 여럿이 같은 채널에서 쓸 때 누구 화면인지 보이도록 제목 위에 붙는 줄과 프로필 사진
    header: str | None = None
    thumbnail: str | None = None


def container(card: Card, *extra: discord.ui.Item) -> discord.ui.Container:
    """카드를 Components V2 컨테이너로 만듭니다. `extra`는 꼬리말 앞에 붙습니다."""
    box: discord.ui.Container = discord.ui.Container(accent_colour=card.accent)
    heading = "##" if card.large else "###"
    top = [discord.ui.TextDisplay(f"{heading} {card.title}")]
    if card.header:
        top.insert(0, discord.ui.TextDisplay(card.header))
    if card.thumbnail:
        box.add_item(discord.ui.Section(*top, accessory=discord.ui.Thumbnail(card.thumbnail)))
    else:
        for item in top:
            box.add_item(item)
    if card.body:
        box.add_item(discord.ui.TextDisplay(card.body))
    for item in extra:
        box.add_item(item)
    if card.footer:
        box.add_item(discord.ui.Separator())
        box.add_item(discord.ui.TextDisplay(f"-# {card.footer}"))
    return box


def card_view(card: Card) -> discord.ui.LayoutView:
    """버튼 없는 카드 한 장짜리 화면을 만듭니다."""
    view = discord.ui.LayoutView(timeout=None)
    view.add_item(container(card))
    return view


def avatar_url(user: discord.abc.User) -> str:
    return user.display_avatar.with_size(AVATAR_SIZE).url


async def answer_unhandled(
    interaction: discord.Interaction, grace: float = UNHANDLED_GRACE
) -> None:
    """봇이 모르는 버튼(재시작 전이나 화면이 바뀐 순간의 옛 버튼)을 누르면 실패 대신 안내합니다."""
    if interaction.type is not discord.InteractionType.component:
        return
    await asyncio.sleep(grace)
    if interaction.response.is_done():
        return
    # 늦은 처리기가 같은 순간 응답했으면 그쪽을 살립니다.
    with contextlib.suppress(discord.InteractionResponded, discord.HTTPException):
        await interaction.response.send_message(EXPIRED_MESSAGE, ephemeral=True)


async def send_error(interaction: discord.Interaction, message: str) -> None:
    """오류는 본인에게만 보입니다."""
    await interaction.response.send_message(message, ephemeral=True)


type Tabs = dict[str, tuple[str, str]]


def name_tag(user_id: int | str, *where: str, balance: str | None = None) -> str:
    """공개 카드 첫 줄입니다. 멘션이지만 알림은 보내지 않습니다. (예: <@1> · 낚시 · 3번째 던지기)"""
    text = " · ".join([f"<@{user_id}>", *where])
    if balance is not None:
        text += f" · 💰 {balance}"
    return text


def tab_bar(app: str, owner: int, tabs: Tabs, current: str) -> discord.ui.ActionRow:
    """같은 앱 안의 화면을 오가는 버튼 줄입니다. 지금 화면은 파랗게 눌린 채로 둡니다."""
    row: discord.ui.ActionRow = discord.ui.ActionRow()
    for key, (label, emoji) in tabs.items():
        here = key == current
        row.add_item(
            button(
                Key(app, key, owner),
                label,
                emoji=emoji,
                style=discord.ButtonStyle.primary if here else discord.ButtonStyle.secondary,
                disabled=here,
            )
        )
    return row


def info_button(app: str, owner: int, topic: str, label: str) -> discord.ui.Item:
    """회색 ❔ 버튼입니다. 카드는 그대로 두고 누른 사람에게만 설명 창을 띄웁니다."""
    return button(Key(app, "info", owner, topic), label, emoji="❔")


@dataclass(frozen=True)
class Screen:
    """앱 화면 한 장: 이름표 → 탭 줄 → 제목·본문 → 목록 → 바닥 글 → 행동 줄"""

    tag: str
    accent: discord.Colour
    title: str
    body: str | None = None
    footer: str | None = None
    avatar: str | None = None
    tabs: discord.ui.ActionRow | None = None
    items: tuple[discord.ui.Item, ...] = ()
    actions: tuple[discord.ui.Item, ...] = ()
    large: bool = False

    def view(self) -> discord.ui.LayoutView:
        """버튼은 전부 영구 버튼이라 뷰는 타임아웃 없이 한 번 쓰고 버립니다."""
        box: discord.ui.Container = discord.ui.Container(accent_colour=self.accent)
        tag = discord.ui.TextDisplay(self.tag)
        if self.avatar:
            box.add_item(discord.ui.Section(tag, accessory=discord.ui.Thumbnail(self.avatar)))
        else:
            box.add_item(tag)
        if self.tabs is not None:
            box.add_item(self.tabs)
        box.add_item(discord.ui.Separator())
        heading = "##" if self.large else "###"
        box.add_item(discord.ui.TextDisplay(f"{heading} {self.title}"))
        if self.body:
            box.add_item(discord.ui.TextDisplay(self.body))
        for item in self.items:
            box.add_item(item)
        if self.footer:
            box.add_item(discord.ui.TextDisplay(f"-# {self.footer}"))
        for item in self.actions:
            box.add_item(item)
        view = discord.ui.LayoutView(timeout=None)
        view.add_item(box)
        _check_unique_ids(view)
        return view


def notice(card: Card) -> discord.ui.LayoutView:
    """버튼 없는 알림·설명 카드입니다."""
    return card_view(card)


def row(*items: discord.ui.Item) -> discord.ui.ActionRow:
    action_row: discord.ui.ActionRow = discord.ui.ActionRow()
    for item in items:
        action_row.add_item(item)
    return action_row


def _check_unique_ids(view: discord.ui.LayoutView) -> None:
    # Discord는 custom_id가 겹치는 메시지를 400으로 거부해서, 보내기 전에 막습니다.
    seen: set[str] = set()
    for item in view.walk_children():
        custom_id = getattr(item, "custom_id", None)
        if not custom_id:
            continue
        if custom_id in seen:
            raise ValueError(f"duplicate custom_id: {custom_id!r}")
        seen.add(custom_id)
