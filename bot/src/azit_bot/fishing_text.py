from dataclasses import replace
from datetime import UTC, datetime

import discord

from azit_bot.fishing_api import (
    Bottle,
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
    balance_line,
    object_particle,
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
    "common": discord.Colour(0xB5BAC1),
    "uncommon": discord.Colour(0x23A55A),
    "rare": discord.Colour(0x3BA0E6),
    "epic": discord.Colour(0xA970FF),
    "legendary": discord.Colour(0xF0B232),
    "mythic": discord.Colour(0xF23F43),
}
# 등급은 어디서나 같은 색 동그라미로 보여 줍니다. 카드 띠 색과 맞춥니다.
GRADE_EMOJIS = {
    "common": "⚪",
    "uncommon": "🟢",
    "rare": "🔵",
    "epic": "🟣",
    "legendary": "🟡",
    "mythic": "🔴",
}
JUNK_EMOJI = "🥾"
DUEL_ACCENTS = {
    "pending": ACCENT_INFO,
    "active": ACCENT_WATER,
    "settled": ACCENT_GOLD,
    "declined": ACCENT_MUTED,
    "expired": ACCENT_MUTED,
}
RANK_MEDALS = {1: "🥇", 2: "🥈", 3: "🥉"}
DEX_PAGE_SIZE = 10
# 이 시각부터 띄운 병 편지는 건지면 채널에 공개합니다(입력창 안내가 바뀐 배포 뒤로 넉넉히 잡음).
PUBLIC_BOTTLES_SINCE = datetime(2026, 12, 13, 9, 0, tzinfo=UTC)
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

    `bottle_secret`이면 병 편지 내용을 빼고, 채널 낚시 소식에 따로 공개합니다.
    """
    if reel.outcome == "too_early":
        card = Card(
            "💨 너무 일찍 들었다...",
            "찌가 움직이기도 전에 들어서 물고기가 달아났어요.",
            ACCENT_DANGER,
            header=header,
            thumbnail=thumbnail,
        )
    elif reel.outcome == "missed" or reel.fish is None:
        card = Card(
            "💨 놓쳤다...",
            "너무 늦게 들었어요. 다음엔 조금 더 빨리!",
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
    """잡은 물고기 카드입니다. 띠 색이 등급 색이고, 공지할 만한 결과는 제목을 크게 씁니다."""
    junk = fish.species.is_junk
    if fish.species.steals:
        accent = ACCENT_DANGER
    elif junk:
        accent = ACCENT_MUTED
    else:
        accent = GRADE_ACCENTS[fish.species.grade]
    return Card(
        f"{fish_emoji(fish)} {object_particle(fish_name(fish))} 낚았다!",
        catch_body(reel, fish, money, bottle_secret=bottle_secret),
        accent,
        None,
        large=fish.announce or fish.server_record,
        header=header,
        thumbnail=thumbnail,
    )


def catch_delta(reel: Reel) -> int:
    """이번 판에 지갑이 바뀐 만큼입니다. (보너스와 병 선물에서 뺏긴 돈을 뺀 값)"""
    fish = reel.fish
    if fish is None:
        return 0
    gift = reel.bottle.gift if reel.bottle is not None else 0
    return fish.first_catch_bonus + fish.todays_fish_bonus + gift - fish.stolen


def is_notable(reel: Reel) -> bool:
    """채널에 따로 알릴 결과인지 봅니다. 등급 기준은 서버 설정(공지 최소 등급)을 따릅니다."""
    fish = reel.fish
    if reel.outcome != "caught" or fish is None:
        return False
    if reel.bottle is not None or reel.duel_id is not None:
        return True
    return fish.announce or fish.server_record or fish.stolen > 0


def catch_body(reel: Reel, fish: CaughtFish, money: Money, *, bottle_secret: bool = False) -> str:
    """등급·길이·가치 한 줄, 기록·보너스 소식, 잔액 줄, 설명 순으로 적습니다."""
    stats = [grade_tag(fish.species), f"길이 {format_length(fish.length)}"]
    if not fish.species.steals:
        stats.append(f"가치 {money(fish.value)}")
    lines = [" · ".join(stats)]
    if fish.server_record:
        lines.append("🏆 **서버 최고 기록!**")
    elif fish.personal_record:
        lines.append("📏 내 최고 기록!")
    if fish.species.steals:
        if fish.stolen > 0:
            lines.append(f"💸 지갑을 물고 도망갔다! **-{money(fish.stolen)}**")
        else:
            lines.append("💸 지갑을 물고 도망가려 했지만 지갑이 텅 비어 있었어요.")
    if fish.first_catch:
        lines.append(f"📖 처음 잡은 물고기! 보너스 **+{money(fish.first_catch_bonus)}**")
    if fish.todays_fish_bonus > 0:
        lines.append(f"🌟 오늘의 물고기! 보너스 **+{money(fish.todays_fish_bonus)}**")
    if reel.bottle is not None:
        bottle = reel.bottle
        lines.append(f"🍾 <@{bottle.thrower_id}>님이 띄운 병 편지를 건졌어요.")
        if bottle_secret and is_public_bottle(bottle):
            lines.append("-# 편지 내용은 아래 낚시 소식에 공개돼요.")
        elif bottle_secret:
            lines.append("-# 비공개로 띄운 편지라 내용은 건진 사람에게만 보여요.")
        else:
            lines.append(bottle_text(bottle.message))
        if bottle.gift > 0:
            lines.append(f"🎁 병 안에 **{money(bottle.gift)}**이 들어 있었어요.")
    if not fish.species.steals and fish.value > 0 and is_discounted(fish.sale_parts):
        sale = reel.sale
        reason = discount_reason(fish.sale_parts, sale.sold_today, sale.tiers, money)
        lines.append(f"-# 지금 팔면 {money(fish.sale_value)} · {reason} · {reset_text(sale)}")
    if reel.balance is not None:
        lines.append(balance_line(money(reel.balance), catch_delta(reel), money))
    if fish.species.description:
        lines.append(f"-# {' '.join(fish.species.description.split())}")
    return "\n".join(lines)


def is_public_bottle(bottle: Bottle) -> bool:
    """공개 안내를 보고 띄운 편지인지 봅니다. 그 전에 띄운 편지는 약속대로 건진 사람만 봅니다."""
    return bottle.thrown_at is not None and bottle.thrown_at >= PUBLIC_BOTTLES_SINCE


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
        dot = stack_emoji(entry.species)
        if entry.caught_count == 0:
            lines.append(f"{dot} **???**\n-# └ 아직 못 잡음")
            continue
        best = format_length(entry.max_length or 0)
        lines.append(
            f"{dot} **{fish_title(entry.species)}** · {entry.caught_count:,}마리\n"
            f"-# └ 내 최고 {best} · 서버 {entry.server_count:,}마리"
        )
    return Card(
        f"📖 도감 {dex.discovered}/{dex.total}",
        "\n".join(lines) or "이 등급에는 물고기가 없습니다.",
        ACCENT_INFO if grade is None else GRADE_ACCENTS[grade],
        dex_summary(dex),
    )


def dex_summary(dex: Dex) -> str:
    """등급별로 잡은 수를 한 줄로 적습니다. (예: ⚪ 4/12 · 🟢 9/20)"""
    parts = []
    for key, dot in GRADE_EMOJIS.items():
        entries = [e for e in dex.entries if e.species.grade == key and not e.species.is_junk]
        if entries:
            caught = sum(1 for e in entries if e.caught_count > 0)
            parts.append(f"{dot} {caught}/{len(entries)}")
    return " · ".join(parts)


def fish_title(species: Species) -> str:
    """등급 꼬리표 없는 이름입니다. 변종은 ✨를 붙입니다."""
    return f"{species.name} ✨" if species.is_variant else species.name


def dex_page_count(dex: Dex, grade: str | None = None) -> int:
    return max(1, -(-len(_dex_entries(dex, grade)) // DEX_PAGE_SIZE))


def ranking_card(ranking: Ranking, me: int | str | None = None) -> Card:
    """어종별 최대 길이 순위입니다. `me`가 순위 안에 있으면 바닥 글에 적습니다."""
    lines = [
        f"{_rank_mark(rank)} **{format_length(entry.max_length)}** <@{entry.user_id}>"
        for rank, entry in enumerate(ranking.entries, start=1)
    ]
    mine = next(
        (rank for rank, e in enumerate(ranking.entries, start=1) if e.user_id == str(me)), None
    )
    footer = None if me is None else (f"내 순위: {mine}위" if mine else "내 순위: 순위 밖")
    return Card(
        f"{stack_emoji(ranking.species)} {fish_title(ranking.species)} · 최대 길이",
        "\n".join(lines) or "아직 잡은 사람이 없습니다.",
        ACCENT_GOLD,
        footer,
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
    return JUNK_EMOJI if species.is_junk else GRADE_EMOJIS[species.grade]


def grade_tag(species: Species) -> str:
    """등급 동그라미와 이름입니다. (예: 🔵 희귀, 쓰레기는 🥾 쓰레기)"""
    if species.is_junk:
        return f"{JUNK_EMOJI} 쓰레기"
    return f"{GRADE_EMOJIS[species.grade]} {GRADE_LABELS[species.grade]}"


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
