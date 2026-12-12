from datetime import UTC, datetime
from types import SimpleNamespace
from unittest.mock import AsyncMock

import discord

from azit_bot.fishing import CastView, ResultView, StorageView
from azit_bot.fishing_api import Cast, CaughtFish, Reel, Sale, Species, Stack, Storage
from azit_bot.ui import ACCENT_SUCCESS, ACCENT_WATER

ANGLER = SimpleNamespace(id=1, display_name="시우")


def cog() -> SimpleNamespace:
    return SimpleNamespace(money=lambda amount: f"{amount:,}톨", fishing=SimpleNamespace())


def cast() -> Cast:
    return Cast(
        cast_id="c1",
        spot_name="강",
        rod_level=2,
        rod_granted=False,
        wait_ms=1000,
        bite_at=datetime(2026, 12, 12, tzinfo=UTC),
        duel_id=None,
    )


def caught_reel() -> Reel:
    species = Species(
        id=7,
        name="잉어",
        description="",
        grade="rare",
        spot="river",
        min_length=100,
        max_length=500,
        is_variant=False,
        is_junk=False,
    )
    fish = CaughtFish(
        species=species,
        length=123,
        value=50,
        first_catch=False,
        personal_record=False,
        server_record=False,
        first_catch_bonus=0,
        todays_fish_bonus=0,
        announce=False,
    )
    return Reel(outcome="caught", fish=fish, bottle=None, duel_id=None, balance=None)


def buttons(view: discord.ui.LayoutView) -> list[discord.ui.Button]:
    return [item for item in view.walk_children() if isinstance(item, discord.ui.Button)]


def accent(view: discord.ui.LayoutView) -> discord.Colour | None:
    box = view.children[0]
    assert isinstance(box, discord.ui.Container)
    return box.accent_colour


async def test_cast_view_turns_button_green_on_bite() -> None:
    view = CastView(cog(), ANGLER, cast(), None)  # type: ignore[arg-type]
    view.message = SimpleNamespace(edit=AsyncMock())  # type: ignore[assignment]

    [before] = buttons(view)
    assert before.style is discord.ButtonStyle.secondary
    assert accent(view) == ACCENT_WATER

    await view.show_bite()

    [after] = buttons(view)
    assert after.style is discord.ButtonStyle.success
    assert after.label == "챔질!"
    assert accent(view) == ACCENT_SUCCESS
    view.message.edit.assert_awaited_once_with(view=view)  # type: ignore[attr-defined]


async def test_result_view_offers_sell_and_aquarium_for_a_catch() -> None:
    view = ResultView(cog(), ANGLER, cast(), None, caught_reel())  # type: ignore[arg-type]

    assert [b.label for b in buttons(view)] == ["다시 던지기", "팔기", "수족관에 넣기"]


async def test_result_view_only_offers_recast_for_a_miss() -> None:
    missed = Reel(outcome="missed", fish=None, bottle=None, duel_id=None, balance=None)
    view = ResultView(cog(), ANGLER, cast(), None, missed)  # type: ignore[arg-type]

    assert [b.label for b in buttons(view)] == ["다시 던지기"]


async def test_result_view_drops_fish_buttons_after_settling() -> None:
    view = ResultView(cog(), ANGLER, cast(), None, caught_reel())  # type: ignore[arg-type]
    interaction = SimpleNamespace(response=SimpleNamespace(edit_message=AsyncMock()))

    await view.settle(interaction, "💰 팔았습니다.")  # type: ignore[arg-type]

    assert [b.label for b in buttons(view)] == ["다시 던지기"]
    texts = [i.content for i in view.walk_children() if isinstance(i, discord.ui.TextDisplay)]
    assert "💰 팔았습니다." in texts


async def test_result_view_hides_buttons_on_timeout() -> None:
    view = ResultView(cog(), ANGLER, cast(), None, caught_reel())  # type: ignore[arg-type]
    view.message = SimpleNamespace(edit=AsyncMock())  # type: ignore[assignment]

    await view.on_timeout()

    assert buttons(view) == []
    view.message.edit.assert_awaited_once()  # type: ignore[attr-defined]


def storage(stacks: int = 2) -> Storage:
    rows = [
        Stack(species=caught_reel().fish.species, length=100 + i, quantity=3, value=10)  # type: ignore[union-attr]
        for i in range(stacks)
    ]
    return Storage(
        level=1,
        name="나무 상자",
        capacity=50,
        held=3 * stacks,
        next_upgrade_cost=1000,
        rod_level=1,
        next_enhance=None,
        stacks=rows,
    )


def storage_cog(sell: AsyncMock) -> SimpleNamespace:
    fishing = SimpleNamespace(sell=sell, storage=AsyncMock(return_value=storage(0)))
    return SimpleNamespace(
        money=lambda amount: f"{amount:,}톨",
        fishing=fishing,
        currency=SimpleNamespace(refresh=AsyncMock()),
    )


async def test_storage_view_lists_stacks_in_a_select() -> None:
    view = StorageView(storage_cog(AsyncMock()), ANGLER, storage())  # type: ignore[arg-type]

    [select] = [i for i in view.walk_children() if isinstance(i, discord.ui.Select)]
    assert select.max_values == 2
    assert [b.label for b in buttons(view)] == [
        "전부 팔기",
        "보관함 업그레이드 1,000톨",
        "낚싯대 강화",
    ]
    assert buttons(view)[2].disabled


async def test_storage_view_asks_before_selling_everything() -> None:
    view = StorageView(storage_cog(AsyncMock()), ANGLER, storage())  # type: ignore[arg-type]
    interaction = SimpleNamespace(response=SimpleNamespace(edit_message=AsyncMock()))

    await view.ask_sell_all(interaction)  # type: ignore[arg-type]

    assert [b.label for b in buttons(view)] == ["정말 전부 팔기", "취소"]


async def test_storage_view_sells_each_selected_stack_whole() -> None:
    sale = Sale(sold=3, raw=30, payout=30, balance=60, sold_today=30)
    sell = AsyncMock(return_value=sale)
    view = StorageView(storage_cog(sell), ANGLER, storage())  # type: ignore[arg-type]
    interaction = SimpleNamespace(id=99)

    note = await view.sell_stacks(interaction, ["7:100", "7:101"])  # type: ignore[arg-type]

    assert [call.args[1] for call in sell.await_args_list] == ["99-0", "99-1"]
    assert sell.await_args_list[0].args[2]["quantity"] == 3
    assert note == "💰 물고기 6마리를 60톨에 팔았습니다. (잔액: 60톨)"
