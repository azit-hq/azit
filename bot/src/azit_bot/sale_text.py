from collections.abc import Callable

from azit_bot.fishing_api import SalePart, SaleTierInfo

type Money = Callable[[int], str]

FULL_BPS = 10_000


def format_bps(bps: int) -> str:
    """bps를 백분율로 표시합니다. (예: 2550 → 25.5%)"""
    whole, rest = divmod(bps, 100)
    return f"{whole}%" if rest == 0 else f"{whole}.{rest:02d}".rstrip("0") + "%"


def is_discounted(parts: list[SalePart]) -> bool:
    return any(part.bps < FULL_BPS for part in parts)


def discount_reason(
    parts: list[SalePart], sold_before: int, tiers: list[SaleTierInfo], money: Money
) -> str:
    """체감이 붙은 까닭을 한 줄로 적습니다. (예: 오늘 12,000톨 넘게 팔아서 20%만 받아요)"""
    if len(parts) == 1:
        rate = format_bps(parts[0].bps)
        lower = _tier_lower(tiers, sold_before)
        if lower is None:
            return f"오늘 판매 구간 때문에 {rate}만 받아요"
        return f"오늘 {money(lower)} 넘게 팔아서 {rate}만 받아요"
    split = " + ".join(f"{money(part.raw)} {format_bps(part.bps)}" for part in parts)
    return f"판매 구간에 걸쳐 나눠 계산해요 (가치 {split})"


def _tier_index(tiers: list[SaleTierInfo], sold: int) -> int:
    for index, tier in enumerate(tiers):
        if tier.up_to is None or sold < tier.up_to:
            return index
    return len(tiers) - 1


def _tier_lower(tiers: list[SaleTierInfo], sold: int) -> int | None:
    index = _tier_index(tiers, sold)
    return tiers[index - 1].up_to if index > 0 else None
