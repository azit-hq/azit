"""낚시 허브에서 들어가는 도감·물고기 정보·수족관·낚시터·낚싯대·랭킹·병 편지 화면"""

from __future__ import annotations

import asyncio
import time

import discord

from azit_bot.api import ApiError
from azit_bot.fishing_api import BottleRecord
from azit_bot.fishing_app import APP, SEP, User, home, screen, short_id
from azit_bot.fishing_text import (
    GRADE_ACCENTS,
    GRADE_EMOJIS,
    GRADE_LABELS,
    dex_card,
    dex_page_count,
    fish_title,
    format_enhancement,
    format_length,
    grade_tag,
    letter_body,
    ranking_card,
    species_label,
    stack_emoji,
)
from azit_bot.router import Deps, Key, Press, Router, button, select
from azit_bot.storage_text import GRADE_ORDER
from azit_bot.ui import (
    ACCENT_FISHING,
    ACCENT_MUTED,
    Card,
    Page,
    back_button,
    notice,
    pager,
    row,
)

# 수족관·낚시터 줄에 버튼을 붙이는 최대 수입니다. 메시지 컴포넌트 한도(40개) 안에 들어갑니다.
ROW_LIMIT = 6
LETTER_MAX_LENGTH = 2000
LETTER_PAGE_SIZE = 5
LETTER_LIST_LIMIT = 50
LETTER_PREVIEW_CHARS = 20
SELECT_LIMIT = 25
NOT_CAUGHT_MESSAGE = "아직 못 잡은 물고기예요. 잡으면 정보를 볼 수 있어요."
DUEL_HELP = (
    "`/낚시 대결 @상대 판돈`이나 상대 프로필 우클릭 → 앱 → **낚시 대결 신청**으로 신청해요.\n"
    "채널에 점수판이 뜨고, 상대가 수락하면 둘 다 판돈을 맡깁니다.\n"
    "점수판의 [내 차례 던지기]로 각자 정해진 횟수만큼 낚시하고, 잡은 물고기 가치 합이 큰 사람이 "
    "판돈을 가져가요."
)


async def dex(
    deps: Deps, user: User, grade: str | None = None, page: int = 0
) -> discord.ui.LayoutView:
    """도감 목록입니다. 잡은 물고기만 골라서 정보 카드를 열 수 있습니다."""
    data = await deps.fishing.dex(user.id)
    pages = dex_page_count(data, grade)
    page = min(max(page, 0), pages - 1)
    card = dex_card(data, "", grade=grade, page=page)
    grade_arg = grade or ""
    owner = user.id
    actions: list[discord.ui.Item] = []
    caught = sorted(
        (
            e
            for e in data.entries
            if e.caught_count > 0 and (grade is None or e.species.grade == grade)
        ),
        key=lambda e: (-GRADE_ORDER[e.species.grade], e.species.name),
    )[:SELECT_LIMIT]
    if caught:
        actions.append(
            row(
                select(
                    Key(APP, "fishinfo", owner),
                    [
                        discord.SelectOption(
                            label=fish_title(e.species)[:100],
                            value=str(e.species.id),
                            emoji=stack_emoji(e.species),
                        )
                        for e in caught
                    ],
                    placeholder="물고기 고르기 (잡은 것만)",
                )
            )
        )
    actions.append(
        row(
            select(
                Key(APP, "dexgrade", owner),
                [discord.SelectOption(label="등급: 전체", value="all", default=grade is None)]
                + [
                    discord.SelectOption(
                        label=f"등급: {label}",
                        value=key,
                        emoji=GRADE_EMOJIS[key],
                        default=key == grade,
                    )
                    for key, label in GRADE_LABELS.items()
                ],
                placeholder="등급",
            )
        )
    )
    actions.append(row(back_button(Key(APP, "home", owner))))
    if pages > 1:
        actions.append(
            pager(
                lambda to, slot: Key(APP, "dex", owner, f"{grade_arg}{SEP}{to}{SEP}{slot}"),
                page,
                pages,
            )
        )
    return Page(
        title=card.title,
        accent=card.accent,
        body=card.footer,
        items=(discord.ui.TextDisplay(card.body),),
        actions=tuple(actions),
    ).view()


