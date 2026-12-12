import re
from collections.abc import Callable

import discord

from azit_bot.fishing_api import (
    Aquarium,
    CaughtFish,
    Dex,
    Duel,
    Enhancement,
    Ranking,
    Reel,
    Sale,
    Species,
    Spots,
    Stack,
    Storage,
)
from azit_bot.ui import ACCENT_DANGER, ACCENT_MUTED, Card

type Money = Callable[[int], str]

GRADE_LABELS = {
    "common": "일반",
    "uncommon": "고급",
    "rare": "희귀",
    "epic": "영웅",
    "legendary": "전설",
    "mythic": "신화",
}
DUEL_STATUS_LABELS = {
    "pending": "수락 대기",
    "active": "진행 중",
    "settled": "끝남",
    "declined": "거절됨",
    "expired": "수락 시간 지남",
}
BPS_SCALE = 10_000
GRADE_ACCENTS = {
    "common": discord.Colour.light_grey(),
    "uncommon": discord.Colour.green(),
    "rare": discord.Colour.blue(),
    "epic": discord.Colour.purple(),
    "legendary": discord.Colour.gold(),
    "mythic": discord.Colour.red(),
}
GRADE_EMOJIS = {
    "common": "🐟",
    "uncommon": "🐟",
    "rare": "🐠",
    "epic": "🐡",
    "legendary": "🦈",
    "mythic": "🐉",
}
# 이 등급부터는 결과 카드를 크게 보여 줍니다.
LARGE_GRADES = frozenset({"epic", "legendary", "mythic"})
MM_PER_M = 1_000
MM_PER_KM = 1_000_000


