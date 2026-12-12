"""낚시 앱의 도감·수족관·더보기(낚시터·낚싯대·랭킹·병 편지·대결 안내) 화면"""

from __future__ import annotations

import asyncio
import time

import discord

from azit_bot.api import ApiError
from azit_bot.fishing_app import APP, SEP, User, home, screen, short_id
from azit_bot.fishing_text import (
    GRADE_LABELS,
    dex_card,
    dex_page_count,
    format_enhancement,
    format_length,
    ranking_card,
    species_label,
    stack_emoji,
)
from azit_bot.router import Deps, Key, Press, Router, button, select
from azit_bot.storage_text import GRADE_ORDER
from azit_bot.ui import ACCENT_FISHING, Card, notice, row

# 수족관·낚시터 줄에 버튼을 붙이는 최대 수입니다. 메시지 컴포넌트 한도(40개) 안에 들어갑니다.
ROW_LIMIT = 6
LETTER_MAX_LENGTH = 1000
SELECT_LIMIT = 25
DUEL_HELP = (
    "`/낚시 대결 @상대 판돈`이나 상대 프로필 우클릭 → 앱 → **낚시 대결 신청**으로 신청해요.\n"
    "채널에 점수판이 뜨고, 상대가 수락하면 둘 다 판돈을 맡깁니다.\n"
    "점수판의 [내 차례 던지기]로 각자 정해진 횟수만큼 낚시하고, 잡은 물고기 가치 합이 큰 사람이 "
    "판돈을 가져가요."
)


async def dex(
    deps: Deps, user: User, grade: str | None = None, page: int = 0
) -> discord.ui.LayoutView:
    data = await deps.fishing.dex(user.id)
    pages = dex_page_count(data, grade)
    page = min(max(page, 0), pages - 1)
    card = dex_card(data, "", grade=grade, page=page)
    grade_arg = grade or ""
    grades = select(
        Key(APP, "dexgrade", user.id),
        [discord.SelectOption(label="전체 등급", value="all", default=grade is None)]
        + [
            discord.SelectOption(label=label, value=key, default=key == grade)
            for key, label in GRADE_LABELS.items()
        ],
        placeholder="등급",
    )
    return screen(
        user,
        "도감",
        tab="dex",
        title=f"📖 도감 {data.discovered}/{data.total}종",
        body=card.body,
        footer=card.footer,
        actions=(
            row(grades),
            row(
                button(
                    Key(APP, "dex", user.id, f"{grade_arg}{SEP}{page - 1}"),
                    "이전 쪽",
                    emoji="◀️",
                    disabled=page == 0,
                ),
                button(
                    Key(APP, "dex", user.id, f"{grade_arg}{SEP}{page + 1}"),
                    "다음 쪽",
                    emoji="▶️",
                    disabled=page >= pages - 1,
                ),
            ),
        ),
    ).view()


async def aquarium(deps: Deps, user: User, note: str | None = None) -> discord.ui.LayoutView:
    data, storage, wallet = await asyncio.gather(
        deps.fishing.aquarium(user.id), deps.fishing.storage(user.id), deps.api.wallet(user.id)
    )
    money = deps.money
    nonce = _nonce()
    items: list[discord.ui.Item] = []
    rest: list[str] = []
    for index, fish in enumerate(data.fish):
        name = f"{stack_emoji(fish.species)} {species_label(fish.species)}"
        text = f"{name} {format_length(fish.length)}"
        if index < ROW_LIMIT:
            take = button(Key(APP, "take", user.id, f"{fish.id}{SEP}{nonce}"), "빼기")
            items.append(discord.ui.Section(discord.ui.TextDisplay(text), accessory=take))
        else:
            rest.append(text)
    if rest:
        items.append(discord.ui.TextDisplay("\n".join(rest)))
    if not data.fish:
        items.append(
            discord.ui.TextDisplay("수족관이 비어 있습니다. 보관함의 물고기를 넣어 보세요.")
        )
    actions: list[discord.ui.Item] = []
    candidates = sorted(storage.stacks, key=lambda s: (-GRADE_ORDER[s.species.grade], -s.length))[
        :SELECT_LIMIT
    ]
    if candidates and len(data.fish) < data.slots:
        actions.append(
            row(
                select(
                    Key(APP, "put", user.id, nonce),
                    [
                        discord.SelectOption(
                            label=f"{species_label(s.species)} {format_length(s.length)}"[:100],
                            value=f"{s.species.id}{SEP}{s.length}",
                            emoji=stack_emoji(s.species),
                        )
                        for s in candidates
                    ],
                    placeholder="보관함에서 넣을 물고기 고르기",
                )
            )
        )
    if data.next_expand_cost is not None:
        actions.append(
            row(
                button(
                    Key(APP, "expand", user.id, nonce),
                    f"칸 늘리기 {money(data.next_expand_cost)}",
                    emoji="⬆️",
                    disabled=wallet.balance < data.next_expand_cost,
                )
            )
        )
    return screen(
        user,
        "수족관",
        tab="aquarium",
        title=f"🐠 수족관 {len(data.fish)}/{data.slots}칸",
        body=note,
        items=tuple(items),
        actions=tuple(actions),
        balance=money(wallet.balance),
    ).view()


