import asyncio
import logging
from collections.abc import Awaitable, Callable

import discord
from discord import app_commands
from discord.ext import commands

from azit_bot.api import ApiError
from azit_bot.currency import Currency
from azit_bot.fishing_api import (
    Cast,
    Duel,
    FishingApi,
    LatestDuel,
    Reel,
    SellTarget,
    Today,
)
from azit_bot.fishing_text import (
    format_aquarium,
    format_dex,
    format_duel,
    format_enhancement,
    format_length,
    format_ranking,
    format_sale,
    format_spots,
    format_storage,
    parse_stack_value,
    reel_card,
    species_label,
    stack_value,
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

# 입질 뒤 이 시간 안에 아무도 누르지 않으면 봇이 대신 챔질해서 판을 끝냅니다.
REEL_TIMEOUT = 60.0
# 결과 카드의 버튼은 이 시간이 지나면 사라집니다.
RESULT_TIMEOUT = 180.0
AUTOCOMPLETE_LIMIT = 25
NO_MENTIONS = discord.AllowedMentions.none()

_ = app_commands.locale_str
log = logging.getLogger(__name__)

type Editable = discord.InteractionMessage | discord.WebhookMessage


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
        await self.run_cast(interaction, spot, followup=False)

    async def run_cast(
        self, interaction: discord.Interaction, spot: str | None, *, followup: bool
    ) -> None:
        """찌를 던지고 입질이 오면 화면을 바꿉니다. `followup`이면 새 메시지로 보냅니다."""
        user = interaction.user.id
        try:
            cast = await self.fishing.cast(user, str(interaction.id), spot)
        except ApiError as err:
            if followup:
                await interaction.followup.send(err.message, ephemeral=True)
            else:
                await send_error(interaction, err.message)
            return
        view = CastView(self, interaction.user, cast, spot)
        if followup:
            view.message = await interaction.followup.send(
                view=view, wait=True, allowed_mentions=NO_MENTIONS
            )
        else:
            await interaction.response.send_message(view=view, allowed_mentions=NO_MENTIONS)
            view.message = await interaction.original_response()

        await asyncio.sleep(cast.wait_ms / 1000)
        if view.is_finished():
            return
        await view.show_bite()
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

    async def show_bite(self) -> None:
        if self.message is None:
            return
        self.bitten = True
        self.render()
        await self.message.edit(view=self)

    async def reel(self, interaction: discord.Interaction) -> None:
        self.stop()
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
        view.message = await interaction.original_response()

    async def on_timeout(self) -> None:
        if self.message is None:
            return
        try:
            result = await self.cog.fishing.reel(
                self.owner_id, f"timeout-{self.cast.cast_id}", self.cast.cast_id
            )
        except ApiError as err:
            await self.message.edit(view=self.error_view(err.message))
            return
        view = ResultView(self.cog, self.angler, self.cast, self.spot, result)
        view.message = self.message
        await self.message.edit(view=view, allowed_mentions=NO_MENTIONS)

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
        self.recast_used = True
        self.render(buttons=True)
        await interaction.response.edit_message(view=self, allowed_mentions=NO_MENTIONS)
        await self.cog.run_cast(interaction, self.spot, followup=True)

    async def sell(self, interaction: discord.Interaction) -> None:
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
