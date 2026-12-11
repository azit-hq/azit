import asyncio
import logging
from collections.abc import Awaitable, Callable

import discord
from discord import app_commands
from discord.ext import commands

from azit_bot.api import ApiError
from azit_bot.currency import Currency
from azit_bot.fishing_api import Duel, FishingApi, LatestDuel, SellTarget, Today
from azit_bot.fishing_text import (
    format_aquarium,
    format_dex,
    format_duel,
    format_enhancement,
    format_length,
    format_ranking,
    format_reel,
    format_sale,
    format_spots,
    format_storage,
    parse_stack_value,
    species_label,
    stack_value,
)

# 입질 뒤 이 시간 안에 아무도 누르지 않으면 봇이 대신 챔질해서 판을 끝냅니다.
REEL_TIMEOUT = 60.0
AUTOCOMPLETE_LIMIT = 25
NO_MENTIONS = discord.AllowedMentions.none()
NOT_YOURS_MESSAGE = "다른 사람의 낚싯대입니다."

_ = app_commands.locale_str
log = logging.getLogger(__name__)


class Fishing(commands.GroupCog, group_name=_("fishing"), group_description=_("Go fishing")):
    """낚시 명령어"""

    def __init__(self, fishing: FishingApi, currency: Currency) -> None:
        self.fishing = fishing
        self.currency = currency
        super().__init__()

    @app_commands.command(name=_("start"), description=_("Cast your line"))
    @app_commands.describe(spot=_("Fishing spot"))
    @app_commands.rename(spot=_("spot"))
    async def start(self, interaction: discord.Interaction, spot: str | None = None) -> None:
        user = interaction.user.id
        try:
            cast = await self.fishing.cast(user, str(interaction.id), spot)
        except ApiError as err:
            await interaction.response.send_message(err.message, ephemeral=True)
            return
        view = CastView(self, user, cast.cast_id, timeout=cast.wait_ms / 1000 + REEL_TIMEOUT)
        intro = f"🎣 {cast.spot_name}에 찌를 던졌습니다. (낚싯대 +{cast.rod_level})"
        if cast.rod_granted:
            intro += "\n처음 낚시라 +0 낚싯대를 받았습니다."
        await interaction.response.send_message(f"{intro}\n입질을 기다리는 중...", view=view)
        view.message = await interaction.original_response()

        await asyncio.sleep(cast.wait_ms / 1000)
        if view.is_finished():
            return
        await view.message.edit(content=f"{intro}\n❗ **입질이 왔습니다! 지금 챔질하세요!**")
        try:
            await self.fishing.shown(user, cast.cast_id)
        except ApiError as err:
            log.warning("failed to mark bite as shown: %s", err.code)

    @app_commands.command(name=_("sell"), description=_("Sell your fish"))
    @app_commands.describe(fish=_("Fish to sell (all if empty)"), count=_("How many to sell"))
    @app_commands.rename(fish=_("fish"), count=_("count"))
    async def sell(
        self,
        interaction: discord.Interaction,
        fish: str | None = None,
        count: app_commands.Range[int, 1] = 1,
    ) -> None:
        target: SellTarget = {"kind": "all"}
        if fish is not None:
            stack = parse_stack_value(fish)
            if stack is None:
                await interaction.response.send_message(
                    "목록에서 물고기를 골라 주세요.", ephemeral=True
                )
                return
            species_id, length = stack
            target = {
                "kind": "stack",
                "species_id": species_id,
                "length": length,
                "quantity": count,
            }
        await self.respond(
            interaction,
            lambda: self.fishing.sell(interaction.user.id, str(interaction.id), target),
            lambda sale: format_sale(sale, self.money),
            refresh=True,
        )

    @sell.autocomplete("fish")
    async def sell_autocomplete(
        self, interaction: discord.Interaction, current: str
    ) -> list[app_commands.Choice[str]]:
        return await self.stack_choices(interaction, current)

    @app_commands.command(name=_("storage"), description=_("Show your storage box and rod"))
    async def storage(self, interaction: discord.Interaction) -> None:
        await self.respond(
            interaction,
            lambda: self.fishing.storage(interaction.user.id),
            lambda storage: format_storage(storage, self.money),
            ephemeral=True,
        )

    @app_commands.command(name=_("upgrade"), description=_("Upgrade your storage box or aquarium"))
    @app_commands.describe(target=_("What to upgrade"))
    @app_commands.rename(target=_("target"))
    @app_commands.choices(
        target=[
            app_commands.Choice(name=_("storage box"), value="storage"),
            app_commands.Choice(name=_("aquarium"), value="aquarium"),
        ]
    )
    async def upgrade(
        self, interaction: discord.Interaction, target: app_commands.Choice[str]
    ) -> None:
        user, key = interaction.user.id, str(interaction.id)
        call = (
            (lambda: self.fishing.upgrade_storage(user, key))
            if target.value == "storage"
            else (lambda: self.fishing.expand_aquarium(user, key))
        )
        name = "보관함" if target.value == "storage" else "수족관"
        await self.respond(
            interaction,
            call,
            lambda up: (
                f"⬆️ {name}을 {up.level}단계로 올렸습니다. "
                f"(비용 {self.money(up.cost)}, 잔액: {self.money(up.balance)})"
            ),
            refresh=True,
        )

    @app_commands.command(name=_("enhance"), description=_("Enhance your fishing rod"))
    async def enhance(self, interaction: discord.Interaction) -> None:
        await self.respond(
            interaction,
            lambda: self.fishing.enhance_rod(interaction.user.id, str(interaction.id)),
            lambda result: format_enhancement(result, self.money),
            refresh=True,
        )

    @app_commands.command(name=_("dex"), description=_("Show your fish dex"))
    async def dex(self, interaction: discord.Interaction) -> None:
        await self.respond(
            interaction, lambda: self.fishing.dex(interaction.user.id), format_dex, ephemeral=True
        )

    @app_commands.command(name=_("ranking"), description=_("Show the longest catches of a fish"))
    @app_commands.describe(fish=_("Fish species"))
    @app_commands.rename(fish=_("fish"))
    async def ranking(self, interaction: discord.Interaction, fish: str) -> None:
        if not fish.isdecimal():
            await interaction.response.send_message("목록에서 어종을 골라 주세요.", ephemeral=True)
            return
        await self.respond(
            interaction,
            lambda: self.fishing.ranking(interaction.user.id, int(fish)),
            format_ranking,
        )

    @ranking.autocomplete("fish")
    async def ranking_autocomplete(
        self, interaction: discord.Interaction, current: str
    ) -> list[app_commands.Choice[str]]:
        try:
            dex = await self.fishing.dex(interaction.user.id)
        except ApiError:
            return []
        return [
            app_commands.Choice(name=species_label(e.species), value=str(e.species.id))
            for e in dex.entries
            if e.caught_count > 0 and current in e.species.name
        ][:AUTOCOMPLETE_LIMIT]

    @app_commands.command(name=_("today"), description=_("Show today's fish"))
    async def today(self, interaction: discord.Interaction) -> None:
        def text(today: Today) -> str:
            if today.species is None:
                return "오늘의 물고기가 아직 없습니다."
            bonus = self.money(today.bonus)
            label = species_label(today.species)
            return f"🌟 오늘의 물고기는 **{label}**입니다. 오늘 처음 잡으면 보너스 {bonus}!"

        await self.respond(interaction, lambda: self.fishing.today(interaction.user.id), text)

    @app_commands.command(name=_("spots"), description=_("Show fishing spots"))
    async def spots(self, interaction: discord.Interaction) -> None:
        await self.respond(
            interaction,
            lambda: self.fishing.spots(interaction.user.id),
            lambda spots: format_spots(spots, self.money),
            ephemeral=True,
        )

    @app_commands.command(name=_("unlock"), description=_("Unlock a fishing spot"))
    @app_commands.describe(spot=_("Fishing spot"))
    @app_commands.rename(spot=_("spot"))
    async def unlock(self, interaction: discord.Interaction, spot: str) -> None:
        await self.respond(
            interaction,
            lambda: self.fishing.unlock_spot(interaction.user.id, str(interaction.id), spot),
            lambda up: (
                f"🗺️ 새 낚시터를 열었습니다. (비용 {self.money(up.cost)}, "
                f"잔액: {self.money(up.balance)})"
            ),
            refresh=True,
        )

    @start.autocomplete("spot")
    @unlock.autocomplete("spot")
    async def spot_autocomplete(
        self, interaction: discord.Interaction, current: str
    ) -> list[app_commands.Choice[str]]:
        try:
            spots = await self.fishing.spots(interaction.user.id)
        except ApiError:
            return []
        return [
            app_commands.Choice(name=spot.name, value=spot.key)
            for spot in spots.spots
            if current in spot.name or current in spot.key
        ][:AUTOCOMPLETE_LIMIT]

    @app_commands.command(name=_("aquarium"), description=_("Show your aquarium"))
    async def aquarium(self, interaction: discord.Interaction) -> None:
        await self.respond(
            interaction,
            lambda: self.fishing.aquarium(interaction.user.id),
            lambda aquarium: format_aquarium(aquarium, self.money),
        )

    @app_commands.command(name=_("display"), description=_("Put a fish in your aquarium"))
    @app_commands.describe(fish=_("Fish to display"))
    @app_commands.rename(fish=_("fish"))
    async def display(self, interaction: discord.Interaction, fish: str) -> None:
        stack = parse_stack_value(fish)
        if stack is None:
            await interaction.response.send_message(
                "목록에서 물고기를 골라 주세요.", ephemeral=True
            )
            return
        species_id, length = stack
        await self.respond(
            interaction,
            lambda: self.fishing.put_in_aquarium(
                interaction.user.id, str(interaction.id), species_id, length
            ),
            lambda slot: f"🐠 {format_length(length)} 물고기를 수족관에 넣었습니다. (`#{slot.id}`)",
        )

    @display.autocomplete("fish")
    async def display_autocomplete(
        self, interaction: discord.Interaction, current: str
    ) -> list[app_commands.Choice[str]]:
        return await self.stack_choices(interaction, current)

    @app_commands.command(name=_("retrieve"), description=_("Take a fish out of your aquarium"))
    @app_commands.describe(slot=_("Aquarium slot number"))
    @app_commands.rename(slot=_("slot"))
    async def retrieve(
        self, interaction: discord.Interaction, slot: app_commands.Range[int, 1]
    ) -> None:
        await self.respond(
            interaction,
            lambda: self.fishing.take_from_aquarium(interaction.user.id, str(interaction.id), slot),
            lambda taken: f"🧺 `#{taken.id}` 물고기를 보관함으로 꺼냈습니다.",
            ephemeral=True,
        )

    @app_commands.command(name=_("letter"), description=_("Throw a message in a bottle"))
    @app_commands.describe(message=_("Message to send"))
    @app_commands.rename(message=_("message"))
    async def letter(
        self, interaction: discord.Interaction, message: app_commands.Range[str, 1, 1000]
    ) -> None:
        await self.respond(
            interaction,
            lambda: self.fishing.throw_bottle(interaction.user.id, str(interaction.id), message),
            lambda bottle: (
                f"🍾 병 편지를 띄웠습니다. 누군가 건져 갈 거예요. (`#{bottle.id}`, "
                f"비용 {self.money(bottle.cost)}, 잔액: {self.money(bottle.balance)})"
            ),
            ephemeral=True,
            refresh=True,
        )

    @app_commands.command(name=_("delete_letter"), description=_("Delete a message in a bottle"))
    @app_commands.describe(letter=_("Letter number"))
    @app_commands.rename(letter=_("letter"))
    async def delete_letter(
        self, interaction: discord.Interaction, letter: app_commands.Range[int, 1]
    ) -> None:
        permissions = getattr(interaction.user, "guild_permissions", None)
        if permissions is None or not permissions.manage_messages:
            await interaction.response.send_message(
                "메시지 관리 권한이 필요합니다.", ephemeral=True
            )
            return
        try:
            await self.fishing.delete_bottle(interaction.user.id, letter)
        except ApiError as err:
            await interaction.response.send_message(err.message, ephemeral=True)
            return
        await interaction.response.send_message(
            f"🗑️ `#{letter}` 병 편지를 지웠습니다.", ephemeral=True
        )

    @app_commands.command(name=_("duel"), description=_("Challenge someone to a fishing duel"))
    @app_commands.describe(opponent=_("Member to challenge"), stake=_("Stake for each player"))
    @app_commands.rename(opponent=_("opponent"), stake=_("stake"))
    async def duel(
        self,
        interaction: discord.Interaction,
        opponent: discord.Member,
        stake: app_commands.Range[int, 0] = 0,
    ) -> None:
        if opponent.bot:
            await interaction.response.send_message("봇과는 대결할 수 없습니다.", ephemeral=True)
            return
        try:
            duel = await self.fishing.challenge(
                interaction.user.id, str(interaction.id), opponent.id, stake
            )
        except ApiError as err:
            await interaction.response.send_message(err.message, ephemeral=True)
            return
        view = DuelView(self, duel)
        await interaction.response.send_message(
            f"<@{opponent.id}>님, 낚시 대결 신청이 왔습니다!\n{format_duel(duel, self.money)}",
            view=view,
            allowed_mentions=discord.AllowedMentions(users=[opponent]),
        )

    @app_commands.command(name=_("duel_status"), description=_("Show your latest fishing duel"))
    async def duel_status(self, interaction: discord.Interaction) -> None:
        def text(latest: LatestDuel) -> str:
            if latest.duel is None:
                return "대결 기록이 없습니다."
            return format_duel(latest.duel, self.money)

        await self.respond(
            interaction, lambda: self.fishing.latest_duel(interaction.user.id), text, refresh=True
        )

    def money(self, amount: int) -> str:
        return self.currency.format(amount)

    async def respond[T](
        self,
        interaction: discord.Interaction,
        call: Callable[[], Awaitable[T]],
        text: Callable[[T], str],
        *,
        ephemeral: bool = False,
        refresh: bool = False,
    ) -> None:
        """API를 부르고 결과나 오류 메시지로 답합니다."""
        try:
            result = await call()
            if refresh:
                await self.currency.refresh(interaction.user.id)
        except ApiError as err:
            await interaction.response.send_message(err.message, ephemeral=True)
            return
        await interaction.response.send_message(
            text(result), ephemeral=ephemeral, allowed_mentions=NO_MENTIONS
        )

    async def stack_choices(
        self, interaction: discord.Interaction, current: str
    ) -> list[app_commands.Choice[str]]:
        try:
            storage = await self.fishing.storage(interaction.user.id)
        except ApiError:
            return []
        return [
            app_commands.Choice(
                name=f"{species_label(s.species)} {format_length(s.length)} {s.quantity}마리",
                value=stack_value(s),
            )
            for s in storage.stacks
            if current in s.species.name
        ][:AUTOCOMPLETE_LIMIT]


