from types import SimpleNamespace
from unittest.mock import AsyncMock

import discord

from azit_bot.ui import (
    ACCENT_DANGER,
    NOT_YOURS_MESSAGE,
    Card,
    OwnedLayoutView,
    card_view,
    container,
)


def texts(box: discord.ui.Container) -> list[str]:
    return [item.content for item in box.children if isinstance(item, discord.ui.TextDisplay)]


async def test_container_puts_title_body_and_footer_in_order() -> None:
    box = container(Card("제목", "본문", ACCENT_DANGER, "꼬리말"))

    assert texts(box) == ["### 제목", "본문", "-# 꼬리말"]
    assert box.accent_colour == ACCENT_DANGER
    assert any(isinstance(item, discord.ui.Separator) for item in box.children)


async def test_container_skips_empty_parts() -> None:
    box = container(Card("제목"))

    assert texts(box) == ["### 제목"]
    assert not any(isinstance(item, discord.ui.Separator) for item in box.children)


async def test_card_view_has_one_container() -> None:
    view = card_view(Card("제목", "본문"))

    assert [type(item) for item in view.children] == [discord.ui.Container]


def interaction(user_id: int) -> SimpleNamespace:
    response = SimpleNamespace(send_message=AsyncMock())
    return SimpleNamespace(user=SimpleNamespace(id=user_id), response=response)


async def test_owned_view_lets_owner_through() -> None:
    owner = interaction(1)

    assert await OwnedLayoutView(1).interaction_check(owner)  # type: ignore[arg-type]
    owner.response.send_message.assert_not_called()


async def test_owned_view_turns_others_away_privately() -> None:
    other = interaction(2)

    assert not await OwnedLayoutView(1).interaction_check(other)  # type: ignore[arg-type]
    other.response.send_message.assert_awaited_once_with(NOT_YOURS_MESSAGE, ephemeral=True)


async def test_container_puts_header_and_title_beside_thumbnail() -> None:
    box = container(
        Card("제목", "본문", header="🎣 <@1>님의 낚시", thumbnail="https://example.com/a.png")
    )

    section = box.children[0]
    assert isinstance(section, discord.ui.Section)
    assert [item.content for item in section.children] == ["🎣 <@1>님의 낚시", "### 제목"]
    assert isinstance(section.accessory, discord.ui.Thumbnail)
    assert texts(box) == ["본문"]


async def test_container_without_thumbnail_keeps_header_on_top() -> None:
    box = container(Card("제목", header="머리"))

    assert texts(box) == ["머리", "### 제목"]
