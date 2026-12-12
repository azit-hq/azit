import asyncio
import logging
from collections.abc import Awaitable, Callable
from typing import TYPE_CHECKING

import discord

from azit_bot.api import ApiError
from azit_bot.fishing_api import (
    Aquarium,
    Cast,
    Dex,
    Duel,
    Reel,
    SellTarget,
    Spots,
    Storage,
)
from azit_bot.fishing_text import (
    GRADE_LABELS,
    aquarium_card,
    dex_card,
    dex_page_count,
    duel_card,
    format_enhancement,
    format_length,
    format_sale,
    parse_stack_value,
    reel_card,
    species_label,
    spot_line,
    stack_emoji,
    stack_value,
    storage_card,
)
from azit_bot.ui import (
    ACCENT_DANGER,
    ACCENT_SUCCESS,
    ACCENT_WATER,
    Card,
    OwnedLayoutView,
    card_view,
    container,
    send_error,
)

if TYPE_CHECKING:
    from azit_bot.fishing import Fishing

# 입질 뒤 이 시간 안에 아무도 누르지 않으면 봇이 대신 챔질해서 판을 끝냅니다.
REEL_TIMEOUT = 60.0
# 결과 카드의 버튼은 이 시간이 지나면 사라집니다.
RESULT_TIMEOUT = 180.0
VIEW_TIMEOUT = 300.0
# 셀렉트 메뉴 한 개에 넣을 수 있는 선택지 수입니다.
SELECT_LIMIT = 25
# 조작 화면에는 최근 조작 결과를 이만큼만 남깁니다.
NOTE_LIMIT = 3
NO_MENTIONS = discord.AllowedMentions.none()
# 낚시터 하나가 컴포넌트 세 개를 써서 메시지 한도(40개)를 넘지 않는 개수입니다.
SPOT_LIMIT = 10
LETTER_MAX_LENGTH = 1000

log = logging.getLogger(__name__)

type Editable = discord.InteractionMessage | discord.WebhookMessage


class CastView(OwnedLayoutView):
    """찌를 던진 뒤 입질을 기다리는 화면"""

    def __init__(
        self, cog: Fishing, angler: discord.User | discord.Member, cast: Cast, spot: str | None
    ) -> None:
        super().__init__(angler.id, timeout=cast.wait_ms / 1000 + REEL_TIMEOUT)
        self.cog = cog
        self.angler = angler
        self.cast = cast
        self.spot = spot
        self.bitten = False
        self.message: Editable | None = None
        # 입질 표시와 챔질 결과가 같은 메시지를 고치므로
        # 늦게 온 입질 화면이 결과를 덮지 않게 합니다.
        self.lock = asyncio.Lock()
        self.render()

    def render(self) -> None:
        if self.bitten:
            card = Card(
                "❗ 입질이 왔습니다!",
                "찌가 쑥 들어갔습니다. 지금 챔질하세요!",
                ACCENT_SUCCESS,
                self.footer(),
            )
            button = discord.ui.Button(label="챔질!", emoji="🎣", style=discord.ButtonStyle.success)
        else:
            body = "찌가 물 위에 떠 있습니다..."
            if self.cast.rod_granted:
                body += "\n처음 낚시라 +0 낚싯대를 받았습니다."
            card = Card(f"🌊 {self.cast.spot_name}", body, ACCENT_WATER, self.footer())
            button = discord.ui.Button(
                label="낚싯대 들기", emoji="🎣", style=discord.ButtonStyle.secondary
            )
        button.callback = self.reel
        self.clear_items()
        self.add_item(container(card, discord.ui.ActionRow(button)))

    def footer(self) -> str:
        return (
            f"{self.angler.display_name}님의 낚싯대 +{self.cast.rod_level}"
            " · 너무 일찍 들면 물고기가 달아나요"
        )

    async def show_bite(self) -> bool:
        """입질 화면으로 바꿉니다. 이미 챔질했거나 고치지 못했으면 False입니다."""
        async with self.lock:
            if self.message is None or self.is_finished():
                return False
            self.bitten = True
            self.render()
            try:
                await self.message.edit(view=self)
            except discord.HTTPException as err:
                log.warning("failed to show bite: %s", err.status)
                return False
            return True

    async def reel(self, interaction: discord.Interaction) -> None:
        self.stop()
        async with self.lock:
            try:
                result = await self.cog.fishing.reel(
                    self.owner_id, str(interaction.id), self.cast.cast_id
                )
                await self.cog.currency.refresh(self.owner_id)
            except ApiError as err:
                await interaction.response.edit_message(view=self.error_view(err.message))
                return
            view = ResultView(self.cog, self.angler, self.cast, self.spot, result)
            await interaction.response.edit_message(view=view, allowed_mentions=NO_MENTIONS)
            view.message = interaction.message

    async def on_timeout(self) -> None:
        if self.message is None:
            return
        async with self.lock:
            try:
                result = await self.cog.fishing.reel(
                    self.owner_id, f"timeout-{self.cast.cast_id}", self.cast.cast_id
                )
                view: discord.ui.LayoutView = ResultView(
                    self.cog, self.angler, self.cast, self.spot, result
                )
            except ApiError as err:
                view = self.error_view(err.message)
            if isinstance(view, ResultView):
                view.message = self.message
            try:
                await self.message.edit(view=view, allowed_mentions=NO_MENTIONS)
            except discord.HTTPException as err:
                log.warning("failed to close fishing cast: %s", err.status)

    def error_view(self, message: str) -> discord.ui.LayoutView:
        return card_view(Card("⚠️ 낚시를 마치지 못했습니다", message, ACCENT_DANGER, self.footer()))


