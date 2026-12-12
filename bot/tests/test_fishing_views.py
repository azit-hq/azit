from datetime import UTC, datetime
from types import SimpleNamespace
from unittest.mock import AsyncMock

import discord
from sale_status import full, sale_status

from azit_bot.fishing_api import (
    Aquarium,
    AquariumFish,
    Cast,
    CaughtFish,
    Dex,
    DexEntry,
    Duel,
    LatestDuel,
    Reel,
    Sale,
    SalePart,
    SellPreview,
    Species,
    Spot,
    Spots,
)
from azit_bot.fishing_views import (
    AquariumView,
    CastView,
    DexView,
    LetterModal,
    ResultView,
    SpotsView,
)
from azit_bot.ui import ACCENT_SUCCESS, ACCENT_WATER, BUSY_MESSAGE

AVATAR = "https://cdn.example.com/avatar.png"
ANGLER = SimpleNamespace(
    id=1,
    display_name="시우",
    display_avatar=SimpleNamespace(with_size=lambda size: SimpleNamespace(url=AVATAR)),
)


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
        sale_value=50,
        sale_parts=full(50),
        announce=False,
    )
    return Reel(
        sale=sale_status(), outcome="caught", fish=fish, bottle=None, duel_id=None, balance=None
    )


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
    before_id = before.custom_id
    assert before.style is discord.ButtonStyle.secondary
    assert accent(view) == ACCENT_WATER

    await view.show_bite()

    [after] = buttons(view)
    assert after.style is discord.ButtonStyle.success
    assert after.label == "챔질!"
    # 입질 순간에 옛 버튼을 눌러도 같은 ID라 챔질로 받습니다.
    assert after.custom_id == before_id
    assert accent(view) == ACCENT_SUCCESS
    view.message.edit.assert_awaited_once_with(view=view)  # type: ignore[attr-defined]


async def test_fishing_cards_show_whose_line_it_is() -> None:
    cast_view = CastView(cog(), ANGLER, cast(), None)  # type: ignore[arg-type]
    result_view = ResultView(cog(), ANGLER, cast(), None, caught_reel())  # type: ignore[arg-type]

    for view in (cast_view, result_view):
        box = view.children[0]
        assert isinstance(box, discord.ui.Container)
        section = box.children[0]
        assert isinstance(section, discord.ui.Section)
        assert section.children[0].content.startswith("🎣 <@1>님의 낚시 · 강")
        assert isinstance(section.accessory, discord.ui.Thumbnail)
        assert section.accessory.media.url == AVATAR


async def test_result_view_offers_sell_and_aquarium_for_a_catch() -> None:
    view = ResultView(cog(), ANGLER, cast(), None, caught_reel())  # type: ignore[arg-type]

    assert [b.label for b in buttons(view)] == [
        "다시 던지기",
        "팔기",
        "수족관에 넣기",
        "확률",
        "낚시 홈",
    ]


async def test_result_view_only_offers_recast_for_a_miss() -> None:
    missed = Reel(
        sale=sale_status(), outcome="missed", fish=None, bottle=None, duel_id=None, balance=None
    )
    view = ResultView(cog(), ANGLER, cast(), None, missed)  # type: ignore[arg-type]

    assert [b.label for b in buttons(view)] == ["다시 던지기", "확률", "낚시 홈"]


async def test_result_view_drops_fish_buttons_after_settling() -> None:
    view = ResultView(cog(), ANGLER, cast(), None, caught_reel())  # type: ignore[arg-type]
    interaction = SimpleNamespace(response=SimpleNamespace(edit_message=AsyncMock()))

    await view.settle(interaction, "💰 팔았습니다.")  # type: ignore[arg-type]

    assert [b.label for b in buttons(view)] == ["다시 던지기", "확률", "낚시 홈"]
    texts = [i.content for i in view.walk_children() if isinstance(i, discord.ui.TextDisplay)]
    assert "💰 팔았습니다." in texts