async def more(deps: Deps, user: User) -> discord.ui.LayoutView:
    return screen(
        user,
        "더보기",
        tab="more",
        title="📋 더보기",
        body=(
            "🗺️ **낚시터** 새 낚시터 열기, 낚시터별 물고기\n"
            "🎣 **낚싯대** 강화하면 희귀한 물고기가 더 잘 나와요\n"
            "🏆 **랭킹** 어종별 제일 긴 물고기\n"
            "🍾 **병 편지** 다른 사람이 낚을 편지 띄우기\n"
            "⚔️ **대결** 판돈을 걸고 3번 낚시해 가치 합으로 승부"
        ),
        actions=(
            row(
                button(Key(APP, "spots", user.id), "낚시터", emoji="🗺️"),
                button(Key(APP, "rod", user.id), "낚싯대", emoji="🎣"),
                button(Key(APP, "rank", user.id), "랭킹", emoji="🏆"),
                button(Key(APP, "letter", user.id), "병 편지", emoji="🍾"),
                button(Key(APP, "duelhelp", user.id), "대결", emoji="⚔️"),
            ),
        ),
    ).view()


async def spots(deps: Deps, user: User, note: str | None = None) -> discord.ui.LayoutView:
    data, wallet = await asyncio.gather(deps.fishing.spots(user.id), deps.api.wallet(user.id))
    money = deps.money
    nonce = _nonce()
    items: list[discord.ui.Item] = []
    for spot in data.spots[:ROW_LIMIT]:
        if spot.unlocked:
            text = f"✅ **{spot.name}**"
            action = button(Key(APP, "fishat", user.id, spot.key), "여기서 낚시", emoji="🎣")
        else:
            text = f"🔒 {spot.name}"
            action = button(
                Key(APP, "unlock", user.id, f"{spot.key}{SEP}{nonce}"),
                f"열기 {money(spot.unlock_cost)}",
                style=discord.ButtonStyle.primary,
                disabled=wallet.balance < spot.unlock_cost,
            )
        items.append(discord.ui.Section(discord.ui.TextDisplay(text), accessory=action))
    return screen(
        user,
        "낚시터",
        tab="more",
        title="🗺️ 낚시터",
        body=note,
        items=tuple(items),
        footer="낚시터마다 나오는 물고기가 달라요",
        balance=money(wallet.balance),
    ).view()