class CastView(discord.ui.View):
    """챔질 버튼"""

    def __init__(self, cog: Fishing, user_id: int, cast_id: str, *, timeout: float) -> None:
        super().__init__(timeout=timeout)
        self.cog = cog
        self.user_id = user_id
        self.cast_id = cast_id
        self.message: discord.InteractionMessage | None = None

    async def interaction_check(self, interaction: discord.Interaction) -> bool:
        if interaction.user.id != self.user_id:
            await interaction.response.send_message(NOT_YOURS_MESSAGE, ephemeral=True)
            return False
        return True

    @discord.ui.button(label="챔질!", style=discord.ButtonStyle.primary, emoji="🎣")
    async def reel(self, interaction: discord.Interaction, _button: discord.ui.Button) -> None:
        self.stop()
        try:
            result = await self.cog.fishing.reel(self.user_id, str(interaction.id), self.cast_id)
            await self.cog.currency.refresh(self.user_id)
        except ApiError as err:
            await interaction.response.edit_message(content=err.message, view=None)
            return
        await interaction.response.edit_message(
            content=format_reel(result, self.cog.money),
            view=None,
            allowed_mentions=NO_MENTIONS,
        )

    async def on_timeout(self) -> None:
        if self.message is None:
            return
        try:
            result = await self.cog.fishing.reel(
                self.user_id, f"timeout-{self.cast_id}", self.cast_id
            )
            content = format_reel(result, self.cog.money)
        except ApiError as err:
            content = err.message
        await self.message.edit(content=content, view=None, allowed_mentions=NO_MENTIONS)