async def test_result_view_hides_buttons_on_timeout() -> None:
    view = ResultView(cog(), ANGLER, cast(), None, caught_reel())  # type: ignore[arg-type]
    view.message = SimpleNamespace(edit=AsyncMock())  # type: ignore[assignment]

    await view.on_timeout()

    assert buttons(view) == []
    view.message.edit.assert_awaited_once()  # type: ignore[attr-defined]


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

    prev, label, after = buttons(view)[:3]
    assert prev.disabled and label.label == "1/3" and not after.disabled

    await view.turn(1)(interaction)  # type: ignore[arg-type]
    await view.turn(1)(interaction)  # type: ignore[arg-type]

    prev, label, after = buttons(view)[:3]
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
    expand = buttons(view)[0]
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


def notable_reel() -> Reel:
    reel = caught_reel()
    assert reel.fish is not None
    return reel.model_copy(update={"fish": reel.fish.model_copy(update={"server_record": True})})


async def test_result_view_recasts_on_the_same_card() -> None:
    recasting = cog()
    recasting.run_cast = AsyncMock(return_value=True)
    view = ResultView(recasting, ANGLER, cast(), None, caught_reel())  # type: ignore[arg-type]
    view.fate = "50톨에 팔았음"
    interaction = SimpleNamespace(response=SimpleNamespace(edit_message=AsyncMock()))

    await view.recast(interaction)  # type: ignore[arg-type]

    recasting.run_cast.assert_awaited_once_with(
        interaction, None, mode="edit", recap="🐠 잉어 12.3cm → 50톨에 팔았음"
    )
    interaction.response.edit_message.assert_not_awaited()
    assert view.is_finished()


async def test_result_view_recap_for_kept_and_missed() -> None:
    kept = ResultView(cog(), ANGLER, cast(), None, caught_reel())  # type: ignore[arg-type]
    missed = Reel(
        sale=sale_status(), outcome="missed", fish=None, bottle=None, duel_id=None, balance=None
    )

    assert kept.recap() == "🐠 잉어 12.3cm → 보관함에 넣음"
    assert ResultView(cog(), ANGLER, cast(), None, missed).recap() == "🫧 놓침"  # type: ignore[arg-type]


async def test_result_view_keeps_notable_card_and_casts_anew() -> None:
    recasting = cog()
    recasting.run_cast = AsyncMock(return_value=True)
    view = ResultView(recasting, ANGLER, cast(), None, notable_reel())  # type: ignore[arg-type]
    interaction = SimpleNamespace(response=SimpleNamespace(edit_message=AsyncMock()))

    await view.recast(interaction)  # type: ignore[arg-type]

    recasting.run_cast.assert_awaited_once_with(interaction, None, mode="followup")
    assert buttons(view)[0].disabled


async def test_result_view_restores_recast_when_cast_fails() -> None:
    failing = cog()
    failing.run_cast = AsyncMock(return_value=False)
    view = ResultView(failing, ANGLER, cast(), None, notable_reel())  # type: ignore[arg-type]
    interaction = SimpleNamespace(
        response=SimpleNamespace(edit_message=AsyncMock()), edit_original_response=AsyncMock()
    )

    await view.recast(interaction)  # type: ignore[arg-type]

    assert not buttons(view)[0].disabled
    assert not view.busy
    interaction.edit_original_response.assert_awaited_once()


async def test_cast_view_shows_recap_line() -> None:
    view = CastView(cog(), ANGLER, cast(), None, "🫧 놓침")  # type: ignore[arg-type]

    texts = [i.content for i in view.walk_children() if isinstance(i, discord.ui.TextDisplay)]
    assert "-# 직전: 🫧 놓침" in texts


def preview(payout: int, parts: list[SalePart]) -> SellPreview:
    raw = sum(part.raw for part in parts)
    return SellPreview(raw=raw, payout=payout, parts=parts, sale=sale_status(7000, 5_000))


