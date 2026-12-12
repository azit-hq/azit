"""낚시 앱의 낚시 탭: 던지기 → 입질 → 결과를 카드 한 장에서 이어 씁니다."""

from __future__ import annotations

import asyncio
import logging
from dataclasses import dataclass, field

import discord

from azit_bot.api import ApiError
from azit_bot.fishing_api import Cast, Duel, Reel
from azit_bot.fishing_duel import update_board
from azit_bot.fishing_text import (
    GRADE_LABELS,
    LARGE_GRADES,
    bottle_text,
    duel_card,
    duel_progress,
    fish_emoji,
    fish_name,
    format_length,
    is_notable,
    reel_card,
)
from azit_bot.odds_text import fishing_odds_body
from azit_bot.router import NO_MENTIONS, Deps, Key, Press, Router, button, select
from azit_bot.ui import (
    ACCENT_FISHING,
    ACCENT_MUTED,
    Card,
    Screen,
    Tabs,
    avatar_url,
    info_button,
    name_tag,
    notice,
    row,
    tab_bar,
)

APP = "fish"
TABS: Tabs = {
    "fish": ("낚시", "🎣"),
    "storage": ("보관함", "🧺"),
    "dex": ("도감", "📖"),
    "aquarium": ("수족관", "🐠"),
    "more": ("더보기", "📋"),
}
# 입질 화면을 띄운 뒤 아무도 누르지 않으면 이만큼 기다렸다가 판을 닫습니다.
REEL_TIMEOUT = 60.0
SEP = "."
FOLDED_TEXT = "🔚 이 낚시 자리는 아래로 옮겼어요."

SALE_HELP = (
    "물고기 값은 어종 가격과 길이로 정해지고, 길수록 최대 2배까지 비쌉니다.\n"
    "하루에 판 금액이 많아지면 그 뒤로는 깎인 값을 받아요. 바닥 글의 한도 안에서 팔면 정가예요.\n"
    "[팔기] 버튼은 보이는 금액 그대로만 팝니다. 그사이 보관함이 바뀌면 다시 계산해서 보여 줘요."
)

log = logging.getLogger(__name__)

type User = discord.User | discord.Member


@dataclass
class Live:
    """입질을 기다리는 판. 입질 표시와 챔질이 같은 메시지를 고치므로 순서를 맞춥니다."""

    lock: asyncio.Lock = field(default_factory=asyncio.Lock)
    reeled: bool = False


# 진행 중인 판 (cast_id → 상태). 봇을 다시 켜면 비지만 챔질은 서버가 판정하므로 그대로 됩니다.
LIVE: dict[str, Live] = {}
# 유저별로 살아 있는 낚시 카드 (채널 ID, 메시지 ID). /낚시를 다시 치면 옛 카드를 접습니다.
CARDS: dict[int, tuple[int, int]] = {}
_tasks: set[asyncio.Task[None]] = set()


def screen(
    user: User,
    *where: str,
    tab: str | None,
    title: str,
    body: str | None = None,
    footer: str | None = None,
    items: tuple[discord.ui.Item, ...] = (),
    actions: tuple[discord.ui.Item, ...] = (),
    balance: str | None = None,
    large: bool = False,
) -> Screen:
    """낚시 앱 화면 한 장입니다. `tab`이 None이면 탭 줄을 숨깁니다(대기·입질 중)."""
    return Screen(
        tag=name_tag(user.id, "낚시", *where, balance=balance),
        accent=ACCENT_FISHING,
        avatar=avatar_url(user),
        tabs=None if tab is None else tab_bar(APP, user.id, TABS, tab),
        title=title,
        body=body,
        footer=footer,
        items=items,
        actions=actions,
        large=large,
    )


def short_id(value: int) -> str:
    """버튼에 넣는 멱등키 조각입니다. 스노플레이크를 36진수로 줄입니다."""
    digits = "0123456789abcdefghijklmnopqrstuvwxyz"
    text = ""
    while value:
        value, rest = divmod(value, 36)
        text = digits[rest] + text
    return text or "0"