class ResultView(OwnedLayoutView):
    """챔질 결과와 다시 던지기·팔기·수족관 버튼"""

    def __init__(
        self,
        cog: Fishing,
        angler: discord.User | discord.Member,
        cast: Cast,
        spot: str | None,
        result: Reel,
    ) -> None:
        super().__init__(angler.id, timeout=RESULT_TIMEOUT)
        self.cog = cog
        self.angler = angler
        self.spot = spot
        self.card = reel_card(result, cog.money, angler.display_name, cast.spot_name)
        self.fish = result.fish if result.outcome == "caught" else None
        self.notes: list[str] = []
        self.recast_used = False
        self.message: Editable | None = None
        self.render(buttons=True)

    def render(self, *, buttons: bool) -> None:
        extra: list[discord.ui.Item] = [discord.ui.TextDisplay(n) for n in self.notes]
        if buttons:
            extra.append(self.button_row())
        self.clear_items()
        self.add_item(container(self.card, *extra))

    def button_row(self) -> discord.ui.ActionRow:
        recast = discord.ui.Button(
            label="다시 던지기",
            emoji="🎣",
            style=discord.ButtonStyle.primary,
            disabled=self.recast_used,
        )
        recast.callback = self.recast
        row: discord.ui.ActionRow = discord.ui.ActionRow(recast)
        if self.fish is not None:
            sell = discord.ui.Button(label="팔기", emoji="💰", style=discord.ButtonStyle.success)
            sell.callback = self.sell
            keep = discord.ui.Button(
                label="수족관에 넣기", emoji="🐠", style=discord.ButtonStyle.secondary
            )
            keep.callback = self.keep
            row.add_item(sell)
            row.add_item(keep)
        return row

    async def recast(self, interaction: discord.Interaction) -> None:
        async def recast() -> None:
            self.recast_used = True
            self.render(buttons=True)
            await interaction.response.edit_message(view=self, allowed_mentions=NO_MENTIONS)
            if await self.cog.run_cast(interaction, self.spot, followup=True):
                return
            self.recast_used = False
            self.render(buttons=True)
            await interaction.edit_original_response(view=self, allowed_mentions=NO_MENTIONS)

        await self.exclusive(recast)

    async def sell(self, interaction: discord.Interaction) -> None:
        await self.exclusive(lambda: self.sell_fish(interaction))

    async def sell_fish(self, interaction: discord.Interaction) -> None:
        fish = self.fish
        if fish is None:
            return
        target: SellTarget = {
            "kind": "stack",
            "species_id": fish.species.id,
            "length": fish.length,
            "quantity": 1,
        }
        try:
            sale = await self.cog.fishing.sell(self.owner_id, str(interaction.id), target)
            await self.cog.currency.refresh(self.owner_id)
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        money = self.cog.money
        await self.settle(
            interaction,
            f"💰 **{money(sale.payout)}**에 팔았습니다. (잔액 {money(sale.balance)})",
        )

    async def keep(self, interaction: discord.Interaction) -> None:
        await self.exclusive(lambda: self.keep_fish(interaction))

    async def keep_fish(self, interaction: discord.Interaction) -> None:
        fish = self.fish
        if fish is None:
            return
        try:
            slot = await self.cog.fishing.put_in_aquarium(
                self.owner_id, str(interaction.id), fish.species.id, fish.length
            )
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        await self.settle(interaction, f"🐠 수족관에 넣었습니다. (`#{slot.id}`)")

    async def settle(self, interaction: discord.Interaction, note: str) -> None:
        """물고기를 처분했으니 팔기·수족관 버튼을 없앱니다."""
        self.fish = None
        self.notes.append(note)
        self.render(buttons=True)
        await interaction.response.edit_message(view=self, allowed_mentions=NO_MENTIONS)

    async def on_timeout(self) -> None:
        if self.message is None:
            return
        self.render(buttons=False)
        try:
            await self.message.edit(view=self, allowed_mentions=NO_MENTIONS)
        except discord.HTTPException as err:
            log.warning("failed to close fishing result: %s", err.status)


