from sale_status import TIERS

from azit_bot.fishing_api import SalePart
from azit_bot.sale_text import discount_reason


def money(amount: int) -> str:
    return f"{amount:,}톨"


def test_reason_names_the_tier_that_was_passed() -> None:
    parts = [SalePart(raw=6441, bps=2_000)]

    reason = discount_reason(parts, 13_000, TIERS, money)

    assert reason == "오늘 12,000톨 넘게 팔아서 20%만 받아요"


def test_reason_splits_a_sale_across_tiers() -> None:
    parts = [SalePart(raw=1000, bps=10_000), SalePart(raw=500, bps=5_000)]

    reason = discount_reason(parts, 5_000, TIERS, money)

    assert reason == "판매 구간에 걸쳐 나눠 계산해요 (가치 1,000톨 100% + 500톨 50%)"
