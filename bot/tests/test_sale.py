from datetime import UTC, datetime

from sale_status import TIERS, sale_status

from azit_bot.fishing_api import Sale, SalePart
from azit_bot.sale_text import discount_reason, merge_sales, sale_gauge, tier_list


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


def test_gauge_marks_current_tier_and_reset_time() -> None:
    gauge = sale_gauge(sale_status(9_000, 5_000), money)

    assert "📊 오늘 판매 **9,000톨** ▰▰▰▰▰▰▰▱▱▱ · 지금 **50%** 받는 중" in gauge
    assert "~6,000톨 100% · **~12,000톨 50%** · 그 뒤 20%" in gauge
    stamp = int(datetime(2026, 12, 12, 15, 0, tzinfo=UTC).timestamp())
    assert f"<t:{stamp}:t>(<t:{stamp}:R>)에 초기화" in gauge


def test_gauge_is_full_past_the_last_limit() -> None:
    status = sale_status(30_000, 2_000)

    assert "▰" * 10 in sale_gauge(status, money)
    assert tier_list(status, money).endswith("**그 뒤 20%**")


def test_merge_sales_joins_same_rate_parts() -> None:
    first = Sale(
        sold=1,
        raw=5000,
        payout=5000,
        balance=100,
        parts=[SalePart(raw=5000, bps=10_000)],
        sale=sale_status(5000),
    )
    second = Sale(
        sold=1,
        raw=3000,
        payout=2000,
        balance=2100,
        parts=[SalePart(raw=1000, bps=10_000), SalePart(raw=2000, bps=5_000)],
        sale=sale_status(8000, 5_000),
    )

    merged = merge_sales([first, second])

    assert (merged.sold, merged.raw, merged.payout, merged.balance) == (2, 8000, 7000, 2100)
    assert merged.parts == [SalePart(raw=6000, bps=10_000), SalePart(raw=2000, bps=5_000)]
    assert merged.sale.sold_today == 8000
