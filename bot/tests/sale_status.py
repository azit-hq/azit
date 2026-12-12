from datetime import UTC, datetime

from azit_bot.fishing_api import SalePart, SaleStatus, SaleTierInfo

RESETS_AT = datetime(2026, 12, 12, 15, 0, tzinfo=UTC)
TIERS = [
    SaleTierInfo(up_to=6000, bps=10_000),
    SaleTierInfo(up_to=12000, bps=5_000),
    SaleTierInfo(up_to=None, bps=2_000),
]


def sale_status(sold_today: int = 0, current_bps: int = 10_000) -> SaleStatus:
    return SaleStatus(
        sold_today=sold_today, current_bps=current_bps, tiers=TIERS, resets_at=RESETS_AT
    )


def full(raw: int) -> list[SalePart]:
    return [SalePart(raw=raw, bps=10_000)] if raw > 0 else []