class PanelView(OwnedLayoutView):
    """조작 결과를 몇 줄 남기며 다시 그리는 화면"""

    def __init__(self, cog: Fishing, owner: discord.User | discord.Member) -> None:
        super().__init__(owner.id, timeout=VIEW_TIMEOUT)
        self.cog = cog
        self.owner = owner
        self.notes: list[str] = []
        self.message: Editable | None = None

    def card(self) -> Card:
        raise NotImplementedError

    def controls(self) -> list[discord.ui.Item]:
        return []

    async def reload(self) -> None:
        """조작 뒤 화면에 보일 데이터를 다시 받아 옵니다."""

    def render(self, *, controls: bool = True) -> None:
        extra: list[discord.ui.Item] = [
            discord.ui.TextDisplay(note) for note in self.notes[-NOTE_LIMIT:]
        ]
        if controls:
            extra.extend(self.controls())
        self.clear_items()
        self.add_item(container(self.card(), *extra))

    async def redraw(self, interaction: discord.Interaction) -> None:
        self.render()
        await interaction.response.edit_message(view=self, allowed_mentions=NO_MENTIONS)

    async def act(
        self, interaction: discord.Interaction, action: Callable[[], Awaitable[str]]
    ) -> None:
        """조작을 실행하고 결과 한 줄을 남긴 뒤 화면을 다시 불러옵니다."""
        await self.exclusive(lambda: self.run_action(interaction, action))

    async def run_action(
        self, interaction: discord.Interaction, action: Callable[[], Awaitable[str]]
    ) -> None:
        await interaction.response.defer()
        try:
            self.notes.append(await action())
            await self.cog.currency.refresh(self.owner_id)
        except ApiError as err:
            await interaction.followup.send(err.message, ephemeral=True)
        try:
            await self.reload()
        except ApiError as err:
            log.warning("failed to reload fishing panel: %s", err.code)
        self.render()
        await interaction.edit_original_response(view=self, allowed_mentions=NO_MENTIONS)

    async def on_timeout(self) -> None:
        if self.message is None:
            return
        self.render(controls=False)
        try:
            await self.message.edit(view=self, allowed_mentions=NO_MENTIONS)
        except discord.HTTPException as err:
            log.warning("failed to close fishing panel: %s", err.status)


