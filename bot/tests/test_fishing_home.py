from types import SimpleNamespace
from unittest.mock import AsyncMock

import discord
from sale_status import sale_status

from azit_bot.fishing_api import Dex, Spot, Spots, Storage, Today
from azit_bot.fishing_home import FishingHomeView, HomeData

OWNER = SimpleNamespace(
    id=1,
    display_name="시우",
    display_avatar=SimpleNamespace(
        with_size=lambda size: SimpleNamespace(url="https://cdn.example.com/a.png")
    ),
)


def data(*spots: tuple[str, bool]) -> HomeData:
    storage = Storage(
        level=1,
        name="양동이",
        capacity=30,
        held=14,
        next_upgrade_cost=None,
        rod_level=3,
        next_enhance=None,
        sale=sale_status(),
        sell_all_value=0,
        sell_all_parts=[],
        stacks=[],
    )
    return HomeData(
        storage=storage,
        dex=Dex(discovered=21, total=65, entries=[]),
        today=Today(species=None, bonus=0),
        spots=Spots(spots=[Spot(key=k, name=k, unlock_cost=0, unlocked=u) for k, u in spots]),
    )


def cog(**extra: object) -> SimpleNamespace:
    return SimpleNamespace(money=lambda amount: f"{amount:,}톨", **extra)


def texts(view: discord.ui.LayoutView) -> list[str]:
    return [i.content for i in view.walk_children() if isinstance(i, discord.ui.TextDisplay)]


def labels(view: discord.ui.LayoutView) -> list[str | None]:
    return [i.label for i in view.walk_children() if isinstance(i, discord.ui.Button)]


async def test_home_summarizes_and_links_fishing_screens() -> None:
    view = FishingHomeView(cog(), OWNER, data(("river", True), ("sea", False)))  # type: ignore[arg-type]

    assert "낚싯대 +3 · 양동이 14/30마리 · 도감 21/65" in texts(view)
    assert labels(view) == ["던지기", "낚시터", "보관함", "도감", "수족관"]
    assert view.spot == "river"


async def test_home_lets_you_pick_among_unlocked_spots() -> None:
    view = FishingHomeView(cog(), OWNER, data(("river", True), ("lake", True)), "lake")  # type: ignore[arg-type]

    selects = [i for i in view.walk_children() if isinstance(i, discord.ui.Select)]
    assert [o.value for o in selects[0].options] == ["river", "lake"]
    assert selects[0].options[1].default


async def test_cast_turns_home_into_the_cast_card() -> None:
    run_cast = AsyncMock(return_value=True)
    view = FishingHomeView(cog(run_cast=run_cast), OWNER, data(("river", True)))  # type: ignore[arg-type]
    click = SimpleNamespace(id=9)

    await view.cast(click)  # type: ignore[arg-type]

    run_cast.assert_awaited_once_with(click, "river", mode="edit")
    assert view.is_finished()