def cast_key(owner: int, spot: str | None, round_no: int) -> Key:
    return Key(APP, "cast", owner, f"{spot or ''}{SEP}{round_no}")


def parse_spot_round(arg: str) -> tuple[str | None, int]:
    spot, _, round_text = arg.rpartition(SEP)
    round_no = int(round_text) if round_text.isdecimal() else 1
    return spot or None, max(1, round_no)


def round_label(round_no: int) -> str:
    return f"{round_no}번째 던지기"


async def home(
    deps: Deps, user: User, spot: str | None = None, round_no: int = 1, note: str | None = None
) -> discord.ui.LayoutView:
    """낚시 탭 첫 화면입니다. 낚싯대·보관함·도감 요약과 [던지기]."""
    storage, dex, today, spots = await asyncio.gather(
        deps.fishing.storage(user.id),
        deps.fishing.dex(user.id),
        deps.fishing.today(user.id),
        deps.fishing.spots(user.id),
    )
    unlocked = [s for s in spots.spots if s.unlocked]
    current = next((s for s in unlocked if s.key == spot), unlocked[0] if unlocked else None)
    spot_key = current.key if current is not None else spot
    rod = "낚싯대 없음" if storage.rod_level is None else f"낚싯대 +{storage.rod_level}"
    lines = [
        f"{rod} · {storage.name} {storage.held:,}/{storage.capacity:,}마리 · "
        f"도감 {dex.discovered}/{dex.total}"
    ]
    if today.species is not None:
        lines.append(
            f"🌟 오늘의 물고기: **{today.species.name}** · 오늘 첫 마리 보너스 "
            f"{deps.money(today.bonus)}"
        )
    if note:
        lines.insert(0, note)
    items: list[discord.ui.Item] = []
    if len(unlocked) > 1:
        items.append(
            row(
                select(
                    Key(APP, "spot", user.id),
                    [
                        discord.SelectOption(
                            label=s.name, value=s.key, default=s.key == spot_key, emoji="🗺️"
                        )
                        for s in unlocked[:25]
                    ],
                    placeholder="낚시터 고르기",
                )
            )
        )
    title = f"🎣 {current.name}" if current is not None else "🎣 낚시"
    return screen(
        user,
        tab="fish",
        title=title,
        body="\n".join(lines),
        footer="너무 일찍 들면 물고기가 달아나요",
        items=tuple(items),
        actions=(
            row(
                button(
                    cast_key(user.id, spot_key, round_no),
                    "던지기",
                    emoji="🎣",
                    style=discord.ButtonStyle.primary,
                ),
                info_button(APP, user.id, f"odds{SEP}{spot_key or ''}", "확률·판매가"),
            ),
        ),
    ).view()


def waiting_view(
    user: User, cast: Cast, spot: str | None, round_no: int, *, bitten: bool
) -> discord.ui.LayoutView:
    """찌 화면입니다. 입질 전후로 같은 버튼 ID를 써서 바뀌는 순간 누른 옛 버튼도 챔질로 받습니다."""
    reel = reel_key(user.id, cast.cast_id, spot, round_no)
    where = (round_label(round_no), cast.spot_name)
    if bitten:
        return screen(
            user,
            *where,
            tab=None,
            title="❗ 입질!",
            body="찌가 쑥 들어갔습니다. 지금 챔질하세요!",
            actions=(row(button(reel, "챔질!", emoji="🎣", style=discord.ButtonStyle.success)),),
            large=True,
        ).view()
    body = "🎐 찌가 물 위에 떠 있습니다. 입질이 오면 버튼이 초록색으로 바뀌어요."
    if cast.rod_granted:
        body += "\n처음 낚시라 +0 낚싯대를 받았습니다."
    return screen(
        user,
        *where,
        tab=None,
        title="🎐 기다리는 중...",
        body=body,
        footer="너무 일찍 들면 물고기가 달아나요",
        actions=(row(button(reel, "낚싯대 들기", emoji="🎣")),),
    ).view()


