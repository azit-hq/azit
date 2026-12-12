from dataclasses import replace

import discord

from azit_bot.fishing_api import (
    CaughtFish,
    Dex,
    DexEntry,
    Duel,
    Enhancement,
    Ranking,
    Reel,
    Species,
)
from azit_bot.sale_text import (
    Money,
    discount_reason,
    is_discounted,
    reset_text,
)
from azit_bot.ui import (
    ACCENT_DANGER,
    ACCENT_GOLD,
    ACCENT_INFO,
    ACCENT_MUTED,
    ACCENT_WATER,
    Card,
)

GRADE_LABELS = {
    "common": "일반",
    "uncommon": "고급",
    "rare": "희귀",
    "epic": "영웅",
    "legendary": "전설",
    "mythic": "신화",
}
DUEL_STATUS_LABELS = {
    "pending": "신청",
    "active": "진행 중",
    "settled": "끝남",
    "declined": "거절됨",
    "expired": "수락 시간 지남",
}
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


def reel_card(
    reel: Reel,
    money: Money,
    header: str,
    thumbnail: str | None = None,
    duel_line: str | None = None,
    *,
    bottle_secret: bool = False,
) -> Card:
    """챔질 결과 카드를 만듭니다. `header`는 누구 낚시인지 보여 주는 맨 윗줄입니다.

    `bottle_secret`이면 병 편지 내용을 빼고, 건진 사람에게 따로 보여 줍니다.
    """
    if reel.outcome == "too_early":
        card = Card(
            "💨 너무 일찍 들어 올렸습니다",
            "찌가 움직이기도 전에 낚싯대를 들어서 물고기가 달아났습니다.",
            ACCENT_DANGER,
            header=header,
            thumbnail=thumbnail,
        )
    elif reel.outcome == "missed" or reel.fish is None:
        card = Card(
            "🫧 놓쳤습니다...",
            "입질이 오면 바로 챔질해 보세요.",
            ACCENT_DANGER,
            header=header,
            thumbnail=thumbnail,
        )
    else:
        card = catch_card(reel, reel.fish, money, header, thumbnail, bottle_secret=bottle_secret)
    if duel_line is not None:
        card = replace(card, body=f"{card.body}\n\n{duel_line}")
    return card


def catch_card(
    reel: Reel,
    fish: CaughtFish,
    money: Money,
    header: str,
    thumbnail: str | None,
    *,
    bottle_secret: bool = False,
) -> Card:
    junk = fish.species.is_junk
    footer = None if reel.balance is None else f"잔액 {money(reel.balance)}"
    if fish.species.steals:
        accent = ACCENT_DANGER
    elif junk:
        accent = ACCENT_MUTED
    else:
        accent = GRADE_ACCENTS[fish.species.grade]
    return Card(
        f"{fish_emoji(fish)} {fish_name(fish)}",
        catch_body(reel, fish, money, bottle_secret=bottle_secret),
        accent,
        footer,
        large=fish.announce or (not junk and fish.species.grade in LARGE_GRADES),
        header=header,
        thumbnail=thumbnail,
    )


def is_notable(reel: Reel) -> bool:
    """다시 던질 때 덮어쓰지 않고 채널에 남겨 둘 결과인지 봅니다."""
    fish = reel.fish
    if reel.outcome != "caught" or fish is None:
        return False
    if reel.bottle is not None or reel.duel_id is not None:
        return True
    high = not fish.species.is_junk and fish.species.grade in LARGE_GRADES
    return (
        fish.announce
        or high
        or fish.first_catch
        or fish.server_record
        or fish.todays_fish_bonus > 0
        or fish.stolen > 0
    )


def catch_body(reel: Reel, fish: CaughtFish, money: Money, *, bottle_secret: bool = False) -> str:
    """잡은 물고기의 설명, 길이·가치·등급, 보너스 소식을 적습니다."""
    parts: list[str] = []
    if fish.species.description:
        parts.append("\n".join(f"> {line}" for line in fish.species.description.splitlines()))
    stats = f"**길이** {format_length(fish.length)}"
    if not fish.species.steals:
        stats += f"　**가치** {money(fish.value)}"
    if not fish.species.is_junk:
        stats += f"　**등급** {GRADE_LABELS[fish.species.grade]}"
    if not fish.species.steals and fish.value > 0:
        stats += f"\n💰 **지금 팔면 {money(fish.sale_value)}**"
        if is_discounted(fish.sale_parts):
            sale = reel.sale
            reason = discount_reason(fish.sale_parts, sale.sold_today, sale.tiers, money)
            stats += f"\n-# {reason} · {reset_text(sale)}"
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
        if bottle_secret:
            news.append("-# 편지 내용은 건진 사람에게만 보여요.")
        else:
            news.append(bottle_text(bottle.message))
        if bottle.gift > 0:
            news.append(f"🎁 병 안에 **{money(bottle.gift)}**이 들어 있었습니다.")
    if news:
        parts.append("\n".join(news))
    return "\n\n".join(parts)


def bottle_text(message: str) -> str:
    return "\n".join(f"> {line}" for line in message.splitlines())


def fish_name(fish: CaughtFish) -> str:
    variant = " ✨" if fish.species.is_variant else ""
    return f"{fish.species.name}{variant}"


def fish_emoji(fish: CaughtFish) -> str:
    return stack_emoji(fish.species)


