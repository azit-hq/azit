import re
from collections.abc import Callable

import discord

from azit_bot.fishing_api import (
    Aquarium,
    CaughtFish,
    Dex,
    DexEntry,
    Duel,
    Enhancement,
    Ranking,
    Reel,
    Sale,
    Species,
    Spot,
    Stack,
    Storage,
    Upgrade,
)
from azit_bot.ui import (
    ACCENT_DANGER,
    ACCENT_GOLD,
    ACCENT_INFO,
    ACCENT_MUTED,
    ACCENT_SUCCESS,
    ACCENT_WATER,
    Card,
)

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
DUEL_ACCENTS = {
    "pending": ACCENT_INFO,
    "active": ACCENT_WATER,
    "settled": ACCENT_GOLD,
    "declined": ACCENT_MUTED,
    "expired": ACCENT_MUTED,
}
RANK_MEDALS = {1: "🥇", 2: "🥈", 3: "🥉"}
# 카드 본문 길이 한도(4000자)를 넘지 않도록 목록은 이만큼만 보여 줍니다.
LIST_LIMIT = 25
DEX_PAGE_SIZE = 10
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
    if fish.species.steals:
        accent = ACCENT_DANGER
    elif junk:
        accent = ACCENT_MUTED
    else:
        accent = GRADE_ACCENTS[fish.species.grade]
    return Card(
        f"{fish_emoji(fish)} {fish_name(fish)}",
        catch_body(reel, fish, money),
        accent,
        footer,
        large=fish.announce or (not junk and fish.species.grade in LARGE_GRADES),
    )


def catch_body(reel: Reel, fish: CaughtFish, money: Money) -> str:
    """잡은 물고기의 설명, 길이·가치·등급, 보너스 소식을 적습니다."""
    parts: list[str] = []
    if fish.species.description:
        parts.append("\n".join(f"> {line}" for line in fish.species.description.splitlines()))
    stats = f"**길이** {format_length(fish.length)}"
    if not fish.species.steals:
        stats += f"　**가치** {money(fish.value)}"
    if not fish.species.is_junk:
        stats += f"　**등급** {GRADE_LABELS[fish.species.grade]}"
    parts.append(stats)
    news: list[str] = []
    if fish.species.steals:
        if fish.stolen > 0:
            news.append(f"💸 지갑을 물고 도망갔습니다! **-{money(fish.stolen)}**")
        else:
            news.append("💸 지갑을 물고 도망가려 했지만 지갑이 텅 비어 있었습니다.")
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
    return stack_emoji(fish.species)


def storage_card(storage: Storage, money: Money, owner: str) -> Card:
    """보관함과 낚싯대 카드를 만듭니다."""
    shown = storage.stacks[:LIST_LIMIT]
    lines = [
        f"{stack_emoji(s.species)} {species_label(s.species)} {format_length(s.length)} "
        f"{s.quantity:,}마리 · 마리당 {money(s.value)}"
        for s in shown
    ]
    if hidden := len(storage.stacks) - len(shown):
        lines.append(f"-# 외 {hidden:,}묶음")
    body = "\n".join(lines) or "보관함이 비어 있습니다."
    total = sum(s.value * s.quantity for s in storage.stacks)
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
    return Card(
        f"🧺 {owner}님의 {storage.name} · {storage.held:,}/{storage.capacity:,}마리",
        f"{body}\n\n**총 가치** {money(total)}\n{rod}",
        ACCENT_WATER,
    )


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


def upgrade_card(name: str, up: Upgrade, money: Money) -> Card:
    return Card(
        f"⬆️ {name} 업그레이드",
        f"{name}을 **{up.level}단계**로 올렸습니다.",
        ACCENT_SUCCESS,
        f"비용 {money(up.cost)} · 잔액 {money(up.balance)}",
    )


def enhancement_card(result: Enhancement, money: Money) -> Card:
    accent = ACCENT_SUCCESS if result.success else ACCENT_DANGER
    return Card("🎣 낚싯대 강화", format_enhancement(result, money), accent)