class StorageView(PanelView):
    """보관함 화면과 판매·업그레이드·강화 조작"""

    def __init__(
        self, cog: Fishing, owner: discord.User | discord.Member, storage: Storage
    ) -> None:
        super().__init__(cog, owner)
        self.storage = storage
        self.confirm_all = False
        self.render()

    def card(self) -> Card:
        return storage_card(self.storage, self.cog.money, self.owner.display_name)

    async def reload(self) -> None:
        self.confirm_all = False
        self.storage = await self.cog.fishing.storage(self.owner_id)

    def controls(self) -> list[discord.ui.Item]:
        money = self.cog.money
        items: list[discord.ui.Item] = []
        stacks = self.storage.stacks[:SELECT_LIMIT]
        if stacks:
            select: discord.ui.Select = discord.ui.Select(
                placeholder="팔 물고기 고르기 (여러 개 가능)",
                max_values=len(stacks),
                options=[
                    discord.SelectOption(
                        label=f"{species_label(s.species)} {format_length(s.length)}"[:100],
                        description=f"{s.quantity:,}마리 · 마리당 {money(s.value)}"[:100],
                        value=stack_value(s),
                        emoji=stack_emoji(s.species),
                    )
                    for s in stacks
                ],
            )

            async def sell_selected(interaction: discord.Interaction) -> None:
                await self.act(interaction, lambda: self.sell_stacks(interaction, select.values))

            select.callback = sell_selected
            items.append(discord.ui.ActionRow(select))
        items.append(self.confirm_row() if self.confirm_all else self.button_row())
        return items

    def button_row(self) -> discord.ui.ActionRow:
        money = self.cog.money
        sell_all = discord.ui.Button(
            label="전부 팔기",
            emoji="💰",
            style=discord.ButtonStyle.success,
            disabled=not self.storage.stacks,
        )
        sell_all.callback = self.ask_sell_all
        cost = self.storage.next_upgrade_cost
        upgrade = discord.ui.Button(
            label="보관함 업그레이드" if cost is None else f"보관함 업그레이드 {money(cost)}",
            emoji="⬆️",
            disabled=cost is None,
        )
        upgrade.callback = self.upgrade
        enhance_info = self.storage.next_enhance
        enhance = discord.ui.Button(
            label="낚싯대 강화"
            if enhance_info is None
            else f"낚싯대 강화 {money(enhance_info.cost)}",
            emoji="✨",
            disabled=enhance_info is None,
        )
        enhance.callback = self.enhance
        return discord.ui.ActionRow(sell_all, upgrade, enhance)

    def confirm_row(self) -> discord.ui.ActionRow:
        confirm = discord.ui.Button(label="정말 전부 팔기", style=discord.ButtonStyle.danger)
        confirm.callback = self.sell_all
        cancel = discord.ui.Button(label="취소", style=discord.ButtonStyle.secondary)
        cancel.callback = self.cancel
        return discord.ui.ActionRow(confirm, cancel)

    async def ask_sell_all(self, interaction: discord.Interaction) -> None:
        self.confirm_all = True
        await self.redraw(interaction)

    async def cancel(self, interaction: discord.Interaction) -> None:
        self.confirm_all = False
        await self.redraw(interaction)

    async def sell_all(self, interaction: discord.Interaction) -> None:
        async def sell() -> str:
            sale = await self.cog.fishing.sell(self.owner_id, str(interaction.id), {"kind": "all"})
            return f"💰 {format_sale(sale, self.cog.money)}"

        await self.act(interaction, sell)

    async def sell_stacks(self, interaction: discord.Interaction, values: list[str]) -> str:
        """고른 묶음을 하나씩 다 팝니다. 중간에 실패하면 거기까지 판 결과를 알립니다."""
        # 화면을 연 뒤 낚시나 다른 판매로 수량이 바뀌었을 수 있어 지금 수량을 다시 받습니다.
        self.storage = await self.cog.fishing.storage(self.owner_id)
        quantities = {stack_value(s): s.quantity for s in self.storage.stacks}
        sold = payout = 0
        balance: int | None = None
        for index, value in enumerate(values):
            parsed = parse_stack_value(value)
            if parsed is None or value not in quantities:
                continue
            species_id, length = parsed
            target: SellTarget = {
                "kind": "stack",
                "species_id": species_id,
                "length": length,
                "quantity": quantities[value],
            }
            try:
                sale = await self.cog.fishing.sell(
                    self.owner_id, f"{interaction.id}-{index}", target
                )
            except ApiError:
                if sold == 0:
                    raise
                break
            sold, payout, balance = sold + sale.sold, payout + sale.payout, sale.balance
        money = self.cog.money
        tail = "" if balance is None else f" (잔액: {money(balance)})"
        return f"💰 물고기 {sold:,}마리를 {money(payout)}에 팔았습니다.{tail}"

    async def upgrade(self, interaction: discord.Interaction) -> None:
        async def upgrade() -> str:
            up = await self.cog.fishing.upgrade_storage(self.owner_id, str(interaction.id))
            return f"⬆️ 보관함을 {up.level}단계로 올렸습니다. (비용 {self.cog.money(up.cost)})"

        await self.act(interaction, upgrade)

    async def enhance(self, interaction: discord.Interaction) -> None:
        async def enhance() -> str:
            result = await self.cog.fishing.enhance_rod(self.owner_id, str(interaction.id))
            return format_enhancement(result, self.cog.money)

        await self.act(interaction, enhance)


