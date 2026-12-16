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
from azit_bot.router import Key, button
from azit_bot.ui import (
    ACCENT_DANGER,
    ACCENT_GOLD,
    ACCENT_INFO,
    ACCENT_MUTED,
    ACCENT_WATER,
    Card,
    Page,
    balance_line,
    object_particle,
    row,
)
from azit_bot.units import Money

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


def reel_page(
    reel: Reel,
    money: Money,
    *,
    round_text: str = "",
    duel_line: str | None = None,
) -> Page:
    """챔질 결과 카드입니다. 크기는 제목 · 굵은 핵심 · 작은 부가 세 단계만 씁니다.

    위에서부터 제목, 핵심 한 줄, 부가 줄, 물고기 설명, 소식 한 줄, 구분선, 잔액 줄입니다.
    """
    if reel.outcome == "too_early":
        return _plain_result(
            reel,
            money,
            "💨 너무 일찍 들었다...",
            "찌가 움직이기도 전에 들어서 물고기가 달아났어요.",
            round_text,
            duel_line,
        )
    if reel.outcome == "missed" or reel.fish is None:
        return _plain_result(
            reel,
            money,
            "💨 물고기가 도망갔다...",
            "너무 늦게 들었어요. 입질이 오면 바로 낚싯대를 드세요!",
            round_text,
            duel_line,
        )
    fish = reel.fish
    species = fish.species
    if species.steals:
        accent = ACCENT_DANGER
        size = f"**{format_length(fish.length)}**"
        headline = (
            f"{size} · 지갑을 물고 도망갔다! **-{money(fish.stolen)}**"
            if fish.stolen > 0
            else f"{size} · 지갑이 텅 비어 있어서 아무것도 뺏기지 않았어요."
        )
    else:
        accent = ACCENT_MUTED if species.is_junk else GRADE_ACCENTS[species.grade]
        headline = f"**{format_length(fish.length)}** · **{money(fish.value)}**"
    small = " · ".join(part for part in (grade_tag(species), round_text) if part)
    quote = _quote(species.description)
    news = _news_line(reel, fish, money)
    extra = [discord.ui.TextDisplay(news)] if news else []
    return Page(
        title=f"{fish_emoji(fish)} {object_particle(fish_name(fish))} 낚았다!",
        accent=accent,
        body=f"{headline}\n-# {small}" + (f"\n{quote}" if quote else ""),
        items=(*extra, *_balance_block(reel, money, duel_line)),
        large=fish.server_record,
    )


def brag_page(fish: CaughtFish, owner_id: int) -> Page:
    """[자랑하기]로 채널에 남기는 물고기 카드입니다."""
    species = fish.species
    accent = ACCENT_MUTED if species.is_junk else GRADE_ACCENTS[species.grade]
    quote = _quote(species.description)
    return Page(
        title=f"{fish_emoji(fish)} {fish_name(fish)}",
        accent=accent,
        body=f"**{format_length(fish.length)}**\n-# {grade_tag(species)}"
        + (f"\n{quote}" if quote else ""),
        footer=f"<@{owner_id}>님이 낚았어요",
    )


def catch_delta(reel: Reel) -> int:
    """이번 판에 지갑이 바뀐 만큼입니다. (보너스와 병 선물에서 뺏긴 돈을 뺀 값)"""
    fish = reel.fish
    if fish is None:
        return 0
    gift = reel.bottle.gift if reel.bottle is not None else 0
    return fish.first_catch_bonus + fish.todays_fish_bonus + gift - fish.stolen


def letter_body(message: str) -> str:
    """편지 내용을 한 번에 인용합니다."""
    return f">>> {message}"


def letter_page(bottle: Bottle, finder_id: int) -> Page:
    """낚은 편지를 채널에 공개하는 카드입니다. 긴 편지는 앞부분과 [편지 읽기] 버튼만 올립니다."""
    body = letter_body(bottle.message + ("…" if bottle.truncated else ""))
    actions = (
        (row(button(Key("fish", "readletter", None, str(bottle.id)), "편지 읽기", emoji="🍾")),)
        if bottle.truncated
        else ()
    )
    return Page(
        title=f"🍾 <@{bottle.thrower_id}>님이 띄운 병 편지",
        accent=ACCENT_WATER,
        body=body,
        footer=f"<@{finder_id}>님이 건졌어요 · #{bottle.id}",
        actions=actions,
    )