def aquarium_card(aquarium: Aquarium, money: Money, owner: str) -> Card:
    lines = [
        f"`#{fish.id}` {stack_emoji(fish.species)} {species_label(fish.species)} "
        f"{format_length(fish.length)}"
        for fish in aquarium.fish
    ]
    footer = None
    if aquarium.next_expand_cost is not None:
        footer = f"칸 늘리기 비용 {money(aquarium.next_expand_cost)}"
    return Card(
        f"🐠 {owner}님의 수족관 · {len(aquarium.fish)}/{aquarium.slots}칸",
        "\n".join(lines) or "수족관이 비어 있습니다.",
        ACCENT_WATER,
        footer,
    )


def spot_line(spot: Spot, money: Money) -> str:
    if spot.unlocked:
        return f"✅ **{spot.name}** `{spot.key}`"
    return f"🔒 {spot.name} `{spot.key}`\n-# 여는 비용 {money(spot.unlock_cost)}"


def dex_card(dex: Dex, owner: str, *, grade: str | None = None, page: int = 0) -> Card:
    """도감 한 쪽을 카드로 만듭니다. `grade`를 주면 그 등급만 보여 줍니다."""
    entries = _dex_entries(dex, grade)
    shown = entries[page * DEX_PAGE_SIZE : (page + 1) * DEX_PAGE_SIZE]
    lines: list[str] = []
    for entry in shown:
        label = GRADE_LABELS[entry.species.grade]
        if entry.caught_count == 0:
            lines.append(f"❔ ??? [{label}]")
            continue
        best = format_length(entry.max_length or 0)
        first = f" · 최초 발견 <@{entry.first_discoverer}>" if entry.first_discoverer else ""
        lines.append(
            f"{stack_emoji(entry.species)} **{species_label(entry.species)}** "
            f"{entry.caught_count:,}마리 · 최고 {best}\n"
            f"-# 서버 {entry.server_count:,}마리{first}"
        )
    scope = "전체" if grade is None else GRADE_LABELS[grade]
    return Card(
        f"📖 {owner}님의 도감 · {dex.discovered}/{dex.total}",
        "\n".join(lines) or "이 등급에는 어종이 없습니다.",
        ACCENT_INFO if grade is None else GRADE_ACCENTS[grade],
        f"{scope} · {page + 1}/{dex_page_count(dex, grade)}쪽",
    )


def dex_page_count(dex: Dex, grade: str | None = None) -> int:
    return max(1, -(-len(_dex_entries(dex, grade)) // DEX_PAGE_SIZE))


def ranking_card(ranking: Ranking) -> Card:
    lines = [
        f"{_rank_mark(rank)} <@{entry.user_id}> **{format_length(entry.max_length)}**"
        for rank, entry in enumerate(ranking.entries, start=1)
    ]
    return Card(
        f"🏆 {species_label(ranking.species)} 랭킹",
        "\n".join(lines) or "아직 잡은 사람이 없습니다.",
        ACCENT_GOLD,
    )


def duel_card(duel: Duel, money: Money, note: str | None = None) -> Card:
    stake = f"판돈 {money(duel.stake)}" if duel.stake > 0 else "판돈 없음"
    rows = [
        f"{_duel_mark(duel, duel.challenger_id)} <@{duel.challenger_id}> "
        f"**{money(duel.challenger_score)}** · {duel.challenger_casts}/{duel.casts}번",
        f"{_duel_mark(duel, duel.opponent_id)} <@{duel.opponent_id}> "
        f"**{money(duel.opponent_score)}** · {duel.opponent_casts}/{duel.casts}번",
    ]
    if duel.status == "settled" and duel.winner_id is None:
        rows.append("무승부입니다.")
    if note:
        rows.append(note)
    return Card(
        f"⚔️ 낚시 대결 · {DUEL_STATUS_LABELS[duel.status]}",
        "\n".join(rows),
        DUEL_ACCENTS[duel.status],
        f"{stake} · 각자 {duel.casts}번",
    )


def stack_emoji(species: Species) -> str:
    return "🥾" if species.is_junk else GRADE_EMOJIS[species.grade]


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


def _duel_mark(duel: Duel, user_id: str) -> str:
    if duel.status != "settled" or duel.winner_id is None:
        return "▫️"
    return "👑" if duel.winner_id == user_id else "▫️"


def _rank_mark(rank: int) -> str:
    return RANK_MEDALS.get(rank, f"`{rank}.`")


def _dex_entries(dex: Dex, grade: str | None) -> list[DexEntry]:
    return [e for e in dex.entries if grade is None or e.species.grade == grade]