def reel_key(owner: int, cast_id: str, spot: str | None, round_no: int) -> Key:
    key = Key(APP, "reel", owner, SEP.join([cast_id, spot or "", str(round_no)]))
    try:
        key.encode()
    except ValueError:
        # 낚시터 이름이 길면 빼고, 다음 판은 기본 낚시터로 던집니다.
        key = Key(APP, "reel", owner, SEP.join([cast_id, "", str(round_no)]))
    return key


def result_view(
    deps: Deps,
    user: User,
    reel: Reel,
    spot: str | None,
    round_no: int,
    nonce: str,
    duel: Duel | None = None,
) -> discord.ui.LayoutView:
    """챔질 결과입니다. [다시 던지기]가 같은 자리에 있어 바로 다음 판을 던집니다."""
    duel_line = None if duel is None else duel_progress(duel, user.id, deps.money)
    card = reel_card(reel, deps.money, "", duel_line=duel_line, bottle_secret=True)
    buttons: list[discord.ui.Item] = [
        button(
            cast_key(user.id, spot, round_no + 1),
            "다시 던지기",
            emoji="🎣",
            style=discord.ButtonStyle.primary,
        )
    ]
    fish = reel.fish
    if reel.outcome == "caught" and fish is not None and not fish.species.steals:
        target = SEP.join(
            [str(fish.species.id), str(fish.length), spot or "", str(round_no), nonce]
        )
        sell = Key(APP, "sell1", user.id, target)
        keep = Key(APP, "keep", user.id, target)
        if _fits(sell):
            if fish.value > 0:
                buttons.append(
                    button(
                        sell,
                        f"팔기 {deps.money(fish.sale_value)}",
                        emoji="💰",
                        style=discord.ButtonStyle.success,
                    )
                )
            if not fish.species.is_junk:
                buttons.append(button(keep, "수족관에", emoji="🐠"))
    buttons.append(info_button(APP, user.id, f"odds{SEP}{spot or ''}", "확률"))
    return screen(
        user,
        round_label(round_no),
        tab="fish",
        title=card.title,
        body=card.body,
        footer=card.footer,
        actions=(row(*buttons),),
        large=card.large,
    ).view()


def announce_text(reel: Reel, user_id: int) -> str | None:
    """채널에 따로 알릴 소식 한 줄입니다. 알릴 게 없으면 None입니다."""
    fish = reel.fish
    if not is_notable(reel) or fish is None:
        return None
    news: list[str] = []
    if not fish.species.is_junk and fish.species.grade in LARGE_GRADES:
        news.append(f"{GRADE_LABELS[fish.species.grade]} 등급")
    if fish.server_record:
        news.append("서버 신기록!")
    if fish.first_catch:
        news.append("도감 첫 발견")
    if fish.todays_fish_bonus > 0:
        news.append("오늘의 물고기")
    if reel.bottle is not None:
        news.append("병 편지를 건짐")
    if fish.stolen > 0:
        news.append("지갑을 뺏김!")
    detail = " · ".join(news)
    text = f"{fish_emoji(fish)} <@{user_id}> **{fish_name(fish)} {format_length(fish.length)}**"
    return f"{text} · {detail}" if detail else text


async def start_cast(
    deps: Deps,
    interaction: discord.Interaction,
    spot: str | None,
    round_no: int,
    *,
    new_card: bool,
) -> bool:
    """찌를 던지고 입질 표시를 예약합니다. `new_card`면 새 카드로, 아니면 누른 카드를 고칩니다."""
    user = interaction.user
    try:
        cast = await deps.fishing.cast(user.id, str(interaction.id), spot)
    except ApiError as err:
        await interaction.response.send_message(err.message, ephemeral=True)
        return False
    LIVE[cast.cast_id] = Live()
    view = waiting_view(user, cast, spot, round_no, bitten=False)
    if new_card:
        await interaction.response.send_message(view=view, allowed_mentions=NO_MENTIONS)
    else:
        await interaction.response.edit_message(view=view, allowed_mentions=NO_MENTIONS)
    task = asyncio.create_task(_bite_later(deps, interaction, cast, spot, round_no))
    _tasks.add(task)
    task.add_done_callback(_tasks.discard)
    return True


