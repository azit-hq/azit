from azit_bot.api import CheckinOdds, GameOdds
from azit_bot.fishing_api import FishingOdds, SaleTierInfo
from azit_bot.fishing_text import GRADE_EMOJIS, GRADE_LABELS, Money
from azit_bot.sale_text import format_bps
from azit_bot.ui import ACCENT_INFO, Card

PPM_PER_PERCENT = 10_000


def format_ppm(ppm: int) -> str:
    """ppm을 백분율로 표시합니다. 1% 이상은 소수 둘째 자리, 그 아래는 넷째 자리까지 씁니다.

    (예: 628564 → 62.86%, 250 → 0.025%)
    """
    digits = 2 if ppm >= PPM_PER_PERCENT else 4
    text = f"{ppm / PPM_PER_PERCENT:.{digits}f}".rstrip("0").rstrip(".")
    return f"{text}%"


def checkin_odds_line(checkin: CheckinOdds, money: Money) -> str:
    """출석 카드 아래에 붙이는 한 줄입니다. (예: 보상 1,000~2,000톨 · 0.3% 확률로 50,000톨)"""
    line = f"보상 {money(checkin.reward_min)}~{money(checkin.reward_max)}"
    if checkin.bonus_bps > 0:
        line += f" · {format_bps(checkin.bonus_bps)} 확률로 {money(checkin.bonus)}"
    return line


def fishing_odds_body(odds: FishingOdds, money: Money) -> str:
    """등급 확률, 강화, 판매 체감 안내 본문입니다."""
    grades = "\n".join(
        f"{GRADE_EMOJIS[g.grade]} {GRADE_LABELS[g.grade]} **{format_ppm(g.ppm)}**"
        for g in odds.grades
    )
    heading = f"**🎣 {odds.spot_name} · 낚싯대 +{odds.rod_level} 기준**"
    parts = [
        f"{heading}\n{grades or '나오는 물고기가 없습니다.'}",
        f"-# 낚싯대 1단계마다 희귀 이상 등급이 {format_bps(odds.rod_rare_bonus_bps)}씩 "
        f"더 잘 나옵니다.\n-# 변종 {format_bps(odds.variant_bps)} · "
        f"병 편지 {format_bps(odds.bottle_catch_bps)}",
    ]
    enhance = odds.next_enhance
    if enhance is None:
        parts.append("**✨ 강화**\n최고 단계입니다.")
    else:
        failure = "1단계 내려감" if enhance.drops_on_failure else "단계 그대로"
        parts.append(
            f"**✨ 강화 +{odds.rod_level} → +{odds.rod_level + 1}**\n"
            f"성공 {format_bps(enhance.success_bps)} · 비용 {money(enhance.cost)} · "
            f"실패하면 {failure}"
        )
    parts.append(f"**💰 하루 판매 체감**\n{sale_tiers_text(odds.sale_tiers, money)}")
    return "\n\n".join(parts)


def game_odds_body(odds: GameOdds, money: Money) -> str:
    """출석·동전 안내 본문입니다."""
    checkin = odds.checkin
    coin = odds.coinflip
    step = f" ({money(checkin.reward_step)} 단위)" if checkin.reward_step > 1 else ""
    bonus = ""
    if checkin.bonus_bps > 0:
        bonus = f"\n{format_bps(checkin.bonus_bps)} 확률로 대신 **{money(checkin.bonus)}**"
    if coin.loss_divisor_max <= 1:
        loss = "배팅액을 전부 잃습니다."
    else:
        loss = (
            f"배팅액의 1/k를 잃습니다. k는 1부터 상한 사이에서 무작위이고, 상한은 조금 걸면 "
            f"{coin.loss_divisor_min}, 올인하면 {coin.loss_divisor_max}입니다. "
            "크게 걸수록 덜 잃어요."
        )
    return (
        f"**✅ 출석**\n{money(checkin.reward_min)}~{money(checkin.reward_max)}{step}{bonus}\n\n"
        f"**🪙 동전**\n앞뒤 각 50% · 맞히면 배팅액 + {format_bps(coin.win_bonus_bps)}\n"
        f"틀리면 {loss}"
    )


def odds_card(game: GameOdds | None, fishing: FishingOdds | None, money: Money) -> Card:
    """확률 정보 카드입니다. 불러오지 못한 쪽은 빠집니다."""
    parts = []
    if game is not None:
        parts.append(game_odds_body(game, money))
    if fishing is not None:
        parts.append(fishing_odds_body(fishing, money))
    body = "\n\n".join(parts) or "지금은 확률 정보를 불러올 수 없습니다."
    return Card("🎲 확률 정보", body, ACCENT_INFO, "운영 설정에서 바로 읽은 값입니다")


def sale_tiers_text(tiers: list[SaleTierInfo], money: Money) -> str:
    """(예: 오늘 판 가치 6,000톨까지 100% · 12,000톨까지 50% · 그 뒤 20%)"""
    parts = [
        f"그 뒤 {format_bps(t.bps)}"
        if t.up_to is None
        else f"{money(t.up_to)}까지 {format_bps(t.bps)}"
        for t in tiers
    ]
    return "오늘 판 가치 " + " · ".join(parts)
