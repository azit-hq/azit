from collections.abc import Callable

from azit_bot.fishing_api import Sale, SalePart, SaleStatus, SaleTierInfo, SellPreview

type Money = Callable[[int], str]

FULL_BPS = 10_000
GAUGE_CELLS = 10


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


def merge_sales(sales: list[Sale]) -> Sale:
    """차례로 판 결과를 한 번에 판 것처럼 합칩니다. 잔액과 상태는 마지막 판매를 따릅니다."""
    parts: list[SalePart] = []
    for part in (p for sale in sales for p in sale.parts):
        if parts and parts[-1].bps == part.bps:
            parts[-1] = SalePart(raw=parts[-1].raw + part.raw, bps=part.bps)
        else:
            parts.append(part)
    last = sales[-1]
    return Sale(
        sold=sum(s.sold for s in sales),
        raw=sum(s.raw for s in sales),
        payout=sum(s.payout for s in sales),
        balance=last.balance,
        parts=parts,
        sale=last.sale,
    )


def sale_confirm_text(preview: SellPreview, money: Money) -> str:
    """깎여서 팔리는 판매를 한 번 더 묻는 문구입니다."""
    status = preview.sale
    reason = discount_reason(preview.parts, status.sold_today, status.tiers, money)
    stamp = int(status.resets_at.timestamp())
    return (
        f"⚠️ 지금 팔면 **{money(preview.payout)}**만 받아요. "
        f"(가치 {money(preview.raw)} · {reason})\n"
        f"-# <t:{stamp}:t>(<t:{stamp}:R>)에 초기화되면 다시 제값을 받아요. 그래도 팔까요?"
    )


def reset_text(status: SaleStatus) -> str:
    """판매 합계가 초기화되는 시각입니다. Discord가 보는 사람의 시간대로 보여 줍니다."""
    stamp = int(status.resets_at.timestamp())
    return f"<t:{stamp}:t>(<t:{stamp}:R>)에 초기화"


def sale_gauge(status: SaleStatus, money: Money) -> str:
    """오늘 판매가 어느 구간까지 찼는지 막대와 구간 목록으로 보여 줍니다."""
    head = f"📊 오늘 판매 **{money(status.sold_today)}**"
    bar = _bar(status)
    if bar:
        head += f" {bar}"
    head += f" · 지금 **{format_bps(status.current_bps)}** 받는 중"
    return f"{head}\n-# {tier_list(status, money)} · {reset_text(status)}"


def tier_list(status: SaleStatus, money: Money) -> str:
    """(예: ~6,000톨 100% · ~12,000톨 50% · 그 뒤 20%) 지금 구간은 굵게 표시합니다."""
    current = _tier_index(status.tiers, status.sold_today)
    labels: list[str] = []
    for index, tier in enumerate(status.tiers):
        rate = format_bps(tier.bps)
        label = f"그 뒤 {rate}" if tier.up_to is None else f"~{money(tier.up_to)} {rate}"
        labels.append(f"**{label}**" if index == current else label)
    return " · ".join(labels)


def _bar(status: SaleStatus) -> str:
    limits = [tier.up_to for tier in status.tiers if tier.up_to is not None]
    if not limits:
        return ""
    filled = min(GAUGE_CELLS, max(0, status.sold_today) * GAUGE_CELLS // max(limits))
    return "▰" * filled + "▱" * (GAUGE_CELLS - filled)


def _tier_index(tiers: list[SaleTierInfo], sold: int) -> int:
    for index, tier in enumerate(tiers):
        if tier.up_to is None or sold < tier.up_to:
            return index
    return len(tiers) - 1


def _tier_lower(tiers: list[SaleTierInfo], sold: int) -> int | None:
    index = _tier_index(tiers, sold)
    return tiers[index - 1].up_to if index > 0 else None
