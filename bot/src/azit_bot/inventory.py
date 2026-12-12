from __future__ import annotations

from collections.abc import Awaitable, Callable
from typing import TYPE_CHECKING

import discord
from discord import app_commands
from discord.ext import commands

from azit_bot.api import ApiError, AzitClient
from azit_bot.api import Inventory as InventoryData
from azit_bot.fishing_api import Storage
from azit_bot.fishing_views import PANELS, VIEW_TIMEOUT
from azit_bot.storage_text import fish_summary, format_items
from azit_bot.ui import Card, OwnedLayoutView, container, send_error

if TYPE_CHECKING:
    from azit_bot.fishing import Fishing

_ = app_commands.locale_str
NO_MENTIONS = discord.AllowedMentions.none()


class Inventory(commands.Cog):
    """인벤토리 명령어"""

    def __init__(self, api: AzitClient, fishing: Fishing) -> None:
        self.api = api
        self.fishing = fishing

    @app_commands.command(name=_("inventory"), description=_("Show your items"))
    async def inventory(self, interaction: discord.Interaction) -> None:
        user = interaction.user
        try:
            inventory = await self.api.inventory(user.id)
            storage = await self.fishing.fishing.storage(user.id)
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        view = InventoryView(self.fishing, user, inventory, storage)
        await interaction.response.send_message(view=view, allowed_mentions=NO_MENTIONS)
        view.message = await interaction.original_response()


class InventoryView(OwnedLayoutView):
    """아이템 목록과 물고기 요약, 보관함·도감·수족관으로 가는 버튼"""

    def __init__(
        self,
        fishing: Fishing,
        owner: discord.User | discord.Member,
        inventory: InventoryData,
        storage: Storage,
    ) -> None:
        super().__init__(owner.id, timeout=VIEW_TIMEOUT)
        self.fishing = fishing
        self.message: discord.InteractionMessage | None = None
        self.card = inventory_card(inventory, storage, fishing.money, owner.display_name)
        self.render(buttons=True)

    def render(self, *, buttons: bool) -> None:
        self.clear_items()
        extra: list[discord.ui.Item] = [self.nav_row()] if buttons else []
        self.add_item(container(self.card, *extra))

    def nav_row(self) -> discord.ui.ActionRow:
        row: discord.ui.ActionRow = discord.ui.ActionRow()
        for key, (label, emoji) in PANELS.items():
            button = discord.ui.Button(
                label=label, emoji=emoji, style=discord.ButtonStyle.secondary
            )
            button.callback = self.go_to(key)
            row.add_item(button)
        return row

    def go_to(self, key: str) -> Callable[[discord.Interaction], Awaitable[None]]:
        async def callback(interaction: discord.Interaction) -> None:
            await self.fishing.switch_panel(interaction, key, self)

        return callback

    async def on_timeout(self) -> None:
        if self.message is None:
            return
        self.render(buttons=False)
        try:
            await self.message.edit(view=self, allowed_mentions=NO_MENTIONS)
        except discord.HTTPException:
            return


def inventory_card(
    inventory: InventoryData,
    storage: Storage,
    money: Callable[[int], str],
    owner: str,
) -> Card:
    """물고기는 한 줄로 요약하고 나머지 아이템을 보여 주는 카드입니다."""
    fish_ids = {s.species.id for s in storage.stacks}
    body = f"{format_items(inventory.entries, fish_ids)}\n\n{fish_summary(storage, money)}"
    return Card(f"🎒 {owner}님의 인벤토리", body)
