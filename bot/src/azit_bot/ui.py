from collections.abc import Awaitable, Callable
from dataclasses import dataclass

import discord

ACCENT_INFO = discord.Colour(0x5865F2)
ACCENT_SUCCESS = discord.Colour(0x57F287)
ACCENT_DANGER = discord.Colour(0xED4245)
ACCENT_GOLD = discord.Colour(0xF1C40F)
ACCENT_WATER = discord.Colour(0x3498DB)
ACCENT_MUTED = discord.Colour(0x99AAB5)
NOT_YOURS_MESSAGE = "다른 사람의 화면입니다."
AVATAR_SIZE = 128
BUSY_MESSAGE = "앞의 조작을 처리하는 중입니다. 잠시 뒤 다시 눌러 주세요."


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


class OwnedLayoutView(discord.ui.LayoutView):
    """명령어를 쓴 사람만 버튼·메뉴를 누를 수 있는 화면"""

    def __init__(self, owner_id: int, *, timeout: float | None = 180.0) -> None:
        super().__init__(timeout=timeout)
        self.owner_id = owner_id
        self.busy = False

    async def interaction_check(self, interaction: discord.Interaction) -> bool:
        if interaction.user.id != self.owner_id:
            await interaction.response.send_message(NOT_YOURS_MESSAGE, ephemeral=True)
            return False
        if self.busy:
            await interaction.response.send_message(BUSY_MESSAGE, ephemeral=True)
            return False
        return True

    async def exclusive(self, action: Callable[[], Awaitable[None]]) -> None:
        """돈이 움직이는 조작이 끝나기 전에는 다른 버튼을 막아 연타로 두 번 처리되지 않게 합니다."""
        self.busy = True
        try:
            await action()
        finally:
            self.busy = False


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


async def send_card(
    interaction: discord.Interaction,
    card: Card,
    *,
    allowed_mentions: discord.AllowedMentions | None = None,
) -> None:
    """카드를 채널에 공개로 보냅니다."""
    await interaction.response.send_message(
        view=card_view(card),
        allowed_mentions=allowed_mentions or discord.AllowedMentions.none(),
    )


async def send_error(interaction: discord.Interaction, message: str) -> None:
    """오류는 본인에게만 보입니다."""
    await interaction.response.send_message(message, ephemeral=True)
