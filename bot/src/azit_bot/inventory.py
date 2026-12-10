import discord
from discord import app_commands
from discord.ext import commands

from azit_bot.api import ApiError, AzitClient, InventoryEntry

_ = app_commands.locale_str


class Inventory(commands.Cog):
    """인벤토리 명령어"""

    def __init__(self, api: AzitClient) -> None:
        self.api = api

    @app_commands.command(name=_("inventory"), description=_("Show your items"))
    async def inventory(self, interaction: discord.Interaction) -> None:
        try:
            inventory = await self.api.inventory(interaction.user.id)
        except ApiError as err:
            await interaction.response.send_message(err.message, ephemeral=True)
            return
        await interaction.response.send_message(format_inventory(inventory.entries), ephemeral=True)


def format_inventory(entries: list[InventoryEntry]) -> str:
    """가진 아이템 목록을 표시합니다. (예: - 낚싯대 1개)"""
    if not entries:
        return "가진 아이템이 없습니다."
    return "\n".join(f"- {entry.item.name} {entry.quantity:,}개" for entry in entries)
