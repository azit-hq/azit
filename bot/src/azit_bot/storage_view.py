from collections.abc import Awaitable, Callable
from typing import TYPE_CHECKING

import discord

from azit_bot.api import ApiError
from azit_bot.fishing_api import Sale, SellPreview, SellTarget, Storage
from azit_bot.fishing_text import (
    format_enhancement,
    format_length,
    format_sale,
    species_label,
    stack_emoji,
)
from azit_bot.fishing_views import PanelView
from azit_bot.sale_text import is_discounted, merge_sales, sale_confirm_text
from azit_bot.storage_text import (
    FILTERS,
    SORTS,
    FishGroup,
    arrange,
    group_card,
    group_stacks,
    page_count,
    page_of,
    storage_card,
)
from azit_bot.ui import Card, send_error

if TYPE_CHECKING:
    from azit_bot.fishing import Fishing

type Callback = Callable[[discord.Interaction], Awaitable[None]]


class StorageView(PanelView):
    """어종별로 묶은 보관함과 필터·정렬·쪽 넘기기, 어종별 팔기·전시"""

    reopen_kind = "storage"

    def __init__(
        self, cog: Fishing, owner: discord.User | discord.Member, storage: Storage
    ) -> None:
        super().__init__(cog, owner)
        self.storage = storage
        self.filter_key = "all"
        self.sort_key = "value"
        self.page = 0
        # 상세 화면에서 보고 있는 어종
        self.species_id: int | None = None
        self.confirm_all = False
        # 어종 팔기가 깎일 때 한 번 더 묻는 동안: (제일 큰 것 남기기, 미리보기)
        self.pending: tuple[bool, SellPreview] | None = None
        self.render()

    def groups(self) -> list[FishGroup]:
        return arrange(group_stacks(self.storage.stacks), self.filter_key, self.sort_key)

    def selected(self) -> FishGroup | None:
        if self.species_id is None:
            return None
        groups = group_stacks(self.storage.stacks)
        return next((g for g in groups if g.species.id == self.species_id), None)

    def card(self) -> Card:
        group = self.selected()
        if group is not None:
            return group_card(group, self.cog.money)
        return storage_card(
            self.storage,
            self.groups(),
            self.cog.money,
            self.owner.display_name,
            filter_key=self.filter_key,
            page=self.page,
        )

    async def reload(self) -> None:
        self.confirm_all = False
        self.pending = None
        self.storage = await self.cog.fishing.storage(self.owner_id)
        self.page = min(self.page, page_count(self.groups()) - 1)

    def controls(self) -> list[discord.ui.Item]:
        group = self.selected()
        if group is not None and self.pending is not None:
            keep_longest, preview = self.pending
            note = discord.ui.TextDisplay(sale_confirm_text(preview, self.cog.money))
            return [note, self.group_confirm_row(keep_longest, preview)]
        if group is not None:
            return [self.group_row(group)]
        groups = self.groups()
        items: list[discord.ui.Item] = [
            discord.ui.ActionRow(self.filter_select()),
            discord.ui.ActionRow(self.sort_select()),
        ]
        shown = page_of(groups, self.page)
        if shown:
            items.append(discord.ui.ActionRow(self.species_select(shown)))
        pages = page_count(groups)
        if pages > 1:
            items.append(self.page_row(pages))
        items.append(self.confirm_row() if self.confirm_all else self.button_row())
        items.append(self.nav_row("storage"))
        return items

    def filter_select(self) -> discord.ui.Select:
        select: discord.ui.Select = discord.ui.Select(
            placeholder="등급",
            options=[
                discord.SelectOption(label=label, value=key, default=key == self.filter_key)
                for key, (label, _) in FILTERS.items()
            ],
        )

        async def pick(interaction: discord.Interaction) -> None:
            self.filter_key = select.values[0]
            self.page = 0
            await self.redraw(interaction)

        select.callback = pick
        return select

    def sort_select(self) -> discord.ui.Select:
        select: discord.ui.Select = discord.ui.Select(
            placeholder="정렬",
            options=[
                discord.SelectOption(label=label, value=key, default=key == self.sort_key)
                for key, label in SORTS.items()
            ],
        )

        async def pick(interaction: discord.Interaction) -> None:
            self.sort_key = select.values[0]
            self.page = 0
            await self.redraw(interaction)

        select.callback = pick
        return select

    def species_select(self, shown: list[FishGroup]) -> discord.ui.Select:
        select: discord.ui.Select = discord.ui.Select(
            placeholder="어종 고르기 → 팔기·수족관",
            options=[
                discord.SelectOption(
                    label=f"{species_label(g.species)} {g.quantity:,}마리"[:100],
                    description=f"최대 {format_length(g.longest.length)}"[:100],
                    value=str(g.species.id),
                    emoji=stack_emoji(g.species),
                )
                for g in shown
            ],
        )

        async def pick(interaction: discord.Interaction) -> None:
            self.species_id = int(select.values[0])
            await self.redraw(interaction)

        select.callback = pick
        return select

    def page_row(self, pages: int) -> discord.ui.ActionRow:
        prev = discord.ui.Button(emoji="◀️", disabled=self.page == 0)
        prev.callback = self.turn(-1)
        label = discord.ui.Button(label=f"{self.page + 1}/{pages}", disabled=True)
        after = discord.ui.Button(emoji="▶️", disabled=self.page + 1 >= pages)
        after.callback = self.turn(1)
        return discord.ui.ActionRow(prev, label, after)

    def turn(self, step: int) -> Callback:
        async def callback(interaction: discord.Interaction) -> None:
            self.page += step
            await self.redraw(interaction)

        return callback

    def button_row(self) -> discord.ui.ActionRow:
        money = self.cog.money
        has_fish = bool(self.storage.stacks)
        sell_all = discord.ui.Button(
            label=f"전부 팔기 {money(self.storage.sell_all_value)}" if has_fish else "전부 팔기",
            emoji="💰",
            style=discord.ButtonStyle.success,
            disabled=not has_fish,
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
        confirm = discord.ui.Button(
            label=f"정말 전부 팔기 {self.cog.money(self.storage.sell_all_value)}",
            style=discord.ButtonStyle.danger,
        )
        confirm.callback = self.sell_all
        cancel = discord.ui.Button(label="취소", style=discord.ButtonStyle.secondary)
        cancel.callback = self.cancel
        return discord.ui.ActionRow(confirm, cancel)

    def group_row(self, group: FishGroup) -> discord.ui.ActionRow:
        sell = discord.ui.Button(
            label=f"{group.quantity:,}마리 전부 팔기",
            emoji="💰",
            style=discord.ButtonStyle.success,
        )
        sell.callback = self.sell_group(keep_longest=False)
        row: discord.ui.ActionRow = discord.ui.ActionRow(sell)
        if group.quantity > 1:
            keep = discord.ui.Button(label="제일 큰 것 빼고 팔기", emoji="💰")
            keep.callback = self.sell_group(keep_longest=True)
            row.add_item(keep)
        display = discord.ui.Button(label="제일 큰 것 수족관에", emoji="🐠")
        display.callback = self.display_longest
        back = discord.ui.Button(label="보관함", emoji="↩️", style=discord.ButtonStyle.secondary)
        back.callback = self.back
        row.add_item(display)
        row.add_item(back)
        return row

    def group_confirm_row(self, keep_longest: bool, preview: SellPreview) -> discord.ui.ActionRow:
        confirm = discord.ui.Button(
            label=f"그래도 팔기 {self.cog.money(preview.payout)}",
            emoji="💰",
            style=discord.ButtonStyle.danger,
        )
        confirm.callback = self.sell_group_confirmed(keep_longest)
        cancel = discord.ui.Button(label="취소", style=discord.ButtonStyle.secondary)
        cancel.callback = self.cancel_group_sale
        return discord.ui.ActionRow(confirm, cancel)

    async def back(self, interaction: discord.Interaction) -> None:
        self.pending = None
        self.species_id = None
        await self.redraw(interaction)

    async def ask_sell_all(self, interaction: discord.Interaction) -> None:
        self.confirm_all = True
        await self.redraw(interaction)

    async def cancel(self, interaction: discord.Interaction) -> None:
        self.confirm_all = False
        await self.redraw(interaction)

    async def sell_all(self, interaction: discord.Interaction) -> None:
        async def sell() -> str:
            sale = await self.cog.fishing.sell(self.owner_id, str(interaction.id), {"kind": "all"})
            return format_sale(sale, self.cog.money)

        await self.act(interaction, sell)

    def sell_group(self, *, keep_longest: bool) -> Callback:
        async def callback(interaction: discord.Interaction) -> None:
            await self.exclusive(lambda: self.check_group_sale(interaction, keep_longest))

        return callback

    async def check_group_sale(self, interaction: discord.Interaction, keep_longest: bool) -> None:
        """판매가가 깎이면 바로 팔지 않고 받는 금액과 까닭을 보여 주며 한 번 더 묻습니다."""
        group = self.selected()
        targets = [] if group is None else sell_targets(group, keep_longest=keep_longest)
        preview: SellPreview | None = None
        if targets:
            try:
                preview = await self.cog.fishing.preview_sell(self.owner_id, targets)
            except ApiError as err:
                await send_error(interaction, err.message)
                return
        if preview is not None and is_discounted(preview.parts):
            self.pending = (keep_longest, preview)
            await self.redraw(interaction)
            return
        await self.run_action(
            interaction, lambda: self.sell_species(interaction, keep_longest=keep_longest)
        )

    def sell_group_confirmed(self, keep_longest: bool) -> Callback:
        async def callback(interaction: discord.Interaction) -> None:
            self.pending = None
            await self.act(
                interaction, lambda: self.sell_species(interaction, keep_longest=keep_longest)
            )

        return callback

    async def cancel_group_sale(self, interaction: discord.Interaction) -> None:
        self.pending = None
        await self.redraw(interaction)

    async def sell_species(self, interaction: discord.Interaction, *, keep_longest: bool) -> str:
        """고른 어종을 길이별 묶음마다 팝니다. 중간에 실패하면 거기까지 판 결과를 알립니다."""
        # 화면을 연 뒤 낚시나 다른 판매로 수량이 바뀌었을 수 있어 지금 수량을 다시 받습니다.
        self.storage = await self.cog.fishing.storage(self.owner_id)
        group = self.selected()
        targets = [] if group is None else sell_targets(group, keep_longest=keep_longest)
        if group is None or not targets:
            raise ApiError("FISH_NOT_FOUND", "팔 물고기가 없습니다.")
        sales: list[Sale] = []
        for index, target in enumerate(targets):
            try:
                sales.append(
                    await self.cog.fishing.sell(self.owner_id, f"{interaction.id}-{index}", target)
                )
            except ApiError:
                if not sales:
                    raise
                break
        if not keep_longest:
            self.species_id = None
        return format_sale(merge_sales(sales), self.cog.money, species_label(group.species))

    async def display_longest(self, interaction: discord.Interaction) -> None:
        group = self.selected()
        if group is None:
            return
        stack = group.longest

        async def display() -> str:
            slot = await self.cog.fishing.put_in_aquarium(
                self.owner_id, str(interaction.id), stack.species.id, stack.length
            )
            name = f"{species_label(stack.species)} {format_length(stack.length)}"
            return f"🐠 {name}을(를) 수족관에 넣었습니다. (`#{slot.id}`)"

        await self.act(interaction, display)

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


def sell_targets(group: FishGroup, *, keep_longest: bool) -> list[SellTarget]:
    """어종 하나를 팔 묶음 목록입니다. `keep_longest`면 제일 긴 한 마리를 남깁니다."""
    targets: list[SellTarget] = []
    for stack in group.stacks:
        quantity = stack.quantity
        if keep_longest and stack is group.longest:
            quantity -= 1
        if quantity > 0:
            targets.append(
                {
                    "kind": "stack",
                    "species_id": stack.species.id,
                    "length": stack.length,
                    "quantity": quantity,
                }
            )
    return targets
