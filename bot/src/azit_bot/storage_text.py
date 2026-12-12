from dataclasses import dataclass

from azit_bot.api import InventoryEntry
from azit_bot.fishing_api import Grade, Species, Stack, Storage
from azit_bot.fishing_text import (
    Money,
    format_bps,
    format_length,
    species_label,
    stack_emoji,
)
from azit_bot.sale_text import discount_reason, is_discounted, sale_gauge
from azit_bot.ui import ACCENT_WATER, Card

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
SORTS: dict[str, str] = {
    "value": "비싼 순",
    "grade": "등급 순",
    "length": "긴 순",
    "count": "많은 순",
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
    """(예: 🐡 방어 [영웅] 3마리 · 45.0~72.0cm · 지금 팔면 1,800~2,400톨)"""
    lengths = format_length(group.longest.length)
    sales = money(group.longest.sale_value)
    if len(group.stacks) > 1:
        lengths = f"{format_length(group.shortest.length)}~{lengths}"
        low = min(s.sale_value for s in group.stacks)
        high = max(s.sale_value for s in group.stacks)
        sales = money(high) if low == high else f"{money(low)}~{money(high)}"
    return (
        f"{stack_emoji(group.species)} **{species_label(group.species)}** {group.quantity:,}마리"
        f" · {lengths} · 지금 팔면 {sales}"
    )


def storage_card(
    storage: Storage,
    groups: list[FishGroup],
    money: Money,
    owner: str,
    *,
    filter_key: str = "all",
    page: int = 0,
) -> Card:
    """보관함 한 쪽을 어종별로 묶어 보여 주는 카드입니다."""
    lines = [group_line(g, money) for g in page_of(groups, page)]
    if not lines:
        empty = (
            "보관함이 비어 있습니다." if not storage.stacks else "이 등급에는 물고기가 없습니다."
        )
        lines.append(empty)
    summary = f"💰 **지금 전부 팔면 {money(storage.sell_all_value)}**"
    if is_discounted(storage.sell_all_parts):
        sale = storage.sale
        reason = discount_reason(storage.sell_all_parts, sale.sold_today, sale.tiers, money)
        raw = sum(part.raw for part in storage.sell_all_parts)
        summary += f"\n-# 가치 {money(raw)} · {reason}"
    summary += f"\n{sale_gauge(storage.sale, money)}"
    rod = "🎣 낚싯대: 아직 없음 (처음 낚시할 때 받습니다)"
    if storage.rod_level is not None:
        rod = f"🎣 낚싯대 **+{storage.rod_level}**"
    if storage.next_enhance is not None:
        enhance = storage.next_enhance
        risk = ", 실패 시 1단계 하락" if enhance.drops_on_failure else ""
        rod += (
            f"\n-# 다음 강화 {money(enhance.cost)} · 성공 확률 {format_bps(enhance.success_bps)}"
            f"{risk}"
        )
    scope = FILTERS.get(filter_key, FILTERS["all"])[0]
    return Card(
        f"🧺 {owner}님의 {storage.name} · {storage.held:,}/{storage.capacity:,}마리",
        "\n".join(lines) + f"\n\n{summary}\n{rod}",
        ACCENT_WATER,
        f"{scope} · {page + 1}/{page_count(groups)}쪽 · {len(groups):,}종",
    )


def group_card(group: FishGroup, money: Money) -> Card:
    """어종 하나의 길이별 목록 카드입니다."""
    lines = [
        f"{format_length(s.length)} {s.quantity:,}마리 · 가치 {money(s.value)} · "
        f"지금 팔면 **{money(s.sale_value)}**"
        for s in group.stacks
    ]
    return Card(
        f"{stack_emoji(group.species)} {species_label(group.species)} {group.quantity:,}마리",
        "\n".join(lines),
        ACCENT_WATER,
        "한 마리만 팔 때 값입니다. 한꺼번에 팔면 오늘 판매 체감이 더 붙을 수 있습니다.",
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


def fish_summary(storage: Storage, money: Money) -> str:
    """인벤토리에 붙이는 보관함 요약 한 줄입니다."""
    if not storage.stacks:
        return f"🧺 {storage.name}: 비어 있음"
    kinds = len({s.species.id for s in storage.stacks})
    return (
        f"🧺 물고기 **{storage.held:,}마리** ({kinds}종) · "
        f"지금 전부 팔면 **{money(storage.sell_all_value)}**"
    )


def _matches(species: Species, grades: frozenset[Grade] | None) -> bool:
    if grades is None:
        return True
    if not grades:
        return species.is_junk
    return not species.is_junk and species.grade in grades


def _grade_rank(species: Species) -> int:
    return -1 if species.is_junk else GRADE_ORDER[species.grade]