class DexView(PanelView):
    """등급 필터와 쪽 넘기기가 있는 도감"""

    def __init__(self, cog: Fishing, owner: discord.User | discord.Member, dex: Dex) -> None:
        super().__init__(cog, owner)
        self.dex = dex
        self.grade: str | None = None
        self.page = 0
        self.render()

    def card(self) -> Card:
        return dex_card(self.dex, self.owner.display_name, grade=self.grade, page=self.page)

    def controls(self) -> list[discord.ui.Item]:
        select: discord.ui.Select = discord.ui.Select(
            placeholder="등급 고르기",
            options=[discord.SelectOption(label="전체", value="all", default=self.grade is None)]
            + [
                discord.SelectOption(label=label, value=grade, default=self.grade == grade)
                for grade, label in GRADE_LABELS.items()
            ],
        )

        async def pick(interaction: discord.Interaction) -> None:
            value = select.values[0]
            self.grade = None if value == "all" else value
            self.page = 0
            await self.redraw(interaction)

        select.callback = pick
        pages = dex_page_count(self.dex, self.grade)
        prev = discord.ui.Button(emoji="◀️", disabled=self.page == 0)
        prev.callback = self.turn(-1)
        label = discord.ui.Button(label=f"{self.page + 1}/{pages}", disabled=True)
        after = discord.ui.Button(emoji="▶️", disabled=self.page + 1 >= pages)
        after.callback = self.turn(1)
        return [discord.ui.ActionRow(select), discord.ui.ActionRow(prev, label, after)]

    def turn(self, step: int) -> Callable[[discord.Interaction], Awaitable[None]]:
        async def callback(interaction: discord.Interaction) -> None:
            self.page += step
            await self.redraw(interaction)

        return callback


class SpotsView(PanelView):
    """낚시터 목록과 바로 낚시하기·열기 버튼"""

    def __init__(self, cog: Fishing, owner: discord.User | discord.Member, spots: Spots) -> None:
        super().__init__(cog, owner)
        self.spots = spots
        self.render()

    def card(self) -> Card:
        return Card("🗺️ 낚시터", accent=ACCENT_WATER)

    async def reload(self) -> None:
        self.spots = await self.cog.fishing.spots(self.owner_id)

    def controls(self) -> list[discord.ui.Item]:
        items: list[discord.ui.Item] = []
        for spot in self.spots.spots[:SPOT_LIMIT]:
            if spot.unlocked:
                button = discord.ui.Button(
                    label="여기서 낚시", emoji="🎣", style=discord.ButtonStyle.primary
                )
                button.callback = self.fish_at(spot.key)
            else:
                button = discord.ui.Button(label="열기", emoji="🔓")
                button.callback = self.unlock(spot.key, spot.name)
            items.append(discord.ui.Section(spot_line(spot, self.cog.money), accessory=button))
        return items

    def fish_at(self, key: str) -> Callable[[discord.Interaction], Awaitable[None]]:
        async def callback(interaction: discord.Interaction) -> None:
            await self.cog.run_cast(interaction, key, followup=False)

        return callback

    def unlock(self, key: str, name: str) -> Callable[[discord.Interaction], Awaitable[None]]:
        async def callback(interaction: discord.Interaction) -> None:
            async def unlock() -> str:
                up = await self.cog.fishing.unlock_spot(self.owner_id, str(interaction.id), key)
                return f"🗺️ {name}을(를) 열었습니다. (비용 {self.cog.money(up.cost)})"

            await self.act(interaction, unlock)

        return callback


