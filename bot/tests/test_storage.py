from types import SimpleNamespace

from sale_status import full, sale_status

from azit_bot.api import InventoryEntry, ItemInfo
from azit_bot.fishing_api import SalePart, Species, Stack, Storage
from azit_bot.storage_text import (
    GROUP_PAGE_SIZE,
    arrange,
    fish_summary,
    format_items,
    group_card,
    group_line,
    group_stacks,
    page_count,
    storage_card,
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

    assert line == "🐡 **방어 [영웅]** 3마리 · 45.0cm~72.0cm · 지금 팔면 1,800톨~2,400톨"


def test_storage_card_pages_and_summarizes() -> None:
    many = [stack(species(i, f"물고기{i}"), 100) for i in range(GROUP_PAGE_SIZE + 3)]
    groups = arrange(group_stacks(many), "all", "value")

    card = storage_card(storage(many), groups, money, "시우", page=1)

    assert page_count(groups) == 2
    assert card.body is not None
    assert card.body.count("· 지금 팔면") == 3
    assert "💰 **지금 전부 팔면 6,660톨**" in card.body
    assert "📊 오늘 판매 **0톨**" in card.body
    assert "넘게 팔아서" not in card.body
    assert card.footer == "전체 · 2/2쪽 · 13종"


def test_group_card_lists_each_length() -> None:
    [yellowtail] = [g for g in group_stacks(stacks()) if g.species.id == 1]

    card = group_card(yellowtail, money)

    assert card.body == (
        "72.0cm 2마리 · 가치 2,400톨 · 지금 팔면 **2,400톨**\n"
        "45.0cm 1마리 · 가치 1,800톨 · 지금 팔면 **1,800톨**"
    )


def test_inventory_hides_fish_and_shows_rod_level() -> None:
    def entry(item_id: int, key: str, name: str, quantity: int, variant: int = 0) -> InventoryEntry:
        info = ItemInfo(
            id=item_id, key=key, name=name, description="", max_stack=None, is_active=True
        )
        return InventoryEntry(item=info, variant=variant, quantity=quantity)

    entries = [
        entry(9, "fishing_rod", "낚싯대", 1, variant=3),
        entry(1, "fish_1", "방어", 1, variant=450),
        entry(5, "bait", "미끼", 1200),
    ]

    assert format_items(entries, {1}) == "🎣 낚싯대 **+3**\n- 미끼 1,200개"
    assert format_items([], set()) == "가진 아이템이 없습니다."
    assert fish_summary(storage(), money) == (
        "🧺 물고기 **14마리** (3종) · 지금 전부 팔면 **6,660톨**"
    )
    assert fish_summary(storage([]), money) == "🧺 아이스박스: 비어 있음"


def test_storage_card_explains_discount_for_selling_everything() -> None:
    discounted = storage().model_copy(
        update={
            "sale": sale_status(7_000, 5_000),
            "sell_all_value": 3330,
            "sell_all_parts": [SalePart(raw=6660, bps=5_000)],
        }
    )
    groups = arrange(group_stacks(discounted.stacks), "all", "value")

    body = storage_card(discounted, groups, money, "시우").body

    assert body is not None
    assert (
        "💰 **지금 전부 팔면 3,330톨**\n-# 가치 6,660톨 · 오늘 6,000톨 넘게 팔아서 50%만 받아요"
        in body
    )