async def test_result_view_asks_again_when_sale_is_discounted() -> None:
    selling = cog()
    selling.fishing = SimpleNamespace(
        preview_sell=AsyncMock(return_value=preview(25, [SalePart(raw=50, bps=5_000)])),
        sell=AsyncMock(),
    )
    view = ResultView(selling, ANGLER, cast(), None, caught_reel())  # type: ignore[arg-type]
    interaction = SimpleNamespace(id=5, response=SimpleNamespace(edit_message=AsyncMock()))

    await view.sell(interaction)  # type: ignore[arg-type]

    selling.fishing.sell.assert_not_awaited()
    assert [b.label for b in buttons(view)] == ["그래도 팔기 25톨", "취소"]
    texts = [i.content for i in view.walk_children() if isinstance(i, discord.ui.TextDisplay)]
    assert any("지금 팔면 **25톨**만 받아요" in t and "6,000톨 넘게 팔아서" in t for t in texts)

    await view.cancel_sell(interaction)  # type: ignore[arg-type]

    assert [b.label for b in buttons(view)] == [
        "다시 던지기",
        "팔기",
        "수족관에 넣기",
        "확률",
        "낚시 홈",
    ]


async def test_result_view_sells_at_once_when_price_is_full() -> None:
    sale = Sale(sold=1, raw=50, payout=50, balance=150, parts=full(50), sale=sale_status(50))
    selling = cog()
    selling.currency = SimpleNamespace(refresh=AsyncMock())
    selling.fishing = SimpleNamespace(
        preview_sell=AsyncMock(return_value=preview(50, full(50))),
        sell=AsyncMock(return_value=sale),
    )
    view = ResultView(selling, ANGLER, cast(), None, caught_reel())  # type: ignore[arg-type]
    interaction = SimpleNamespace(id=5, response=SimpleNamespace(edit_message=AsyncMock()))

    await view.sell(interaction)  # type: ignore[arg-type]

    selling.fishing.sell.assert_awaited_once()
    assert [b.label for b in buttons(view)] == ["다시 던지기", "확률", "낚시 홈"]


def finished_duel() -> Duel:
    return Duel(
        id="d1",
        challenger_id="1",
        opponent_id="2",
        stake=100,
        casts=3,
        status="settled",
        challenger_score=900,
        opponent_score=300,
        challenger_casts=3,
        opponent_casts=3,
        winner_id="1",
        accept_by=datetime(2026, 12, 12, tzinfo=UTC),
        ends_at=datetime(2026, 12, 12, 0, 30, tzinfo=UTC),
    )


async def test_cast_view_announces_duel_result_after_last_reel() -> None:
    dueling = cog()
    reel = caught_reel().model_copy(update={"duel_id": "d1"})
    dueling.fishing = SimpleNamespace(
        reel=AsyncMock(return_value=reel),
        latest_duel=AsyncMock(return_value=LatestDuel(duel=finished_duel())),
    )
    dueling.currency = SimpleNamespace(refresh=AsyncMock())
    view = CastView(dueling, ANGLER, cast(), None)  # type: ignore[arg-type]
    view.followup = SimpleNamespace(send=AsyncMock())  # type: ignore[assignment]
    interaction = SimpleNamespace(
        id=9, message=None, response=SimpleNamespace(edit_message=AsyncMock())
    )

    await view.reel(interaction)  # type: ignore[arg-type]

    result = interaction.response.edit_message.await_args.kwargs["view"]
    assert isinstance(result, ResultView)
    assert "⚔️ 대결 3/3번째 · 나 **900톨** vs <@2> **300톨** (3/3번)" in (result.card.body or "")
    view.followup.send.assert_awaited_once()  # type: ignore[attr-defined]
    mentions = view.followup.send.await_args.kwargs["allowed_mentions"]  # type: ignore[attr-defined]
    assert {user.id for user in mentions.users} == {1, 2}
