"""낚시 앱의 허브와 낚시: 던지기 → 입질 → 결과를 카드 한 장에서 이어 씁니다."""

from __future__ import annotations

import asyncio
import logging
from collections.abc import Callable
from dataclasses import dataclass, field

import discord

from azit_bot.api import ApiError
from azit_bot.fishing_api import Cast, Duel, Reel
from azit_bot.fishing_duel import update_board
from azit_bot.fishing_text import (
    GRADE_ACCENTS,
    GRADE_LABELS,
    bottle_text,
    duel_card,
    duel_progress,
    fish_emoji,
    fish_name,
    format_length,
    is_notable,
    reel_card,
    stack_emoji,
)
from azit_bot.odds_text import fishing_odds_body
from azit_bot.router import NO_MENTIONS, Deps, Key, Press, Router, button
from azit_bot.ui import (
    ACCENT_FISHING,
    ACCENT_MUTED,
    ACCENT_NEUTRAL,
    ACCENT_OK,
    Card,
    Page,
    avatar_url,
    back_button,
    gauge,
    info_button,
    notice,
    row,
)

APP = "fish"
ROW_SIZE = 5
# 챔질 시간이 끝난 뒤 네트워크 지연을 감안해 이만큼 더 기다렸다가 "도망갔다"로 닫습니다.
ESCAPE_GRACE = 1.0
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
# 유저별 직전에 잡은 물고기 한 줄입니다. 봇을 다시 켜면 비고, 그때는 안 보여 줍니다.
LAST: dict[int, str] = {}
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
) -> Page:
    """허브에서 들어간 화면 한 장입니다. `tab`이 있으면 맨 아래 줄 앞에 [돌아가기]를 붙입니다."""
    if balance is not None:
        footer = f"잔액 {balance}" if footer is None else f"{footer} · 잔액 {balance}"
    if tab is not None:
        actions = with_back(user.id, actions)
    return Page(
        title=title,
        accent=ACCENT_NEUTRAL,
        body=body,
        footer=footer,
        items=items,
        actions=actions,
        large=large,
    )


def with_back(owner: int, actions: tuple[discord.ui.Item, ...]) -> tuple[discord.ui.Item, ...]:
    """첫 버튼 줄 맨 앞에 [돌아가기]를 넣습니다. 자리가 없으면 줄을 하나 더 만듭니다."""
    back = back_button(Key(APP, "home", owner))
    for index, item in enumerate(actions):
        children = list(getattr(item, "children", []))
        if (
            children
            and len(children) < ROW_SIZE
            and all(isinstance(c, discord.ui.Button) for c in children)
        ):
            return (*actions[:index], row(back, *children), *actions[index + 1 :])
    return (*actions, row(back))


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
    """낚시 허브입니다. 위는 상태 칸, 아래는 이동 줄과 [낚시터] [낚시하기] 줄입니다."""
    storage, today, spots, wallet = await asyncio.gather(
        deps.fishing.storage(user.id),
        deps.fishing.today(user.id),
        deps.fishing.spots(user.id),
        deps.api.wallet(user.id),
    )
    money = deps.money
    unlocked = [s for s in spots.spots if s.unlocked]
    current = next((s for s in unlocked if s.key == spot), unlocked[0] if unlocked else None)
    spot_key = current.key if current is not None else spot
    rod = "없음 (처음 낚시할 때 받아요)" if storage.rod_level is None else f"+{storage.rod_level}"
    fields = [
        f"**낚싯대** {rod}",
        f"**{storage.name}** {gauge(storage.held, storage.capacity)}",
    ]
    if current is not None:
        fields.append(f"**낚시터** 🗺️ {current.name}")
    if today.species is not None:
        state = "✅ 오늘 잡음" if today.caught else f"첫 1마리 보너스 {money(today.bonus)}"
        fields.append(
            f"**오늘의 물고기** {stack_emoji(today.species)} {today.species.name} ({state})"
        )
    status = f"잔액 {money(wallet.balance)}"
    if last := LAST.get(user.id):
        status += f" · 직전 {last}"
    body = "찌를 던지고 입질이 오면 낚싯대를 드세요."
    if note:
        body = f"{note}\n{body}"
    owner = user.id
    return Page(
        title="🎣 낚시",
        accent=ACCENT_FISHING,
        body=body,
        thumbnail=avatar_url(user),
        items=(discord.ui.TextDisplay("\n".join(fields)),),
        footer=status,
        actions=(
            row(
                button(Key(APP, "storage", owner), "보관함", emoji="🧺"),
                button(Key(APP, "aquarium", owner), "수족관", emoji="🐠"),
                button(Key(APP, "dex", owner), "도감", emoji="📖"),
                button(Key(APP, "rank", owner), "순위", emoji="🏆"),
                button(Key(APP, "letters", owner), "병 편지", emoji="🍾"),
            ),
            row(
                button(
                    Key(APP, "spots", owner),
                    "낚시터",
                    emoji="🗺️",
                    style=discord.ButtonStyle.primary,
                ),
                button(
                    Key(APP, "rod", owner),
                    "낚싯대",
                    emoji="🎣",
                    style=discord.ButtonStyle.primary,
                ),
                button(
                    cast_key(owner, spot_key, round_no),
                    "낚시하기",
                    emoji="🎣",
                    style=discord.ButtonStyle.success,
                ),
                info_button(APP, owner, f"odds{SEP}{spot_key or ''}", "확률"),
            ),
        ),
    ).view()


