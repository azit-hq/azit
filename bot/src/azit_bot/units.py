from collections.abc import Callable

type Money = Callable[[int], str]


def format_bps(bps: int) -> str:
    """bps를 백분율로 표시합니다. (예: 2550 → 25.5%)"""
    whole, rest = divmod(bps, 100)
    return f"{whole}%" if rest == 0 else f"{whole}.{rest:02d}".rstrip("0") + "%"