async def fish_info(deps: Deps, user: User, species_id: int) -> discord.ui.LayoutView:
    """물고기 정보 카드입니다. 잡은 물고기 사이를 [이전]·[다음]으로 넘깁니다."""
    data, stats = await asyncio.gather(
        deps.fishing.dex(user.id), deps.fishing.species(user.id, species_id)
    )
    money = deps.money
    caught = sorted(
        (e for e in data.entries if e.caught_count > 0),
        key=lambda e: (-GRADE_ORDER[e.species.grade], e.species.name),
    )
    ids = [e.species.id for e in caught]
    species = stats.species
    fields = [
        f"**길이** {format_length(species.min_length)} ~ {format_length(species.max_length)}",
        (
            f"**뺏어 가는 쌀** 최대 {money(stats.max_value)}"
            if species.steals
            else f"**가치** {money(stats.min_value)} ~ {money(stats.max_value)}"
        ),
        f"**서버 누적** {stats.server_count:,}마리",
        f"**내가 잡은 수** {stats.my_count:,}마리",
    ]
    if stats.first_discoverer:
        fields.append(f"**최초 발견** <@{stats.first_discoverer}>")
    if stats.most_caught:
        fields.append(
            f"**최다 포획** <@{stats.most_caught.user_id}> {stats.most_caught.value:,}마리"
        )
    if stats.longest:
        fields.append(
            f"**가장 큼** <@{stats.longest.user_id}> {format_length(stats.longest.value)}"
        )
    if stats.shortest:
        fields.append(
            f"**가장 작음** <@{stats.shortest.user_id}> {format_length(stats.shortest.value)}"
        )
    body = grade_tag(species)
    if species.description:
        body += f"\n-# {' '.join(species.description.split())}"
    owner = user.id
    index = ids.index(species_id) if species_id in ids else -1
    prev_id = ids[index - 1] if index > 0 else None
    next_id = ids[index + 1] if 0 <= index < len(ids) - 1 else None
    return Page(
        title=f"{stack_emoji(species)} {fish_title(species)}",
        accent=ACCENT_MUTED if species.is_junk else GRADE_ACCENTS[species.grade],
        body=body,
        items=(discord.ui.TextDisplay("\n".join(fields)),),
        actions=(
            row(
                button(Key(APP, "dex", owner), "도감으로", emoji="📖"),
                button(
                    Key(APP, "fishinfo", owner, f"{prev_id or ''}{SEP}p"),
                    "이전 물고기",
                    emoji="◀",
                    disabled=prev_id is None,
                ),
                button(
                    Key(APP, "fishinfo", owner, f"{next_id or ''}{SEP}n"),
                    "다음 물고기",
                    emoji="▶",
                    disabled=next_id is None,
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
        tab="spots",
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
        tab="rod",
        title="🎣 낚싯대",
        body="\n".join(lines),
        footer="강화할수록 희귀 이상 물고기가 더 잘 나와요",
        actions=tuple(actions),
        balance=money(wallet.balance),
    ).view()


async def rank(
    deps: Deps, user: User, species_id: int | None = None, grade: str | None = None
) -> discord.ui.LayoutView:
    data = await deps.fishing.dex(user.id)
    found = [e for e in data.entries if e.server_count > 0]
    if species_id is not None and grade is None:
        picked = next((e.species.grade for e in found if e.species.id == species_id), None)
        grade = picked
    caught = sorted(
        (e for e in found if grade is None or e.species.grade == grade),
        key=lambda e: (-GRADE_ORDER[e.species.grade], e.species.name),
    )[:SELECT_LIMIT]
    if caught and all(e.species.id != species_id for e in caught):
        species_id = caught[0].species.id
    body = "등급과 물고기를 고르면 서버에서 제일 긴 기록을 보여 줘요."
    footer = None
    if species_id is not None and caught:
        card = ranking_card(await deps.fishing.ranking(user.id, species_id), user.id)
        body, footer = f"{card.title}\n{card.body}", card.footer
    actions: list[discord.ui.Item] = [
        row(
            select(
                Key(APP, "rankgrade", user.id),
                [discord.SelectOption(label="등급: 전체", value="all", default=grade is None)]
                + [
                    discord.SelectOption(
                        label=f"등급: {label}",
                        value=key,
                        emoji=GRADE_EMOJIS[key],
                        default=key == grade,
                    )
                    for key, label in GRADE_LABELS.items()
                ],
                placeholder="등급",
            )
        )
    ]
    if caught:
        actions.append(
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
                    placeholder="물고기 고르기",
                )
            )
        )
    return screen(
        user, tab="rank", title="🏆 랭킹", body=body, footer=footer, actions=tuple(actions)
    ).view()


async def letters(deps: Deps, user: User, page: int = 0) -> discord.ui.LayoutView:
    """내가 띄운 편지와 건진 편지 목록입니다. 한 통이 한 줄이고, 내용은 골라서 나에게만 보입니다."""
    data = await deps.fishing.bottles(user.id, LETTER_LIST_LIMIT)
    me = str(user.id)
    mine = [b for b in data.bottles if b.thrower_id == me or b.found_at is not None]
    thrown = [b for b in mine if b.thrower_id == me]
    pages = max(1, -(-len(mine) // LETTER_PAGE_SIZE))
    page = min(max(page, 0), pages - 1)
    shown = mine[page * LETTER_PAGE_SIZE : (page + 1) * LETTER_PAGE_SIZE]
    owner = user.id
    lines = [_letter_line(b, me) for b in shown]
    actions: list[discord.ui.Item] = []
    if shown:
        actions.append(
            row(
                select(
                    Key(APP, "readletter", owner),
                    [
                        discord.SelectOption(
                            label=_letter_label(b, me),
                            value=str(b.id),
                            emoji="📤" if b.thrower_id == me else "📥",
                        )
                        for b in shown
                    ],
                    placeholder="편지 열어 보기",
                )
            )
        )
    actions.append(
        row(
            back_button(Key(APP, "home", owner)),
            button(
                Key(APP, "letter", owner),
                "편지 띄우기",
                emoji="✉️",
                style=discord.ButtonStyle.success,
            ),
        )
    )
    if pages > 1:
        actions.append(
            pager(lambda to, slot: Key(APP, "letters", owner, f"{to}{SEP}{slot}"), page, pages)
        )
    return Page(
        title="🍾 병 편지",
        body=f"내가 띄운 편지 {len(thrown)}통 · 건진 편지 {len(mine) - len(thrown)}통",
        items=(discord.ui.TextDisplay("\n".join(lines) or "아직 편지가 없어요."),),
        footer="아직 떠다니는 편지는 내용을 숨기고, 고른 편지는 나에게만 보이는 창으로 읽어요",
        actions=tuple(actions),
    ).view()


def _letter_line(bottle: BottleRecord, me: str) -> str:
    """편지 한 통을 한 줄로 줍니다. 아직 아무도 못 건진 편지는 내용을 감춥니다."""
    if bottle.thrower_id == me:
        stamp = int(bottle.thrown_at.timestamp())
        if bottle.found_by is None:
            return f"📤 **#{bottle.id}** · <t:{stamp}:d> · 🌊 떠다니는 중"
        return (
            f"📤 **#{bottle.id}** · <t:{stamp}:d> · 🎣 <@{bottle.found_by}> · "
            f"{_preview(bottle.message)}"
        )
    stamp = int(bottle.found_at.timestamp()) if bottle.found_at is not None else 0
    return (
        f"📥 **#{bottle.id}** · <t:{stamp}:d> · <@{bottle.thrower_id}> · {_preview(bottle.message)}"
    )


def _letter_label(bottle: BottleRecord, me: str) -> str:
    if bottle.thrower_id == me and bottle.found_by is None:
        return f"#{bottle.id} 떠다니는 중"
    return f"#{bottle.id} {_preview(bottle.message)}"


def _preview(message: str) -> str:
    one_line = " ".join(message.split())
    if len(one_line) <= LETTER_PREVIEW_CHARS:
        return one_line
    return one_line[:LETTER_PREVIEW_CHARS] + "…"


class LetterModal(discord.ui.Modal, title="🍾 병 편지 쓰기"):
    """병 편지 내용을 받는 입력창. 내용은 낚은 사람의 결과 카드에 모두에게 보입니다."""

    def __init__(self, deps: Deps) -> None:
        super().__init__()
        self.deps = deps
        self.add_item(
            discord.ui.TextDisplay(
                "띄우는 데 쌀이 들어요. 누군가 낚으면 "
                "그 사람의 낚시 카드에 모두가 볼 수 있게 올라가요."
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
    grade, _, rest = press.arg.partition(SEP)
    page = rest.partition(SEP)[0]
    page_no = int(page) if page.lstrip("-").isdecimal() else 0
    await press.show_from(lambda: dex(press.deps, press.user, grade or None, page_no))


@Router.route(APP, "dexgrade")
async def on_dex_grade(press: Press) -> None:
    grade = press.values[0] if press.values else "all"
    await press.show_from(lambda: dex(press.deps, press.user, None if grade == "all" else grade, 0))


@Router.route(APP, "fishinfo")
async def on_fish_info(press: Press) -> None:
    picked = press.values[0] if press.values else press.arg.partition(SEP)[0]
    if not picked.isdecimal():
        return
    species_id = int(picked)
    try:
        dex_data = await press.deps.fishing.dex(press.user.id)
    except ApiError as err:
        await press.error(err.message)
        return
    if not any(e.species.id == species_id and e.caught_count > 0 for e in dex_data.entries):
        await press.error(NOT_CAUGHT_MESSAGE)
        return
    await press.show_from(lambda: fish_info(press.deps, press.user, species_id))


@Router.route(APP, "letters")
async def on_letters(press: Press) -> None:
    page = press.arg.partition(SEP)[0]
    page_no = int(page) if page.lstrip("-").isdecimal() else 0
    await press.show_from(lambda: letters(press.deps, press.user, page_no))


@Router.route(APP, "readletter")
async def on_read_letter(press: Press) -> None:
    picked = press.values[0] if press.values else press.arg
    deps, me = press.deps, str(press.user.id)
    try:
        data = await deps.fishing.bottles(press.user.id, LETTER_LIST_LIMIT)
    except ApiError as err:
        await press.error(err.message)
        return
    bottle = next((b for b in data.bottles if str(b.id) == picked), None)
    if bottle is None:
        await press.error("편지를 찾지 못했어요.")
        return
    title = (
        f"📤 내가 띄운 편지 #{bottle.id}"
        if bottle.thrower_id == me
        else f"📥 <@{bottle.thrower_id}>님의 편지 #{bottle.id}"
    )
    await press.private(notice(Card(title, letter_body(bottle.message), ACCENT_FISHING)))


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
    """옛 카드의 [더보기] 탭입니다. 지금은 허브가 그 자리입니다."""
    await press.show_from(lambda: home(press.deps, press.user))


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


@Router.route(APP, "rankgrade")
async def on_rank_grade(press: Press) -> None:
    grade = press.values[0] if press.values else "all"
    await press.show_from(
        lambda: rank(press.deps, press.user, None, None if grade == "all" else grade)
    )


@Router.route(APP, "letter")
async def on_letter(press: Press) -> None:
    await press.interaction.response.send_modal(LetterModal(press.deps))


@Router.route(APP, "duelhelp")
async def on_duel_help(press: Press) -> None:
    await press.private(notice(Card("⚔️ 낚시 대결", DUEL_HELP, ACCENT_FISHING)))


def _nonce() -> str:
    """화면을 그릴 때마다 다른 멱등키 조각입니다. 같은 버튼을 두 번 눌러도 한 번만 처리됩니다."""
    return short_id(time.time_ns() // 1000)
