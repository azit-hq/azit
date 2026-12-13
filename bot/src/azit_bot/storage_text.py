from dataclasses import dataclass

from azit_bot.api import InventoryEntry
from azit_bot.fishing_api import Grade, Species, Stack
from azit_bot.fishing_text import (
    Money,
    fish_title,
    format_length,
    stack_emoji,
)

GROUP_PAGE_SIZE = 10
GRADE_ORDER: dict[Grade, int] = {
    "common": 0,
    "uncommon": 1,
    "rare": 2,
    "epic": 3,
    "legendary": 4,
    "mythic": 5,
}
# 보관함 등급 필터: key → (이름, 포함할 등급). 빈 집합은 잡동사니만 뜻합니다.
FILTERS: dict[str, tuple[str, frozenset[Grade] | None]] = {
    "all": ("전체", None),
    "high": ("희귀 이상", frozenset({"rare", "epic", "legendary", "mythic"})),
    "low": ("일반·고급", frozenset({"common", "uncommon"})),
    "junk": ("잡동사니", frozenset()),
}
ROD_ITEM_KEY = "fishing_rod"


@dataclass(frozen=True)
class FishGroup:
    """보관함에서 같은 어종을 길이와 상관없이 묶은 것"""

    species: Species
    # 긴 것부터
    stacks: tuple[Stack, ...]

    @property
    def quantity(self) -> int:
        return sum(s.quantity for s in self.stacks)

    @property
    def longest(self) -> Stack:
        return self.stacks[0]

    @property
    def shortest(self) -> Stack:
        return self.stacks[-1]

    @property
    def best_value(self) -> int:
        return max(s.value for s in self.stacks)


def group_stacks(stacks: list[Stack]) -> list[FishGroup]:
    """묶음을 어종별로 모읍니다."""
    by_species: dict[int, list[Stack]] = {}
    for stack in stacks:
        by_species.setdefault(stack.species.id, []).append(stack)
    return [
        FishGroup(group[0].species, tuple(sorted(group, key=lambda s: -s.length)))
        for group in by_species.values()
    ]


def arrange(groups: list[FishGroup], filter_key: str, sort_key: str) -> list[FishGroup]:
    """필터에 맞는 묶음만 골라 정렬합니다."""
    _, grades = FILTERS.get(filter_key, FILTERS["all"])
    picked = [g for g in groups if _matches(g.species, grades)]
    if sort_key == "grade":
        return sorted(picked, key=lambda g: (-_grade_rank(g.species), -g.best_value))
    if sort_key == "length":
        return sorted(picked, key=lambda g: (-g.longest.length, g.species.name))
    if sort_key == "count":
        return sorted(picked, key=lambda g: (-g.quantity, g.species.name))
    return sorted(picked, key=lambda g: (-g.best_value, g.species.name))


def page_count(groups: list[FishGroup]) -> int:
    return max(1, -(-len(groups) // GROUP_PAGE_SIZE))


def page_of(groups: list[FishGroup], page: int) -> list[FishGroup]:
    return groups[page * GROUP_PAGE_SIZE : (page + 1) * GROUP_PAGE_SIZE]


def group_line(group: FishGroup, money: Money) -> str:
    """굵은 이름 줄과 작은 세부 줄입니다. (예: 🟣 **방어** · 3마리 / └ 45.0cm~72.0cm · 1,800톨)"""
    lengths = format_length(group.longest.length)
    sales = money(group.longest.sale_value)
    if len(group.stacks) > 1:
        lengths = f"{format_length(group.shortest.length)}~{lengths}"
        low = min(s.sale_value for s in group.stacks)
        high = max(s.sale_value for s in group.stacks)
        sales = money(high) if low == high else f"{money(low)}~{money(high)}"
    return (
        f"{stack_emoji(group.species)} **{fish_title(group.species)}** · {group.quantity:,}마리\n"
        f"-# └ {lengths} · 지금 팔면 {sales}"
    )


def format_items(entries: list[InventoryEntry], fish_ids: set[int]) -> str:
    """물고기를 뺀 아이템 목록입니다. 낚싯대는 강화 단계로 보여 줍니다."""
    lines: list[str] = []
    for entry in entries:
        if entry.item.id in fish_ids:
            continue
        if entry.item.key == ROD_ITEM_KEY:
            lines.append(f"🎣 {entry.item.name} **+{entry.variant}**")
        else:
            lines.append(f"- {entry.item.name} {entry.quantity:,}개")
    return "\n".join(lines) or "가진 아이템이 없습니다."


def _matches(species: Species, grades: frozenset[Grade] | None) -> bool:
    if grades is None:
        return True
    if not grades:
        return species.is_junk
    return not species.is_junk and species.grade in grades


def _grade_rank(species: Species) -> int:
    return -1 if species.is_junk else GRADE_ORDER[species.grade]