async def rod(deps: Deps, user: User, note: str | None = None) -> discord.ui.LayoutView:
    storage, wallet = await asyncio.gather(deps.fishing.storage(user.id), deps.api.wallet(user.id))
    money = deps.money
    level = storage.rod_level
    lines = [note] if note else []
    if level is None:
        lines.append("아직 낚싯대가 없어요. 처음 낚시할 때 +0 낚싯대를 받아요.")
    else:
        lines.append(f"## 낚싯대 +{level}")
    actions: list[discord.ui.Item] = []
    enhance = storage.next_enhance
    if level is not None and enhance is not None:
        risk = (
            "실패하면 **1단계 내려가요**"
            if enhance.drops_on_failure
            else "실패해도 단계는 그대로예요"
        )
        lines.append(
            f"다음 강화 +{level} → +{level + 1} · "
            f"성공 확률 **{enhance.success_bps / 100:g}%**\n{risk}"
        )
        actions.append(
            row(
                button(
                    Key(APP, "enhance", user.id, _nonce()),
                    f"강화 {money(enhance.cost)}",
                    emoji="✨",
                    style=discord.ButtonStyle.danger
                    if enhance.drops_on_failure
                    else discord.ButtonStyle.primary,
                    disabled=wallet.balance < enhance.cost,
                )
            )
        )
    elif level is not None:
        lines.append("최고 단계입니다.")
    return screen(
        user,
        "낚싯대",
        tab="more",
        title="🎣 낚싯대",
        body="\n".join(lines),
        footer="강화할수록 희귀 이상 물고기가 더 잘 나와요",
        actions=tuple(actions),
        balance=money(wallet.balance),
    ).view()


async def rank(deps: Deps, user: User, species_id: int | None = None) -> discord.ui.LayoutView:
    data = await deps.fishing.dex(user.id)
    caught = sorted(
        (e for e in data.entries if e.server_count > 0),
        key=lambda e: (-GRADE_ORDER[e.species.grade], e.species.name),
    )[:SELECT_LIMIT]
    body = "어종을 고르면 서버에서 제일 긴 기록을 보여 줘요."
    title = "🏆 랭킹"
    if species_id is not None:
        card = ranking_card(await deps.fishing.ranking(user.id, species_id))
        title, body = card.title, card.body
    actions: tuple[discord.ui.Item, ...] = ()
    if caught:
        actions = (
            row(
                select(
                    Key(APP, "rank", user.id),
                    [
                        discord.SelectOption(
                            label=species_label(e.species)[:100],
                            value=str(e.species.id),
                            emoji=stack_emoji(e.species),
                            default=e.species.id == species_id,
                        )
                        for e in caught
                    ],
                    placeholder="어종 고르기",
                )
            ),
        )
    return screen(user, "랭킹", tab="more", title=title, body=body, actions=actions).view()


class LetterModal(discord.ui.Modal, title="🍾 병 편지 쓰기"):
    """병 편지 내용을 받는 입력창. 내용은 낚은 사람에게만 보입니다."""

    def __init__(self, deps: Deps) -> None:
        super().__init__()
        self.deps = deps
        self.add_item(
            discord.ui.TextDisplay(
                "띄우는 데 쌀이 들어요. 누군가 낚으면 그 사람에게만 한 번 보여요."
            )
        )
        self.message = discord.ui.TextInput(
            style=discord.TextStyle.paragraph, min_length=1, max_length=LETTER_MAX_LENGTH
        )
        self.add_item(discord.ui.Label(text="편지 내용", component=self.message))

    async def on_submit(self, interaction: discord.Interaction) -> None:
        deps = self.deps
        try:
            bottle = await deps.fishing.throw_bottle(
                interaction.user.id, str(interaction.id), self.message.value
            )
            await deps.currency.refresh(interaction.user.id)
        except ApiError as err:
            await interaction.response.send_message(err.message, ephemeral=True)
            return
        card = Card(
            "🍾 병 편지를 띄웠습니다",
            f"누군가 건져 갈 거예요. (`#{bottle.id}`)",
            ACCENT_FISHING,
            f"비용 {deps.money(bottle.cost)} · 잔액 {deps.money(bottle.balance)}",
        )
        await interaction.response.send_message(view=notice(card), ephemeral=True)


@Router.route(APP, "dex")
async def on_dex(press: Press) -> None:
    grade, _, page = press.arg.partition(SEP)
    page_no = int(page) if page.lstrip("-").isdecimal() else 0
    await press.show_from(lambda: dex(press.deps, press.user, grade or None, page_no))


@Router.route(APP, "dexgrade")
async def on_dex_grade(press: Press) -> None:
    grade = press.values[0] if press.values else "all"
    await press.show_from(lambda: dex(press.deps, press.user, None if grade == "all" else grade, 0))