class AquariumView(PanelView):
    """수족관과 꺼내기·칸 늘리기 조작"""

    def __init__(
        self, cog: Fishing, owner: discord.User | discord.Member, aquarium: Aquarium
    ) -> None:
        super().__init__(cog, owner)
        self.aquarium = aquarium
        self.render()

    def card(self) -> Card:
        return aquarium_card(self.aquarium, self.cog.money, self.owner.display_name)

    async def reload(self) -> None:
        self.aquarium = await self.cog.fishing.aquarium(self.owner_id)

    def controls(self) -> list[discord.ui.Item]:
        items: list[discord.ui.Item] = []
        fish = self.aquarium.fish[:SELECT_LIMIT]
        if fish:
            select: discord.ui.Select = discord.ui.Select(
                placeholder="보관함으로 꺼낼 물고기 고르기",
                options=[
                    discord.SelectOption(
                        label=f"#{f.id} {species_label(f.species)} {format_length(f.length)}"[:100],
                        value=str(f.id),
                        emoji=stack_emoji(f.species),
                    )
                    for f in fish
                ],
            )

            async def take(interaction: discord.Interaction) -> None:
                slot = int(select.values[0])

                async def take_out() -> str:
                    taken = await self.cog.fishing.take_from_aquarium(
                        self.owner_id, str(interaction.id), slot
                    )
                    return f"🧺 `#{taken.id}` 물고기를 보관함으로 꺼냈습니다."

                await self.act(interaction, take_out)

            select.callback = take
            items.append(discord.ui.ActionRow(select))
        cost = self.aquarium.next_expand_cost
        expand = discord.ui.Button(
            label="칸 늘리기" if cost is None else f"칸 늘리기 {self.cog.money(cost)}",
            emoji="📐",
            disabled=cost is None,
        )
        expand.callback = self.expand
        items.append(discord.ui.ActionRow(expand))
        return items

    async def expand(self, interaction: discord.Interaction) -> None:
        async def expand() -> str:
            up = await self.cog.fishing.expand_aquarium(self.owner_id, str(interaction.id))
            return f"📐 수족관을 {up.level}단계로 넓혔습니다. (비용 {self.cog.money(up.cost)})"

        await self.act(interaction, expand)


class LetterModal(discord.ui.Modal, title="🍾 병 편지 쓰기"):
    """병 편지 내용을 받는 입력창"""

    body: discord.ui.Label = discord.ui.Label(
        text="편지 내용",
        description="누군가 낚시하다가 건져 읽게 됩니다.",
        component=discord.ui.TextInput(
            style=discord.TextStyle.paragraph, min_length=1, max_length=LETTER_MAX_LENGTH
        ),
    )

    def __init__(self, cog: Fishing) -> None:
        super().__init__()
        self.cog = cog

    async def on_submit(self, interaction: discord.Interaction) -> None:
        assert isinstance(self.body.component, discord.ui.TextInput)
        await self.cog.throw_letter(interaction, self.body.component.value)


class DuelView(discord.ui.LayoutView):
    """대결 신청 카드와 수락·거절 버튼"""

    def __init__(self, cog: Fishing, duel: Duel) -> None:
        timeout = max((duel.accept_by - discord.utils.utcnow()).total_seconds(), 1.0)
        super().__init__(timeout=timeout)
        self.cog = cog
        self.duel = duel
        self.message: Editable | None = None
        note = f"<@{duel.opponent_id}>님, 낚시 대결 신청이 왔습니다!"
        accept = discord.ui.Button(label="수락", emoji="⚔️", style=discord.ButtonStyle.success)
        accept.callback = self.accept
        decline = discord.ui.Button(label="거절", style=discord.ButtonStyle.secondary)
        decline.callback = self.decline
        self.add_item(
            container(duel_card(duel, cog.money, note), discord.ui.ActionRow(accept, decline))
        )

    async def interaction_check(self, interaction: discord.Interaction) -> bool:
        allowed = {self.duel.opponent_id, self.duel.challenger_id}
        if str(interaction.user.id) not in allowed:
            await send_error(interaction, "이 대결의 참가자가 아닙니다.")
            return False
        return True

    async def accept(self, interaction: discord.Interaction) -> None:
        if str(interaction.user.id) != self.duel.opponent_id:
            await send_error(interaction, "신청받은 사람만 수락할 수 있습니다.")
            return
        try:
            duel = await self.cog.fishing.accept_duel(
                interaction.user.id, str(interaction.id), self.duel.id
            )
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        self.stop()
        card = duel_card(duel, self.cog.money, "`/낚시 시작`으로 대결을 시작하세요!")
        await interaction.response.edit_message(view=card_view(card), allowed_mentions=NO_MENTIONS)

    async def decline(self, interaction: discord.Interaction) -> None:
        try:
            duel = await self.cog.fishing.decline_duel(interaction.user.id, self.duel.id)
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        self.stop()
        await interaction.response.edit_message(
            view=card_view(duel_card(duel, self.cog.money)), allowed_mentions=NO_MENTIONS
        )

    async def on_timeout(self) -> None:
        if self.message is None:
            return
        expired = self.duel.model_copy(update={"status": "expired"})
        try:
            await self.message.edit(
                view=card_view(duel_card(expired, self.cog.money)), allowed_mentions=NO_MENTIONS
            )
        except discord.HTTPException as err:
            log.warning("failed to close duel offer: %s", err.status)