def waiting_view(
    user: User, cast: Cast, spot: str | None, round_no: int, *, bitten: bool
) -> discord.ui.LayoutView:
    """찌 화면입니다. 입질 전후로 같은 버튼 ID를 써서 바뀌는 순간 누른 옛 버튼도 챔질로 받습니다.

    입질이 오면 제목에 주인 멘션을 넣어 메시지를 강조하고 버튼만 초록으로 바꿉니다.
    """
    reel = reel_key(user.id, cast.cast_id, spot, round_no)
    where = cast.spot_name
    if last := LAST.get(user.id):
        where += f" · 직전 {last}"
    body = where
    if cast.rod_granted and not bitten:
        body += "\n처음 낚시라 +0 낚싯대를 받았어요."
    style = discord.ButtonStyle.success if bitten else discord.ButtonStyle.secondary
    return Page(
        title=f"❗ <@{user.id}> 입질!" if bitten else "🎐 찌를 지켜보는 중...",
        accent=ACCENT_OK if bitten else ACCENT_NEUTRAL,
        body=body,
        footer=None if bitten else "너무 일찍 들면 물고기가 달아나요",
        actions=(row(button(reel, "낚싯대 들기", emoji="🎣", style=style)),),
        large=bitten,
    ).view()


def bite_mentions(user_id: int) -> discord.AllowedMentions:
    """입질 수정에만 주인 멘션을 허용합니다. 수정이라 알림 없이 강조만 됩니다."""
    return discord.AllowedMentions(users=[discord.Object(user_id)])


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
    """챔질 결과입니다. 띠 색이 등급 색이고 [다시 던지기]가 같은 자리에 있습니다."""
    duel_line = None if duel is None else duel_progress(duel, user.id, deps.money)
    card = reel_card(reel, deps.money, "", duel_line=duel_line, bottle_secret=True)
    buttons: list[discord.ui.Item] = [
        button(
            cast_key(user.id, spot, round_no + 1),
            "다시 던지기",
            emoji="🎣",
            style=discord.ButtonStyle.success,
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
                buttons.append(button(sell, f"팔기 {deps.money(fish.sale_value)}", emoji="💰"))
            if not fish.species.is_junk:
                buttons.append(button(keep, "수족관에", emoji="🐠"))
    buttons.append(back_button(Key(APP, "home", user.id, spot or "")))
    return Page(
        title=card.title,
        accent=card.accent,
        body=card.body,
        footer=round_label(round_no),
        actions=(row(*buttons),),
        large=card.large,
    ).view()


def last_line(reel: Reel, money: Callable[[int], str]) -> str | None:
    """다음 판 카드에 적을 직전 물고기 한 줄입니다. (예: 🔵 붕어 34.2cm)"""
    fish = reel.fish
    if reel.outcome != "caught" or fish is None:
        return None
    return f"{fish_emoji(fish)} {fish_name(fish)} {format_length(fish.length)}"


def announce_text(reel: Reel, user_id: int) -> str | None:
    """채널에 따로 알릴 소식 한 줄입니다. 알릴 게 없으면 None입니다."""
    fish = reel.fish
    if not is_notable(reel) or fish is None:
        return None
    news: list[str] = []
    if fish.announce and not fish.species.is_junk:
        news.append(f"{GRADE_LABELS[fish.species.grade]} 등급")
    if fish.server_record:
        news.append("서버 신기록!")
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
                allowed_mentions=bite_mentions(interaction.user.id),
            )
        except discord.HTTPException as err:
            log.warning("failed to show bite: %s", err.status)
            return
    try:
        await deps.fishing.shown(interaction.user.id, cast.cast_id)
    except ApiError as err:
        log.warning("failed to mark bite as shown: %s", err.code)
    await asyncio.sleep(cast.window_ms / 1000 + ESCAPE_GRACE)
    async with live.lock:
        if live.reeled:
            return
        live.reeled = True
    # 챔질 시간 안에 안 누른 판은 물고기가 도망간 것으로 닫습니다.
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


@Router.route(APP, "home")
async def on_home(press: Press) -> None:
    await press.show_from(lambda: home(press.deps, press.user, press.arg or None))


@Router.route(APP, "fish")
async def on_fish(press: Press) -> None:
    """옛 카드의 [낚시] 탭입니다."""
    await press.show_from(lambda: home(press.deps, press.user))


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
        if line := last_line(reel, deps.money):
            LAST[user.id] = line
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
            fish = reel.fish
            accent = (
                GRADE_ACCENTS[fish.species.grade]
                if fish is not None and not fish.species.is_junk
                else ACCENT_FISHING
            )
            await followup.send(
                view=notice(Card("🎉 낚시 소식", text, accent)), allowed_mentions=NO_MENTIONS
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
        note = f"💰 방금 잡은 물고기를 **{deps.money(sale.payout)}**에 팔았어요."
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
