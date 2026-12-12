from datetime import UTC, datetime
from types import SimpleNamespace
from unittest.mock import AsyncMock

import discord

from azit_bot.fishing_api import (
    Aquarium,
    AquariumFish,
    Cast,
    CaughtFish,
    Dex,
    DexEntry,
    Reel,
    Sale,
    Species,
    Spot,
    Spots,
    Stack,
    Storage,
)
from azit_bot.fishing_views import (
    AquariumView,
    CastView,
    DexView,
    LetterModal,
    ResultView,
    SpotsView,
    StorageView,
)
from azit_bot.ui import ACCENT_SUCCESS, ACCENT_WATER, BUSY_MESSAGE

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
    fishing = SimpleNamespace(sell=sell, storage=AsyncMock(return_value=storage()))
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


def plain_cog() -> SimpleNamespace:
    return SimpleNamespace(money=lambda amount: f"{amount:,}톨", fishing=SimpleNamespace())


def dex(count: int) -> Dex:
    base = caught_reel().fish.species  # type: ignore[union-attr]
    entries = [
        DexEntry(
            species=base.model_copy(update={"id": i, "grade": "rare" if i % 2 else "common"}),
            caught_count=0,
            max_length=None,
            first_caught_at=None,
            server_count=0,
            first_discoverer=None,
        )
        for i in range(count)
    ]
    return Dex(discovered=0, total=count, entries=entries)


async def test_dex_view_turns_pages() -> None:
    view = DexView(plain_cog(), ANGLER, dex(25))  # type: ignore[arg-type]
    interaction = SimpleNamespace(response=SimpleNamespace(edit_message=AsyncMock()))

    prev, label, after = buttons(view)
    assert prev.disabled and label.label == "1/3" and not after.disabled

    await view.turn(1)(interaction)  # type: ignore[arg-type]
    await view.turn(1)(interaction)  # type: ignore[arg-type]

    prev, label, after = buttons(view)
    assert not prev.disabled and label.label == "3/3" and after.disabled


async def test_dex_view_grade_filter_resets_page() -> None:
    view = DexView(plain_cog(), ANGLER, dex(25))  # type: ignore[arg-type]
    view.page = 2
    view.grade = "rare"
    view.page = 0
    view.render()

    assert buttons(view)[1].label == "1/2"
    assert "희귀" in (view.card().footer or "")


async def test_spots_view_offers_fishing_or_unlocking() -> None:
    spots = Spots(
        spots=[
            Spot(key="river", name="강", unlock_cost=0, unlocked=True),
            Spot(key="sea", name="바다", unlock_cost=500, unlocked=False),
        ]
    )
    view = SpotsView(plain_cog(), ANGLER, spots)  # type: ignore[arg-type]

    sections = [i for i in view.walk_children() if isinstance(i, discord.ui.Section)]
    assert [s.accessory.label for s in sections] == ["여기서 낚시", "열기"]  # type: ignore[attr-defined]


async def test_aquarium_view_lists_fish_to_take_out() -> None:
    base = caught_reel().fish.species  # type: ignore[union-attr]
    aquarium = Aquarium(
        level=1,
        slots=3,
        next_expand_cost=None,
        fish=[AquariumFish(id=5, species=base, length=1234, placed_at="2026-12-12T00:00:00Z")],
    )
    view = AquariumView(plain_cog(), ANGLER, aquarium)  # type: ignore[arg-type]

    [select] = [i for i in view.walk_children() if isinstance(i, discord.ui.Select)]
    assert [o.value for o in select.options] == ["5"]
    assert "1.23m" in select.options[0].label
    [expand] = buttons(view)
    assert expand.disabled


async def test_letter_modal_passes_text_to_cog() -> None:
    cog = SimpleNamespace(throw_letter=AsyncMock())
    modal = LetterModal(cog)  # type: ignore[arg-type]
    text_input = modal.body.component
    assert isinstance(text_input, discord.ui.TextInput)
    assert text_input.style == discord.TextStyle.paragraph
    text_input._value = "안녕"  # 사용자가 입력한 값을 흉내 냅니다.

    await modal.on_submit(SimpleNamespace())  # type: ignore[arg-type]

    cog.throw_letter.assert_awaited_once()
    assert cog.throw_letter.await_args.args[1] == "안녕"


async def test_cast_view_skips_bite_after_reeling() -> None:
    view = CastView(cog(), ANGLER, cast(), None)  # type: ignore[arg-type]
    view.message = SimpleNamespace(edit=AsyncMock())  # type: ignore[assignment]
    view.stop()

    assert not await view.show_bite()
    view.message.edit.assert_not_called()  # type: ignore[attr-defined]


async def test_result_view_rejects_clicks_while_busy() -> None:
    view = ResultView(cog(), ANGLER, cast(), None, caught_reel())  # type: ignore[arg-type]
    owner = SimpleNamespace(
        user=SimpleNamespace(id=ANGLER.id), response=SimpleNamespace(send_message=AsyncMock())
    )
    view.busy = True

    assert not await view.interaction_check(owner)  # type: ignore[arg-type]
    owner.response.send_message.assert_awaited_once_with(BUSY_MESSAGE, ephemeral=True)


async def test_result_view_restores_recast_when_cast_fails() -> None:
    failing = cog()
    failing.run_cast = AsyncMock(return_value=False)
    view = ResultView(failing, ANGLER, cast(), None, caught_reel())  # type: ignore[arg-type]
    interaction = SimpleNamespace(
        response=SimpleNamespace(edit_message=AsyncMock()), edit_original_response=AsyncMock()
    )

    await view.recast(interaction)  # type: ignore[arg-type]

    assert not buttons(view)[0].disabled
    assert not view.busy
    interaction.edit_original_response.assert_awaited_once()
