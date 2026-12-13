from types import SimpleNamespace

from sale_status import full, sale_status

from azit_bot.fishing_api import Species, Stack, Storage
from azit_bot.storage_text import (
    arrange,
    group_line,
    group_stacks,
)

ANGLER = SimpleNamespace(id=1, display_name="시우")


def money(amount: int) -> str:
    return f"{amount:,}톨"


def species(species_id: int, name: str, grade: str = "common", **extra: object) -> Species:
    return Species.model_validate(
        {
            "id": species_id,
            "name": name,
            "description": "",
            "grade": grade,
            "spot": "river",
            "min_length": 100,
            "max_length": 1000,
            "is_variant": False,
            "is_junk": False,
        }
        | extra
    )


def stack(fish: Species, length: int, quantity: int = 1, value: int = 100) -> Stack:
    return Stack(species=fish, length=length, quantity=quantity, value=value, sale_value=value)


YELLOWTAIL = species(1, "방어", "epic")
CARP = species(2, "붕어", "common")
BOOT = species(3, "장화", "common", is_junk=True)


def stacks() -> list[Stack]:
    return [
        stack(YELLOWTAIL, 450, value=1800),
        stack(CARP, 120, quantity=10, value=60),
        stack(YELLOWTAIL, 720, quantity=2, value=2400),
        stack(BOOT, 300, value=0),
    ]


def storage(rows: list[Stack] | None = None) -> Storage:
    rows = stacks() if rows is None else rows
    return Storage(
        level=1,
        name="아이스박스",
        capacity=80,
        held=sum(s.quantity for s in rows),
        next_upgrade_cost=1000,
        rod_level=3,
        next_enhance=None,
        sale=sale_status(),
        sell_all_value=6660,
        sell_all_parts=full(6660),
        stacks=rows,
    )


def test_groups_same_species_longest_first() -> None:
    groups = {g.species.name: g for g in group_stacks(stacks())}

    yellowtail = groups["방어"]
    assert yellowtail.quantity == 3
    assert [s.length for s in yellowtail.stacks] == [720, 450]
    assert yellowtail.best_value == 2400


def test_arrange_filters_and_sorts() -> None:
    groups = group_stacks(stacks())

    assert [g.species.name for g in arrange(groups, "all", "value")] == ["방어", "붕어", "장화"]
    assert arrange(groups, "all", "count")[0].species.name == "붕어"
    assert [g.species.name for g in arrange(groups, "all", "grade")][-1] == "장화"
    assert [g.species.name for g in arrange(groups, "high", "value")] == ["방어"]
    assert [g.species.name for g in arrange(groups, "low", "value")] == ["붕어"]
    assert [g.species.name for g in arrange(groups, "junk", "value")] == ["장화"]


def test_group_line_shows_count_length_and_sale_range() -> None:
    [yellowtail] = [g for g in group_stacks(stacks()) if g.species.id == 1]

    line = group_line(yellowtail, money)

    assert line == "🟣 **방어** · 3마리\n-# └ 45.0cm~72.0cm · 지금 팔면 1,800톨~2,400톨"