def fish_name(fish: CaughtFish) -> str:
    variant = " ✨" if fish.species.is_variant else ""
    return f"{fish.species.name}{variant}"


def fish_emoji(fish: CaughtFish) -> str:
    return stack_emoji(fish.species)


def format_enhancement(result: Enhancement, money: Money) -> str:
    balance = f"(비용 {money(result.cost)}, 잔액: {money(result.balance)})"
    if result.success:
        text = f"✨ 강화 성공! 낚싯대 +{result.from_level} → +{result.to_level} {balance}"
        return f"{text}\n🎯 천장 도달" if result.pity else text
    streak = f"\n-# 실패 {result.fail_streak}/{result.pity_limit}"
    if result.to_level < result.from_level:
        return f"💥 강화 실패... 낚싯대 +{result.from_level} → +{result.to_level} {balance}{streak}"
    return f"💨 강화 실패... 낚싯대는 +{result.from_level} 그대로입니다. {balance}{streak}"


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
    """어종별 최대 길이 랭킹입니다. `me`가 랭킹 안에 있으면 바닥 글에 적습니다."""
    lines = [
        f"{_rank_mark(rank)} **{format_length(entry.max_length)}** <@{entry.user_id}>"
        for rank, entry in enumerate(ranking.entries, start=1)
    ]
    mine = next(
        (rank for rank, e in enumerate(ranking.entries, start=1) if e.user_id == str(me)), None
    )
    footer = None if me is None else (f"내 랭킹: {mine}위" if mine else "내 랭킹: 랭킹 밖")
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


def _plain_result(
    reel: Reel, money: Money, title: str, body: str, round_text: str, duel_line: str | None
) -> Page:
    small = f"\n-# {round_text}" if round_text else ""
    return Page(
        title=title,
        accent=ACCENT_DANGER,
        body=f"{body}{small}",
        items=_balance_block(reel, money, duel_line),
    )


def _news_line(reel: Reel, fish: CaughtFish, money: Money) -> str:
    """기록·보너스·병 편지를 한 줄에 모읍니다. 보너스는 금액까지 적습니다."""
    news: list[str] = []
    if fish.server_record:
        news.append("🏆 서버 신기록")
    elif fish.personal_record:
        news.append("📏 내 최고 기록")
    if fish.first_catch:
        news.append(f"📖 처음 잡음 **+{money(fish.first_catch_bonus)}**")
    if fish.todays_fish_bonus > 0:
        news.append(f"🌟 오늘의 물고기 **+{money(fish.todays_fish_bonus)}**")
    bottle = reel.bottle
    if bottle is not None:
        news.append(f"🍾 병 편지를 건졌어요! <@{bottle.thrower_id}>님이 띄운 편지예요")
        if bottle.gift > 0:
            news.append(f"🎁 병 속 선물 **+{money(bottle.gift)}**")
    return " · ".join(news)


def _quote(description: str) -> str:
    """물고기 설명은 인용으로 항상 보여 줍니다."""
    return "\n".join(f"> {line}" for line in description.splitlines() if line.strip())


def _balance_block(reel: Reel, money: Money, duel_line: str | None) -> tuple[discord.ui.Item, ...]:
    """구분선과 잔액 줄, 대결 점수 줄입니다."""
    if reel.balance is None and duel_line is None:
        return ()
    block: list[discord.ui.Item] = [discord.ui.Separator(spacing=discord.SeparatorSpacing.small)]
    if reel.balance is not None:
        block.append(
            discord.ui.TextDisplay(balance_line(money(reel.balance), catch_delta(reel), money))
        )
    if duel_line is not None:
        block.append(discord.ui.TextDisplay(f"-# {duel_line}"))
    return tuple(block)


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