def format_enhancement(result: Enhancement, money: Money) -> str:
    balance = f"(비용 {money(result.cost)}, 잔액: {money(result.balance)})"
    if result.success:
        return f"✨ 강화 성공! 낚싯대 +{result.from_level} → +{result.to_level} {balance}"
    if result.to_level < result.from_level:
        return f"💥 강화 실패... 낚싯대 +{result.from_level} → +{result.to_level} {balance}"
    return f"💨 강화 실패... 낚싯대는 +{result.from_level} 그대로입니다. {balance}"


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
    """대결 카드입니다. 신청 중에는 규칙을, 진행 중에는 점수와 마감을, 끝나면 승패를 보여 줍니다."""
    players = f"<@{duel.challenger_id}> → <@{duel.opponent_id}>"
    if duel.status == "pending":
        body = f"{players}\n{duel_rules(duel, money)}"
        stamp = int(duel.accept_by.timestamp())
        footer = f"<t:{stamp}:R>까지 수락할 수 있어요"
    elif duel.status in ("declined", "expired"):
        body = players
        footer = _duel_footer(duel, money)
    else:
        rows = [
            _duel_row(duel, duel.challenger_id, money),
            _duel_row(duel, duel.opponent_id, money),
        ]
        if duel.status == "settled":
            rows.insert(0, _duel_outcome(duel, money))
        body = "\n".join(rows)
        footer = _duel_footer(duel, money)
    if note:
        body += f"\n\n{note}"
    return Card(
        f"⚔️ 낚시 대결 · {DUEL_STATUS_LABELS[duel.status]}",
        body,
        DUEL_ACCENTS[duel.status],
        footer,
        large=duel.status == "settled",
    )


def duel_rules(duel: Duel, money: Money) -> str:
    """대결 신청 카드에 적는 규칙 세 줄입니다."""
    lines: list[str] = []
    if duel.stake > 0:
        lines.append(f"수락하면 둘 다 판돈 **{money(duel.stake)}**을 맡깁니다.")
    lines.append(f"각자 [내 차례 던지기]로 **{duel.casts}번** 낚시합니다.")
    if duel.stake > 0:
        lines.append(
            f"잡은 물고기 가치 합이 큰 사람이 판돈 **{money(duel.stake * 2)}**을 가져갑니다. "
            "비기면 돌려받아요."
        )
    else:
        lines.append("잡은 물고기 가치 합이 큰 사람이 이깁니다.")
    return "\n".join(f"{i}. {line}" for i, line in enumerate(lines, start=1))


def duel_progress(duel: Duel, user_id: int | str, money: Money) -> str:
    """대결 중 낚시 결과 카드에 붙는 점수 한 줄입니다.

    (예: ⚔️ 대결 2/3번째 · 나 1,200톨 vs <@2> 800톨 (1/3번))
    """
    me = str(user_id)
    mine_first = duel.challenger_id == me
    my_score, my_casts, other, other_score, other_casts = (
        (
            duel.challenger_score,
            duel.challenger_casts,
            duel.opponent_id,
            duel.opponent_score,
            duel.opponent_casts,
        )
        if mine_first
        else (
            duel.opponent_score,
            duel.opponent_casts,
            duel.challenger_id,
            duel.challenger_score,
            duel.challenger_casts,
        )
    )
    return (
        f"⚔️ 대결 {my_casts}/{duel.casts}번째 · 나 **{money(my_score)}** vs "
        f"<@{other}> **{money(other_score)}** ({other_casts}/{duel.casts}번)"
    )


def stack_emoji(species: Species) -> str:
    return "🥾" if species.is_junk else GRADE_EMOJIS[species.grade]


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


def _duel_row(duel: Duel, user_id: str, money: Money) -> str:
    is_challenger = user_id == duel.challenger_id
    score = duel.challenger_score if is_challenger else duel.opponent_score
    casts = duel.challenger_casts if is_challenger else duel.opponent_casts
    return f"{_duel_mark(duel, user_id)} <@{user_id}> **{money(score)}** · {casts}/{duel.casts}번"


def _duel_outcome(duel: Duel, money: Money) -> str:
    if duel.winner_id is None:
        return "🤝 무승부입니다. 판돈은 돌려받았습니다." if duel.stake > 0 else "🤝 무승부입니다."
    if duel.stake > 0:
        return f"👑 <@{duel.winner_id}>님 승리! 판돈 **{money(duel.stake * 2)}**을 가져갑니다."
    return f"👑 <@{duel.winner_id}>님 승리!"


def _duel_footer(duel: Duel, money: Money) -> str:
    stake = f"판돈 {money(duel.stake)}씩" if duel.stake > 0 else "판돈 없음"
    if duel.status == "active":
        parts = [stake, f"각자 {duel.casts}번"]
        if duel.ends_at is not None:
            parts.append(f"<t:{int(duel.ends_at.timestamp())}:R> 마감")
        parts.append("팔아도 점수는 그대로")
        return " · ".join(parts)
    return f"{stake} · 각자 {duel.casts}번"


def _rank_mark(rank: int) -> str:
    return RANK_MEDALS.get(rank, f"`{rank}.`")


def _dex_entries(dex: Dex, grade: str | None) -> list[DexEntry]:
    return [e for e in dex.entries if grade is None or e.species.grade == grade]