class DuelView(discord.ui.View):
    """대결 수락·거절 버튼"""

    def __init__(self, cog: Fishing, duel: Duel) -> None:
        timeout = max((duel.accept_by - discord.utils.utcnow()).total_seconds(), 1.0)
        super().__init__(timeout=timeout)
        self.cog = cog
        self.duel = duel

    async def interaction_check(self, interaction: discord.Interaction) -> bool:
        allowed = {self.duel.opponent_id, self.duel.challenger_id}
        if str(interaction.user.id) not in allowed:
            await interaction.response.send_message("이 대결의 참가자가 아닙니다.", ephemeral=True)
            return False
        return True

    @discord.ui.button(label="수락", style=discord.ButtonStyle.success)
    async def accept(self, interaction: discord.Interaction, _button: discord.ui.Button) -> None:
        if str(interaction.user.id) != self.duel.opponent_id:
            await interaction.response.send_message(
                "신청받은 사람만 수락할 수 있습니다.", ephemeral=True
            )
            return
        try:
            duel = await self.cog.fishing.accept_duel(
                interaction.user.id, str(interaction.id), self.duel.id
            )
        except ApiError as err:
            await interaction.response.send_message(err.message, ephemeral=True)
            return
        self.stop()
        await interaction.response.edit_message(
            content=f"{format_duel(duel, self.cog.money)}\n`/낚시 시작`으로 대결을 시작하세요!",
            view=None,
            allowed_mentions=NO_MENTIONS,
        )

    @discord.ui.button(label="거절", style=discord.ButtonStyle.secondary)
    async def decline(self, interaction: discord.Interaction, _button: discord.ui.Button) -> None:
        try:
            duel = await self.cog.fishing.decline_duel(interaction.user.id, self.duel.id)
        except ApiError as err:
            await interaction.response.send_message(err.message, ephemeral=True)
            return
        self.stop()
        await interaction.response.edit_message(
            content=format_duel(duel, self.cog.money), view=None, allowed_mentions=NO_MENTIONS
        )