@Router.route(APP, "aquarium")
async def on_aquarium(press: Press) -> None:
    await press.show_from(lambda: aquarium(press.deps, press.user))


@Router.route(APP, "take")
async def on_take(press: Press) -> None:
    slot, _, nonce = press.arg.partition(SEP)
    deps, user = press.deps, press.user
    try:
        await deps.fishing.take_from_aquarium(user.id, f"take-{slot}-{nonce}", int(slot))
    except ApiError as err:
        await press.error(err.message)
        return
    await press.show_from(lambda: aquarium(deps, user, "🧺 보관함으로 꺼냈어요."))


@Router.route(APP, "put")
async def on_put(press: Press) -> None:
    if not press.values:
        return
    species, _, length = press.values[0].partition(SEP)
    deps, user = press.deps, press.user
    try:
        await deps.fishing.put_in_aquarium(
            user.id, f"put-{press.arg}-{species}-{length}", int(species), int(length)
        )
    except ApiError as err:
        await press.error(err.message)
        return
    await press.show_from(lambda: aquarium(deps, user, "🐠 수족관에 넣었어요."))


@Router.route(APP, "expand")
async def on_expand(press: Press) -> None:
    deps, user = press.deps, press.user
    try:
        up = await deps.fishing.expand_aquarium(user.id, f"expand-{press.arg}")
        await deps.currency.refresh(user.id)
    except ApiError as err:
        await press.error(err.message)
        return
    note = f"⬆️ 수족관을 {up.level}단계로 넓혔어요. (비용 {deps.money(up.cost)})"
    await press.show_from(lambda: aquarium(deps, user, note))


@Router.route(APP, "more")
async def on_more(press: Press) -> None:
    await press.show_from(lambda: more(press.deps, press.user))


@Router.route(APP, "spots")
async def on_spots(press: Press) -> None:
    await press.show_from(lambda: spots(press.deps, press.user))


@Router.route(APP, "fishat")
async def on_fish_at(press: Press) -> None:
    await press.show_from(lambda: home(press.deps, press.user, press.arg or None))


@Router.route(APP, "unlock")
async def on_unlock(press: Press) -> None:
    spot, _, nonce = press.arg.rpartition(SEP)
    deps, user = press.deps, press.user
    try:
        up = await deps.fishing.unlock_spot(user.id, f"unlock-{nonce}", spot)
        await deps.currency.refresh(user.id)
    except ApiError as err:
        await press.error(err.message)
        return
    note = f"🗺️ 새 낚시터를 열었어요. (비용 {deps.money(up.cost)})"
    await press.show_from(lambda: spots(deps, user, note))


@Router.route(APP, "rod")
async def on_rod(press: Press) -> None:
    await press.show_from(lambda: rod(press.deps, press.user))


@Router.route(APP, "enhance")
async def on_enhance(press: Press) -> None:
    deps, user = press.deps, press.user
    try:
        result = await deps.fishing.enhance_rod(user.id, f"enhance-{press.arg}")
        await deps.currency.refresh(user.id)
    except ApiError as err:
        await press.error(err.message)
        return
    await press.show_from(lambda: rod(deps, user, format_enhancement(result, deps.money)))


@Router.route(APP, "rank")
async def on_rank(press: Press) -> None:
    species = int(press.values[0]) if press.values and press.values[0].isdecimal() else None
    await press.show_from(lambda: rank(press.deps, press.user, species))


@Router.route(APP, "letter")
async def on_letter(press: Press) -> None:
    await press.interaction.response.send_modal(LetterModal(press.deps))


@Router.route(APP, "duelhelp")
async def on_duel_help(press: Press) -> None:
    await press.private(notice(Card("⚔️ 낚시 대결", DUEL_HELP, ACCENT_FISHING)))


def _nonce() -> str:
    """화면을 그릴 때마다 다른 멱등키 조각입니다. 같은 버튼을 두 번 눌러도 한 번만 처리됩니다."""
    return short_id(time.time_ns() // 1000)