def format_length(length: int) -> str:
    """0.1cm 단위 길이를 표시합니다. (예: 123 → 12.3cm, 12345 → 12.34m, 12345678 → 1.23km)"""
    if length < MM_PER_M:
        return f"{length // 10:,}.{length % 10}cm"
    if length < MM_PER_KM:
        return _hundredths(length // 10, "m")
    return _hundredths(length // (MM_PER_KM // 100), "km")


def species_label(species: Species) -> str:
    """어종 이름과 등급을 표시합니다. (예: 잉어 [희귀])"""
    if species.is_junk:
        return species.name
    variant = " ✨" if species.is_variant else ""
    return f"{species.name}{variant} [{GRADE_LABELS[species.grade]}]"


def stack_value(stack: Stack) -> str:
    """자동완성에 쓰는 묶음 값 (`어종ID:길이`)"""
    return f"{stack.species.id}:{stack.length}"


def parse_stack_value(text: str) -> tuple[int, int] | None:
    """`어종ID:길이`를 읽습니다."""
    match = re.fullmatch(r"(\d{1,19}):(\d{1,9})", text.strip())
    if match is None:
        return None
    return int(match.group(1)), int(match.group(2))


def reel_card(reel: Reel, money: Money, angler: str, spot: str) -> Card:
    """챔질 결과 카드를 만듭니다."""
    if reel.outcome == "too_early":
        return Card(
            "💨 너무 일찍 들어 올렸습니다",
            "찌가 움직이기도 전에 낚싯대를 들어서 물고기가 달아났습니다.",
            ACCENT_DANGER,
            f"{angler}님의 낚시 · {spot}",
        )
    if reel.outcome == "missed" or reel.fish is None:
        return Card(
            "🫧 놓쳤습니다...",
            "입질이 오면 바로 챔질해 보세요.",
            ACCENT_DANGER,
            f"{angler}님의 낚시 · {spot}",
        )
    fish = reel.fish
    junk = fish.species.is_junk
    footer = f"{angler}님이 {spot}에서 낚았습니다"
    if reel.balance is not None:
        footer += f" · 잔액 {money(reel.balance)}"
    return Card(
        f"{fish_emoji(fish)} {fish_name(fish)}",
        catch_body(reel, fish, money),
        ACCENT_MUTED if junk else GRADE_ACCENTS[fish.species.grade],
        footer,
        large=fish.announce or (not junk and fish.species.grade in LARGE_GRADES),
    )


def catch_body(reel: Reel, fish: CaughtFish, money: Money) -> str:
    """잡은 물고기의 설명, 길이·가치·등급, 보너스 소식을 적습니다."""
    parts: list[str] = []
    if fish.species.description:
        parts.append("\n".join(f"> {line}" for line in fish.species.description.splitlines()))
    stats = f"**길이** {format_length(fish.length)}　**가치** {money(fish.value)}"
    if not fish.species.is_junk:
        stats += f"　**등급** {GRADE_LABELS[fish.species.grade]}"
    parts.append(stats)
    news: list[str] = []
    if fish.first_catch:
        news.append(f"📖 처음 잡은 어종입니다! 보너스 **{money(fish.first_catch_bonus)}**")
    if fish.server_record:
        news.append("🏆 서버 최고 기록입니다!")
    elif fish.personal_record:
        news.append("📏 내 최고 기록입니다!")
    if fish.todays_fish_bonus > 0:
        news.append(f"🌟 오늘의 물고기! 보너스 **{money(fish.todays_fish_bonus)}**")
    if reel.bottle is not None:
        bottle = reel.bottle
        news.append(f"🍾 <@{bottle.thrower_id}>님이 띄운 병 편지를 건졌습니다.")
        news.append("\n".join(f"> {line}" for line in bottle.message.splitlines()))
        if bottle.gift > 0:
            news.append(f"🎁 병 안에 **{money(bottle.gift)}**이 들어 있었습니다.")
    if reel.duel_id is not None:
        news.append("⚔️ 대결 점수에 반영되었습니다.")
    if news:
        parts.append("\n".join(news))
    return "\n\n".join(parts)


def fish_name(fish: CaughtFish) -> str:
    variant = " ✨" if fish.species.is_variant else ""
    return f"{fish.species.name}{variant}"


def fish_emoji(fish: CaughtFish) -> str:
    return "🥾" if fish.species.is_junk else GRADE_EMOJIS[fish.species.grade]


def format_storage(storage: Storage, money: Money) -> str:
    """보관함과 낚싯대를 표시합니다."""
    lines = [f"🧺 **{storage.name}** {storage.held:,}/{storage.capacity:,}마리"]
    lines.extend(
        f"- {species_label(s.species)} {format_length(s.length)} {s.quantity:,}마리 "
        f"(마리당 {money(s.value)})"
        for s in storage.stacks
    )
    if storage.next_upgrade_cost is not None:
        lines.append(f"보관함 업그레이드 비용: {money(storage.next_upgrade_cost)}")
    if storage.rod_level is None:
        lines.append("🎣 낚싯대: 아직 없음 (처음 낚시할 때 받습니다)")
    else:
        lines.append(f"🎣 낚싯대: +{storage.rod_level}")
    if storage.next_enhance is not None:
        enhance = storage.next_enhance
        risk = ", 실패 시 1단계 하락" if enhance.drops_on_failure else ""
        lines.append(
            f"다음 강화: {money(enhance.cost)}, 성공 확률 {format_bps(enhance.success_bps)}{risk}"
        )
    return "\n".join(lines)


def format_sale(sale: Sale, money: Money) -> str:
    discount = ""
    if sale.payout < sale.raw:
        discount = f" (오늘 많이 팔아서 {money(sale.raw)} → {money(sale.payout)})"
    return (
        f"💰 물고기 {sale.sold:,}마리를 {money(sale.payout)}에 팔았습니다.{discount} "
        f"(잔액: {money(sale.balance)})"
    )


def format_enhancement(result: Enhancement, money: Money) -> str:
    balance = f"(비용 {money(result.cost)}, 잔액: {money(result.balance)})"
    if result.success:
        return f"✨ 강화 성공! 낚싯대 +{result.from_level} → +{result.to_level} {balance}"
    if result.to_level < result.from_level:
        return f"💥 강화 실패... 낚싯대 +{result.from_level} → +{result.to_level} {balance}"
    return f"💨 강화 실패... 낚싯대는 +{result.from_level} 그대로입니다. {balance}"


def format_aquarium(aquarium: Aquarium, money: Money) -> str:
    lines = [f"🐠 수족관 {len(aquarium.fish)}/{aquarium.slots}칸"]
    lines.extend(
        f"- `#{fish.id}` {species_label(fish.species)} {format_length(fish.length)}"
        for fish in aquarium.fish
    )
    if aquarium.next_expand_cost is not None:
        lines.append(f"칸 늘리기 비용: {money(aquarium.next_expand_cost)}")
    return "\n".join(lines)


def format_spots(spots: Spots, money: Money) -> str:
    return "\n".join(
        f"- {spot.name} (`{spot.key}`) "
        + ("✅" if spot.unlocked else f"🔒 {money(spot.unlock_cost)}")
        for spot in spots.spots
    )


def format_dex(dex: Dex) -> str:
    lines = [f"📖 도감 {dex.discovered}/{dex.total}"]
    for entry in dex.entries:
        if entry.caught_count == 0:
            lines.append(f"- ??? [{GRADE_LABELS[entry.species.grade]}]")
            continue
        best = format_length(entry.max_length or 0)
        first = f", 최초 발견 <@{entry.first_discoverer}>" if entry.first_discoverer else ""
        lines.append(
            f"- {species_label(entry.species)} {entry.caught_count:,}마리, 최고 {best} "
            f"(서버 {entry.server_count:,}마리{first})"
        )
    return "\n".join(lines)


def format_ranking(ranking: Ranking) -> str:
    lines = [f"🏆 {species_label(ranking.species)} 랭킹"]
    if not ranking.entries:
        lines.append("아직 잡은 사람이 없습니다.")
    lines.extend(
        f"{rank}. <@{entry.user_id}> {format_length(entry.max_length)}"
        for rank, entry in enumerate(ranking.entries, start=1)
    )
    return "\n".join(lines)


def format_duel(duel: Duel, money: Money) -> str:
    stake = f"판돈 {money(duel.stake)}" if duel.stake > 0 else "판돈 없음"
    lines = [
        f"⚔️ <@{duel.challenger_id}> vs <@{duel.opponent_id}> "
        f"({stake}, 각자 {duel.casts}번) — {DUEL_STATUS_LABELS[duel.status]}",
        f"<@{duel.challenger_id}> {money(duel.challenger_score)} "
        f"({duel.challenger_casts}/{duel.casts}번)",
        f"<@{duel.opponent_id}> {money(duel.opponent_score)} "
        f"({duel.opponent_casts}/{duel.casts}번)",
    ]
    if duel.status == "settled":
        lines.append(f"승자: <@{duel.winner_id}>" if duel.winner_id else "무승부입니다.")
    return "\n".join(lines)


def format_bps(bps: int) -> str:
    """bps를 백분율로 표시합니다. (예: 2550 → 25.5%)"""
    whole, rest = divmod(bps, 100)
    return f"{whole}%" if rest == 0 else f"{whole}.{rest:02d}".rstrip("0") + "%"


def _hundredths(value: int, unit: str) -> str:
    """100분의 1 단위 값을 소수 둘째 자리까지 표시하고 뒤의 0은 뺍니다."""
    whole, rest = divmod(value, 100)
    if rest == 0:
        return f"{whole:,}{unit}"
    return f"{whole:,}.{rest:02d}".rstrip("0") + unit
