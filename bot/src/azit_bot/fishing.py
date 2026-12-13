from collections.abc import Awaitable, Callable

import discord
from discord import app_commands
from discord.ext import commands

from azit_bot import fishing_app, fishing_duel, fishing_more, fishing_storage
from azit_bot.api import ApiError
from azit_bot.fishing_app import remember_card, start_cast
from azit_bot.router import Deps, open_card
from azit_bot.ui import send_error

AUTOCOMPLETE_LIMIT = 25

_ = app_commands.locale_str


class Fishing(commands.GroupCog, group_name=_("fishing"), group_description=_("Go fishing")):
    """낚시 앱을 여는 명령어. 한 사람당 낚시 카드는 하나라서 새로 열면 옛 카드를 접습니다."""

    def __init__(self, deps: Deps) -> None:
        self.deps = deps
        # 유저 우클릭 → 앱 메뉴입니다. Cog 안에는 둘 수 없어서 봇이 트리에 직접 등록합니다.
        self.duel_menu = app_commands.ContextMenu(name=_("Fishing duel"), callback=self.duel_with)
        super().__init__()

    @app_commands.command(name=_("start"), description=_("Cast your line"))
    @app_commands.describe(spot=_("Fishing spot"))
    @app_commands.rename(spot=_("spot"))
    async def start(self, interaction: discord.Interaction, spot: str | None = None) -> None:
        if await start_cast(self.deps, interaction, spot, 1, new_card=True):
            await remember_card(interaction)

    @app_commands.command(name=_("home"), description=_("Open the fishing hub"))
    async def home(self, interaction: discord.Interaction) -> None:
        await self.open(interaction, lambda: fishing_app.home(self.deps, interaction.user))

    @app_commands.command(name=_("storage"), description=_("Show your storage box and sell fish"))
    async def storage(self, interaction: discord.Interaction) -> None:
        await self.open(interaction, lambda: fishing_storage.storage(self.deps, interaction.user))

    @app_commands.command(name=_("dex"), description=_("Show your fish dex"))
    async def dex(self, interaction: discord.Interaction) -> None:
        await self.open(interaction, lambda: fishing_more.dex(self.deps, interaction.user))

    @app_commands.command(name=_("aquarium"), description=_("Show your aquarium"))
    async def aquarium(self, interaction: discord.Interaction) -> None:
        await self.open(interaction, lambda: fishing_more.aquarium(self.deps, interaction.user))

    @app_commands.command(name=_("ranking"), description=_("Show the longest catches of a fish"))
    @app_commands.describe(fish=_("Fish species"))
    @app_commands.rename(fish=_("fish"))
    async def ranking(self, interaction: discord.Interaction, fish: str | None = None) -> None:
        if fish is not None and not fish.isdecimal():
            await send_error(interaction, "목록에서 어종을 골라 주세요.")
            return
        species = None if fish is None else int(fish)
        await self.open(
            interaction, lambda: fishing_more.rank(self.deps, interaction.user, species)
        )

    @ranking.autocomplete("fish")
    async def ranking_autocomplete(
        self, interaction: discord.Interaction, current: str
    ) -> list[app_commands.Choice[str]]:
        try:
            dex = await self.deps.fishing.dex(interaction.user.id)
        except ApiError:
            return []
        return [
            app_commands.Choice(name=e.species.name, value=str(e.species.id))
            for e in dex.entries
            if e.server_count > 0 and current in e.species.name
        ][:AUTOCOMPLETE_LIMIT]

    @start.autocomplete("spot")
    async def spot_autocomplete(
        self, interaction: discord.Interaction, current: str
    ) -> list[app_commands.Choice[str]]:
        try:
            spots = await self.deps.fishing.spots(interaction.user.id)
        except ApiError:
            return []
        return [
            app_commands.Choice(name=spot.name, value=spot.key)
            for spot in spots.spots
            if spot.unlocked and (current in spot.name or current in spot.key)
        ][:AUTOCOMPLETE_LIMIT]

    @app_commands.command(name=_("duel"), description=_("Challenge someone to a fishing duel"))
    @app_commands.describe(opponent=_("Member to challenge"), stake=_("Stake for each player"))
    @app_commands.rename(opponent=_("opponent"), stake=_("stake"))
    async def duel(
        self,
        interaction: discord.Interaction,
        opponent: discord.Member,
        stake: app_commands.Range[int, 0] = 0,
    ) -> None:
        await fishing_duel.challenge(self.deps, interaction, opponent, stake)

    async def duel_with(
        self, interaction: discord.Interaction, user: discord.User | discord.Member
    ) -> None:
        """유저 우클릭 메뉴의 낚시 대결 신청입니다."""
        await interaction.response.send_modal(fishing_duel.StakeModal(self.deps, user))

    @app_commands.command(name=_("delete_letter"), description=_("Delete a message in a bottle"))
    @app_commands.describe(letter=_("Letter number"))
    @app_commands.rename(letter=_("letter"))
    async def delete_letter(
        self, interaction: discord.Interaction, letter: app_commands.Range[int, 1]
    ) -> None:
        permissions = getattr(interaction.user, "guild_permissions", None)
        if permissions is None or not permissions.manage_messages:
            await send_error(interaction, "메시지 관리 권한이 필요합니다.")
            return
        try:
            await self.deps.fishing.delete_bottle(interaction.user.id, letter)
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        await interaction.response.send_message(
            f"🗑️ `#{letter}` 병 편지를 지웠습니다.", ephemeral=True
        )

    async def open(
        self,
        interaction: discord.Interaction,
        load: Callable[[], Awaitable[discord.ui.LayoutView]],
    ) -> None:
        if await open_card(interaction, load):
            await remember_card(interaction)
