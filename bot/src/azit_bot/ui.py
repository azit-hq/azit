from __future__ import annotations

import asyncio
import contextlib
from collections.abc import Callable
from dataclasses import dataclass

import discord

from azit_bot.router import Key, button

ACCENT_INFO = discord.Colour(0x5865F2)
ACCENT_DANGER = discord.Colour(0xED4245)
ACCENT_GOLD = discord.Colour(0xF1C40F)
ACCENT_WATER = discord.Colour(0x3498DB)
ACCENT_MUTED = discord.Colour(0x99AAB5)
# 카드 띠 색은 결과를 뜻합니다. 허브·목록처럼 결과가 없는 화면은 회색입니다.
ACCENT_OK = discord.Colour(0x23A55A)
ACCENT_BAD = ACCENT_DANGER
ACCENT_BIG = ACCENT_GOLD
ACCENT_NEUTRAL = discord.Colour(0x4E5058)
ACCENT_WALLET = ACCENT_GOLD
ACCENT_COIN = discord.Colour(0x9B59B6)
ACCENT_FISHING = ACCENT_WATER
GAUGE_WIDTH = 10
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


@dataclass(frozen=True)
class Page:
    """결과 카드·허브·목록이 함께 쓰는 화면 한 장: 제목·본문(+그림) → 목록 → 작은 글 → 버튼 줄"""

    title: str
    accent: discord.Colour = ACCENT_NEUTRAL
    body: str | None = None
    thumbnail: str | None = None
    items: tuple[discord.ui.Item, ...] = ()
    footer: str | None = None
    actions: tuple[discord.ui.Item, ...] = ()
    large: bool = False
    # 입질처럼 메시지를 강조해야 할 때 맨 위에 붙는 멘션 줄입니다.
    ping: int | None = None

    def view(self) -> discord.ui.LayoutView:
        box: discord.ui.Container = discord.ui.Container(accent_colour=self.accent)
        heading = "##" if self.large else "###"
        title = f"{heading} {self.title}"
        if self.ping is not None:
            title = f"<@{self.ping}>\n{title}"
        top = [discord.ui.TextDisplay(title)]
        if self.body:
            top.append(discord.ui.TextDisplay(self.body))
        if self.thumbnail:
            box.add_item(discord.ui.Section(*top, accessory=discord.ui.Thumbnail(self.thumbnail)))
        else:
            for item in top:
                box.add_item(item)
        for item in self.items:
            box.add_item(item)
        if self.footer:
            box.add_item(discord.ui.TextDisplay(f"-# {self.footer}"))
        if self.actions:
            box.add_item(discord.ui.Separator(spacing=discord.SeparatorSpacing.small))
            for item in self.actions:
                box.add_item(item)
        view = discord.ui.LayoutView(timeout=None)
        view.add_item(box)
        _check_unique_ids(view)
        return view


def balance_line(
    balance: str, delta: int | None = None, money: Callable[[int], str] | None = None
) -> str:
    """돈이 움직인 카드에 붙는 잔액 줄입니다. (예: 잔액 : **13,920톨** (+1,520))"""
    text = f"잔액 : **{balance}**"
    if delta and money is not None:
        sign = "+" if delta > 0 else "-"
        text += f" ({sign}{money(abs(delta))})"
    return text


def item_line(title: str, sub: str | None = None) -> str:
    """목록 한 칸입니다. 굵은 이름 아래 작은 글씨로 세부를 적습니다."""
    if sub is None:
        return f"**{title}**"
    return f"**{title}**\n-# └ {sub}"


def gauge(held: int, capacity: int) -> str:
    """보관함처럼 찬 정도를 막대로 보여 줍니다. (예: ▰▰▰▱▱▱▱▱▱▱ `3 / 10`)"""
    filled = 0 if capacity <= 0 else min(GAUGE_WIDTH, held * GAUGE_WIDTH // capacity)
    return f"{'▰' * filled}{'▱' * (GAUGE_WIDTH - filled)} `{held:,} / {capacity:,}`"


def pager(make: Callable[[int, str], Key], page: int, pages: int) -> discord.ui.ActionRow:
    """맨 아래 쪽 넘기기 줄 `⏮ ◀ 1/3 ▶ ⏭`입니다. `make(쪽, 칸)`은 칸마다 다른 버튼 ID를 만듭니다."""
    last = pages - 1
    return row(
        button(make(0, "f"), "⏮", disabled=page <= 0),
        button(make(page - 1, "p"), "◀", disabled=page <= 0),
        button(make(page, "c"), f"{page + 1}/{pages}", disabled=True),
        button(make(page + 1, "n"), "▶", disabled=page >= last),
        button(make(last, "l"), "⏭", disabled=page >= last),
    )


def back_button(key: Key, label: str = "돌아가기") -> discord.ui.Item:
    return button(key, label)


def object_particle(word: str) -> str:
    """단어 뒤에 붙는 을/를을 고릅니다. (예: 붕어 → 붕어를, 붕어빵 → 붕어빵을)"""
    last = word.rstrip()[-1:] if word.strip() else ""
    if "가" <= last <= "힣" and (ord(last) - ord("가")) % 28:
        return f"{word}을"
    return f"{word}를"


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
