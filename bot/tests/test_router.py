import re
from unittest.mock import AsyncMock

import discord
import pytest
from fakes import deps, interaction

from azit_bot.router import AzitItem, Key, Router, button


def test_key_round_trips() -> None:
    key = Key("fish", "sell", 123456789012345678, "sp=1.250")

    assert Key.decode(key.encode()) == key


def test_key_without_owner() -> None:
    key = Key("duel", "cast", None, "d=41")

    assert key.encode() == "az1:duel:cast:-:d=41"
    assert Key.decode(key.encode()) == key


def test_old_custom_ids_are_not_ours() -> None:
    assert Key.decode("azit:open:wallet") is None
    assert Key.decode("az2:wal:home:1:") is None


def test_too_long_custom_id_is_refused() -> None:
    with pytest.raises(ValueError):
        Key("wal", "home", 1, "x" * 100).encode()


@pytest.fixture
def handler() -> AsyncMock:
    mock = AsyncMock()
    Router.handlers[("test", "go")] = mock
    Router.deps = deps()
    yield mock
    del Router.handlers[("test", "go")]
    Router.busy.clear()


async def test_owner_press_reaches_handler(handler: AsyncMock) -> None:
    i = interaction(1)

    await Router.dispatch(i, Key("test", "go", 1, "x"), ["v"])  # type: ignore[arg-type]

    press = handler.await_args.args[0]
    assert press.arg == "x"
    assert press.values == ["v"]


async def test_others_press_is_silently_ignored(handler: AsyncMock) -> None:
    i = interaction(2)

    await Router.dispatch(i, Key("test", "go", 1), [])  # type: ignore[arg-type]

    handler.assert_not_called()
    i.response.defer.assert_awaited_once()
    i.response.send_message.assert_not_called()


async def test_anyone_can_press_ownerless_buttons(handler: AsyncMock) -> None:
    await Router.dispatch(interaction(2), Key("test", "go", None), [])  # type: ignore[arg-type]

    handler.assert_awaited_once()


async def test_double_press_is_ignored_while_busy(handler: AsyncMock) -> None:
    Router.busy.add(1)
    i = interaction(1)

    await Router.dispatch(i, Key("test", "go", 1), [])  # type: ignore[arg-type]

    handler.assert_not_called()
    i.response.defer.assert_awaited_once()


async def test_busy_is_released_after_an_error(handler: AsyncMock) -> None:
    handler.side_effect = RuntimeError
    with pytest.raises(RuntimeError):
        await Router.dispatch(interaction(1), Key("test", "go", 1), [])  # type: ignore[arg-type]

    assert 1 not in Router.busy


async def test_dynamic_item_rebuilds_from_custom_id() -> None:
    item = button(Key("wal", "home", 1), "지갑")
    match = re.fullmatch(AzitItem.__discord_ui_compiled_template__, item.custom_id)
    assert match is not None

    restored = await AzitItem.from_custom_id(None, item.item, match)  # type: ignore[arg-type]

    assert isinstance(restored.item, discord.ui.Button)
    assert restored.custom_id == "az1:wal:home:1:"
