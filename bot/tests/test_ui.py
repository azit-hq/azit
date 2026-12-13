from types import SimpleNamespace
from unittest.mock import AsyncMock

import discord
import pytest

from azit_bot.router import Key, button
from azit_bot.ui import (
    ACCENT_DANGER,
    EXPIRED_MESSAGE,
    Card,
    Screen,
    answer_unhandled,
    card_view,
    container,
    row,
    tab_bar,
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


def component_click(done: bool) -> SimpleNamespace:
    response = SimpleNamespace(send_message=AsyncMock(), is_done=lambda: done)
    return SimpleNamespace(type=discord.InteractionType.component, response=response)


async def test_unanswered_click_gets_a_notice_instead_of_failing() -> None:
    click = component_click(done=False)

    await answer_unhandled(click, grace=0)  # type: ignore[arg-type]

    click.response.send_message.assert_awaited_once_with(EXPIRED_MESSAGE, ephemeral=True)


async def test_answered_click_is_left_alone() -> None:
    click = component_click(done=True)

    await answer_unhandled(click, grace=0)  # type: ignore[arg-type]

    click.response.send_message.assert_not_called()


def test_screen_rejects_duplicate_custom_ids() -> None:
    screen = Screen(
        tag="<@1>",
        accent=ACCENT_DANGER,
        title="제목",
        tabs=tab_bar("wal", 1, {"home": ("지갑", "💰")}, ""),
        actions=(row(button(Key("wal", "home", 1), "취소")),),
    )

    with pytest.raises(ValueError, match="duplicate custom_id"):
        screen.view()