async def remember_card(interaction: discord.Interaction) -> None:
    """새로 연 낚시 카드를 기억하고, 같은 사람의 옛 카드는 접습니다."""
    try:
        message = await interaction.original_response()
    except discord.HTTPException:
        return
    old = CARDS.get(interaction.user.id)
    CARDS[interaction.user.id] = (message.channel.id, message.id)
    if old is None or old[1] == message.id:
        return
    try:
        channel = interaction.client.get_partial_messageable(old[0])
        await channel.get_partial_message(old[1]).edit(
            view=notice(Card(FOLDED_TEXT, accent=ACCENT_MUTED)), allowed_mentions=NO_MENTIONS
        )
    except discord.HTTPException as err:
        log.info("failed to fold old fishing card: %s", err.status)


async def _bite_later(
    deps: Deps, interaction: discord.Interaction, cast: Cast, spot: str | None, round_no: int
) -> None:
    await asyncio.sleep(cast.wait_ms / 1000)
    live = LIVE.get(cast.cast_id)
    if live is None:
        return
    async with live.lock:
        if live.reeled:
            return
        try:
            await interaction.edit_original_response(
                view=waiting_view(interaction.user, cast, spot, round_no, bitten=True),
                allowed_mentions=NO_MENTIONS,
            )
        except discord.HTTPException as err:
            log.warning("failed to show bite: %s", err.status)
            return
    try:
        await deps.fishing.shown(interaction.user.id, cast.cast_id)
    except ApiError as err:
        log.warning("failed to mark bite as shown: %s", err.code)
    await asyncio.sleep(REEL_TIMEOUT)
    async with live.lock:
        if live.reeled:
            return
        live.reeled = True
    # 아무도 누르지 않은 판은 놓친 것으로 닫습니다.
    try:
        reel = await deps.fishing.reel(interaction.user.id, f"reel-{cast.cast_id}", cast.cast_id)
        view = result_view(deps, interaction.user, reel, spot, round_no, short_id(interaction.id))
        await interaction.edit_original_response(view=view, allowed_mentions=NO_MENTIONS)
    except (ApiError, discord.HTTPException) as err:
        log.warning("failed to close fishing cast: %s", err)
    finally:
        LIVE.pop(cast.cast_id, None)


async def _duel_after(deps: Deps, user_id: int, reel: Reel) -> Duel | None:
    if reel.duel_id is None:
        return None
    try:
        latest = await deps.fishing.latest_duel(user_id)
    except ApiError as err:
        log.warning("failed to load duel after reel: %s", err.code)
        return None
    if latest.duel is None or latest.duel.id != reel.duel_id:
        return None
    return latest.duel


@Router.route(APP, "fish")
async def on_fish(press: Press) -> None:
    await press.show_from(lambda: home(press.deps, press.user))


@Router.route(APP, "spot")
async def on_spot(press: Press) -> None:
    spot = press.values[0] if press.values else None
    await press.show_from(lambda: home(press.deps, press.user, spot))


@Router.route(APP, "cast")
async def on_cast(press: Press) -> None:
    spot, round_no = parse_spot_round(press.arg)
    await start_cast(press.deps, press.interaction, spot, round_no, new_card=False)


@Router.route(APP, "reel")
async def on_reel(press: Press) -> None:
    cast_id, _, rest = press.arg.partition(SEP)
    spot, round_no = parse_spot_round(rest)
    deps, user = press.deps, press.user
    live = LIVE.setdefault(cast_id, Live())
    async with live.lock:
        if live.reeled:
            await press.interaction.response.defer()
            return
        live.reeled = True
        try:
            # 같은 판은 같은 멱등키라 두 번 눌러도 결과가 하나입니다.
            reel = await deps.fishing.reel(user.id, f"reel-{cast_id}", cast_id)
            await deps.currency.refresh(user.id)
        except ApiError as err:
            LIVE.pop(cast_id, None)
            await press.error(err.message)
            return
        duel = await _duel_after(deps, user.id, reel)
        nonce = short_id(press.interaction.id)
        await press.show(result_view(deps, user, reel, spot, round_no, nonce, duel))
    LIVE.pop(cast_id, None)
    await _after_reel(press, reel, duel)


async def _after_reel(press: Press, reel: Reel, duel: Duel | None) -> None:
    """채널 알림, 병 편지 내용, 대결 결과를 따로 보냅니다."""
    followup = press.interaction.followup
    deps = press.deps
    try:
        text = announce_text(reel, press.user.id)
        if text is not None:
            await followup.send(
                view=notice(Card("🎉 낚시 소식", text, ACCENT_FISHING)),
                allowed_mentions=NO_MENTIONS,
            )
        if reel.bottle is not None:
            bottle = reel.bottle
            body = bottle_text(bottle.message)
            if bottle.gift > 0:
                body += f"\n\n🎁 병 안에 **{deps.money(bottle.gift)}**이 들어 있었습니다."
            await followup.send(
                view=notice(Card(f"🍾 <@{bottle.thrower_id}>님의 병 편지", body, ACCENT_FISHING)),
                ephemeral=True,
            )
        if duel is not None:
            await update_board(press.interaction.client, deps, duel)
        if duel is not None and duel.status == "settled":
            players = [
                discord.Object(int(duel.challenger_id)),
                discord.Object(int(duel.opponent_id)),
            ]
            await followup.send(
                view=notice(duel_card(duel, deps.money)),
                allowed_mentions=discord.AllowedMentions(users=players),
            )
    except discord.HTTPException as err:
        log.warning("failed to send fishing follow-ups: %s", err.status)


@Router.route(APP, "sell1")
async def on_sell_one(press: Press) -> None:
    species, length, spot, round_no, nonce = _parse_target(press.arg)
    deps, user = press.deps, press.user
    target = {"kind": "stack", "species_id": species, "length": length, "quantity": 1}
    try:
        sale = await deps.fishing.sell(user.id, f"sell1-{nonce}", target)
        await deps.currency.refresh(user.id)
        note = (
            f"💰 방금 잡은 물고기를 **{deps.money(sale.payout)}**에 팔았어요. "
            f"(잔액 {deps.money(sale.balance)})"
        )
        view = await home(deps, user, spot, round_no + 1, note)
    except ApiError as err:
        await press.error(err.message)
        return
    await press.show(view)


@Router.route(APP, "keep")
async def on_keep(press: Press) -> None:
    species, length, spot, round_no, nonce = _parse_target(press.arg)
    deps, user = press.deps, press.user
    try:
        await deps.fishing.put_in_aquarium(user.id, f"keep-{nonce}", species, length)
        view = await home(
            deps, user, spot, round_no + 1, "🐠 방금 잡은 물고기를 수족관에 넣었어요."
        )
    except ApiError as err:
        await press.error(err.message)
        return
    await press.show(view)


@Router.route(APP, "info")
async def on_info(press: Press) -> None:
    topic, _, spot = press.arg.partition(SEP)
    deps = press.deps
    if topic == "sale":
        await press.private(notice(Card("❔ 판매가", SALE_HELP, ACCENT_FISHING)))
        return
    if topic != "odds":
        return
    try:
        odds = await deps.fishing.odds(press.user.id, spot or None)
    except ApiError as err:
        await press.error(err.message)
        return
    body = fishing_odds_body(odds, deps.money)
    body += "\n\n-# 같은 어종이라도 길수록 비쌉니다 (최대 2배)."
    await press.private(notice(Card("❔ 확률·판매가", body, ACCENT_FISHING)))


def _parse_target(arg: str) -> tuple[int, int, str | None, int, str]:
    species, length, spot, round_text, nonce = arg.split(SEP)
    return int(species), int(length), spot or None, int(round_text), nonce


def _fits(key: Key) -> bool:
    try:
        key.encode()
    except ValueError:
        return False
    return True
