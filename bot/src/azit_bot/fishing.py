import asyncio
import logging
from collections.abc import Awaitable, Callable
from typing import Literal

import discord
from discord import app_commands
from discord.ext import commands

from azit_bot.api import ApiError
from azit_bot.currency import Currency
from azit_bot.fishing_api import (
    FishingApi,
    LatestDuel,
    SellTarget,
    Today,
)
from azit_bot.fishing_home import FishingHomeView, HomeData
from azit_bot.fishing_text import (
    duel_card,
    enhancement_card,
    format_length,
    format_sale,
    parse_stack_value,
    ranking_card,
    species_label,
    stack_value,
    upgrade_card,
)
from azit_bot.fishing_views import (
    LETTER_MAX_LENGTH,
    AquariumView,
    CastView,
    DexView,
    DuelView,
    LetterModal,
    PanelView,
    SpotsView,
)
from azit_bot.odds_text import fishing_odds_body
from azit_bot.storage_view import StorageView
from azit_bot.ui import (
    ACCENT_GOLD,
    ACCENT_MUTED,
    ACCENT_SUCCESS,
    ACCENT_WATER,
    Card,
    card_view,
    send_error,
)

PICK_FISH_MESSAGE = "목록에서 물고기를 골라 주세요."
AUTOCOMPLETE_LIMIT = 25
NO_MENTIONS = discord.AllowedMentions.none()

_ = app_commands.locale_str

type CastMode = Literal["send", "followup", "edit"]
log = logging.getLogger(__name__)


class Fishing(commands.GroupCog, group_name=_("fishing"), group_description=_("Go fishing")):
    """낚시 명령어"""

    def __init__(self, fishing: FishingApi, currency: Currency) -> None:
        self.fishing = fishing
        self.currency = currency
        super().__init__()

    @app_commands.command(name=_("home"), description=_("Open the fishing menu"))
    async def home(self, interaction: discord.Interaction) -> None:
        await self.open_panel(
            interaction,
            lambda: self.home_data(interaction.user.id),
            lambda data: FishingHomeView(self, interaction.user, data),
        )

    @app_commands.command(name=_("start"), description=_("Cast your line"))
    @app_commands.describe(spot=_("Fishing spot"))
    @app_commands.rename(spot=_("spot"))
    async def start(self, interaction: discord.Interaction, spot: str | None = None) -> None:
        await self.run_cast(interaction, spot)

    async def run_cast(
        self,
        interaction: discord.Interaction,
        spot: str | None,
        *,
        mode: CastMode = "send",
        recap: str | None = None,
    ) -> bool:
        """찌를 던지고 입질이 오면 화면을 바꿉니다.

        `mode`가 "send"면 새 메시지로 답하고, "followup"이면 이미 답한 인터랙션에 새 메시지를
        붙이고, "edit"이면 버튼을 누른 메시지를 찌 화면으로 바꿉니다. `recap`은 찌 화면에 남길
        직전 결과 한 줄입니다. 찌를 던지지 못했으면 False입니다.
        """
        user = interaction.user.id
        try:
            cast = await self.fishing.cast(user, str(interaction.id), spot)
        except ApiError as err:
            if mode == "followup":
                await interaction.followup.send(err.message, ephemeral=True)
            else:
                await send_error(interaction, err.message)
            return False
        view = CastView(self, interaction.user, cast, spot, recap)
        view.followup = interaction.followup
        if mode == "followup":
            view.message = await interaction.followup.send(
                view=view, wait=True, allowed_mentions=NO_MENTIONS
            )
        elif mode == "edit":
            await interaction.response.edit_message(view=view, allowed_mentions=NO_MENTIONS)
            view.message = await interaction.original_response()
        else:
            await interaction.response.send_message(view=view, allowed_mentions=NO_MENTIONS)
            view.message = await interaction.original_response()

        await asyncio.sleep(cast.wait_ms / 1000)
        if not await view.show_bite():
            return True
        try:
            await self.fishing.shown(user, cast.cast_id)
        except ApiError as err:
            log.warning("failed to mark bite as shown: %s", err.code)
        return True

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
                await send_error(interaction, PICK_FISH_MESSAGE)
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
            lambda sale: Card("💰 판매", format_sale(sale, self.money), ACCENT_GOLD),
            refresh=True,
        )

    @sell.autocomplete("fish")
    async def sell_autocomplete(
        self, interaction: discord.Interaction, current: str
    ) -> list[app_commands.Choice[str]]:
        return await self.stack_choices(interaction, current)

    @app_commands.command(name=_("storage"), description=_("Show your storage box and rod"))
    async def storage(self, interaction: discord.Interaction) -> None:
        await self.open_panel(
            interaction,
            lambda: self.fishing.storage(interaction.user.id),
            lambda storage: StorageView(self, interaction.user, storage),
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
            lambda up: upgrade_card(name, up, self.money),
            refresh=True,
        )

    @app_commands.command(name=_("enhance"), description=_("Enhance your fishing rod"))
    async def enhance(self, interaction: discord.Interaction) -> None:
        await self.respond(
            interaction,
            lambda: self.fishing.enhance_rod(interaction.user.id, str(interaction.id)),
            lambda result: enhancement_card(result, self.money),
            refresh=True,
        )

    @app_commands.command(name=_("dex"), description=_("Show your fish dex"))
    async def dex(self, interaction: discord.Interaction) -> None:
        await self.open_panel(
            interaction,
            lambda: self.fishing.dex(interaction.user.id),
            lambda dex: DexView(self, interaction.user, dex),
        )

    @app_commands.command(name=_("ranking"), description=_("Show the longest catches of a fish"))
    @app_commands.describe(fish=_("Fish species"))
    @app_commands.rename(fish=_("fish"))
    async def ranking(self, interaction: discord.Interaction, fish: str) -> None:
        if not fish.isdecimal():
            await send_error(interaction, "목록에서 어종을 골라 주세요.")
            return
        await self.respond(
            interaction,
            lambda: self.fishing.ranking(interaction.user.id, int(fish)),
            ranking_card,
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
        def card(today: Today) -> Card:
            if today.species is None:
                return Card("🌟 오늘의 물고기", "오늘의 물고기가 아직 없습니다.", ACCENT_MUTED)
            return Card(
                "🌟 오늘의 물고기",
                f"## {species_label(today.species)}\n"
                f"오늘 처음 잡으면 보너스 **{self.money(today.bonus)}**!",
                ACCENT_GOLD,
            )

        await self.respond(interaction, lambda: self.fishing.today(interaction.user.id), card)

    @app_commands.command(name=_("spots"), description=_("Show fishing spots"))
    async def spots(self, interaction: discord.Interaction) -> None:
        await self.open_panel(
            interaction,
            lambda: self.fishing.spots(interaction.user.id),
            lambda spots: SpotsView(self, interaction.user, spots),
        )

    @app_commands.command(name=_("unlock"), description=_("Unlock a fishing spot"))
    @app_commands.describe(spot=_("Fishing spot"))
    @app_commands.rename(spot=_("spot"))
    async def unlock(self, interaction: discord.Interaction, spot: str) -> None:
        await self.respond(
            interaction,
            lambda: self.fishing.unlock_spot(interaction.user.id, str(interaction.id), spot),
            lambda up: Card(
                "🗺️ 새 낚시터를 열었습니다",
                f"`/낚시 시작`에서 `{spot}`을 골라 보세요.",
                ACCENT_SUCCESS,
                f"비용 {self.money(up.cost)} · 잔액 {self.money(up.balance)}",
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
        await self.open_panel(
            interaction,
            lambda: self.fishing.aquarium(interaction.user.id),
            lambda aquarium: AquariumView(self, interaction.user, aquarium),
        )

    @app_commands.command(name=_("display"), description=_("Put a fish in your aquarium"))
    @app_commands.describe(fish=_("Fish to display"))
    @app_commands.rename(fish=_("fish"))
    async def display(self, interaction: discord.Interaction, fish: str) -> None:
        stack = parse_stack_value(fish)
        if stack is None:
            await send_error(interaction, PICK_FISH_MESSAGE)
            return
        species_id, length = stack
        await self.respond(
            interaction,
            lambda: self.fishing.put_in_aquarium(
                interaction.user.id, str(interaction.id), species_id, length
            ),
            lambda slot: Card(
                "🐠 수족관에 넣었습니다",
                f"{format_length(length)} 물고기 · `#{slot.id}`",
                ACCENT_WATER,
            ),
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
            lambda taken: Card("🧺 보관함으로 꺼냈습니다", f"`#{taken.id}` 물고기", ACCENT_WATER),
        )

    @app_commands.command(name=_("letter"), description=_("Throw a message in a bottle"))
    @app_commands.describe(message=_("Message to send (opens a form if empty)"))
    @app_commands.rename(message=_("message"))
    async def letter(
        self,
        interaction: discord.Interaction,
        message: app_commands.Range[str, 1, LETTER_MAX_LENGTH] | None = None,
    ) -> None:
        if message is None:
            await interaction.response.send_modal(LetterModal(self))
            return
        await self.throw_letter(interaction, message)

    async def throw_letter(self, interaction: discord.Interaction, message: str) -> None:
        """병 편지를 띄웁니다. 내용이 비밀이라 결과는 본인에게만 보입니다."""
        await self.respond(
            interaction,
            lambda: self.fishing.throw_bottle(interaction.user.id, str(interaction.id), message),
            lambda bottle: Card(
                "🍾 병 편지를 띄웠습니다",
                f"누군가 건져 갈 거예요. (`#{bottle.id}`)",
                ACCENT_WATER,
                f"비용 {self.money(bottle.cost)} · 잔액 {self.money(bottle.balance)}",
            ),
            private=True,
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
            await send_error(interaction, "메시지 관리 권한이 필요합니다.")
            return
        try:
            await self.fishing.delete_bottle(interaction.user.id, letter)
        except ApiError as err:
            await send_error(interaction, err.message)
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
            await send_error(interaction, "봇과는 대결할 수 없습니다.")
            return
        try:
            duel = await self.fishing.challenge(
                interaction.user.id, str(interaction.id), opponent.id, stake
            )
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        view = DuelView(self, duel)
        await interaction.response.send_message(
            view=view, allowed_mentions=discord.AllowedMentions(users=[opponent])
        )
        view.message = await interaction.original_response()

    @app_commands.command(name=_("duel_status"), description=_("Show your latest fishing duel"))
    async def duel_status(self, interaction: discord.Interaction) -> None:
        await self.send_duel_status(interaction)

    async def send_duel_status(self, interaction: discord.Interaction) -> None:
        def card(latest: LatestDuel) -> Card:
            if latest.duel is None:
                return Card("⚔️ 낚시 대결", "대결 기록이 없습니다.", ACCENT_MUTED)
            return duel_card(latest.duel, self.money)

        await self.respond(
            interaction, lambda: self.fishing.latest_duel(interaction.user.id), card, refresh=True
        )

    async def open_panel[T](
        self,
        interaction: discord.Interaction,
        load: Callable[[], Awaitable[T]],
        make: Callable[[T], PanelView],
    ) -> None:
        """데이터를 불러와 조작 화면을 공개로 엽니다."""
        try:
            data = await load()
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        view = make(data)
        await interaction.response.send_message(view=view, allowed_mentions=NO_MENTIONS)
        view.message = await interaction.original_response()

    async def switch_panel(
        self,
        interaction: discord.Interaction,
        key: str,
        old: discord.ui.View | discord.ui.LayoutView | None = None,
        *,
        spot: str | None = None,
    ) -> None:
        """지금 메시지를 낚시 홈·낚시터·보관함·도감·수족관 화면으로 바꿉니다."""
        try:
            view = await self.load_screen(interaction.user, key, spot)
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        if old is not None:
            old.stop()
        await interaction.response.edit_message(view=view, allowed_mentions=NO_MENTIONS)
        view.message = await interaction.original_response()

    async def open_screen(self, interaction: discord.Interaction, key: str) -> None:
        """누른 사람의 낚시 화면을 새 메시지로 엽니다. [다시 열기] 버튼이 씁니다."""
        await self.open_panel(
            interaction, lambda: self.load_screen(interaction.user, key), lambda view: view
        )

    async def load_screen(
        self, user: discord.User | discord.Member, key: str, spot: str | None = None
    ) -> PanelView:
        if key == "home":
            return FishingHomeView(self, user, await self.home_data(user.id), spot)
        if key == "spots":
            return SpotsView(self, user, await self.fishing.spots(user.id))
        if key == "storage":
            return StorageView(self, user, await self.fishing.storage(user.id))
        if key == "dex":
            return DexView(self, user, await self.fishing.dex(user.id))
        return AquariumView(self, user, await self.fishing.aquarium(user.id))

    async def home_data(self, user_id: int) -> HomeData:
        storage, dex, today, spots = await asyncio.gather(
            self.fishing.storage(user_id),
            self.fishing.dex(user_id),
            self.fishing.today(user_id),
            self.fishing.spots(user_id),
        )
        return HomeData(storage, dex, today, spots)

    async def send_odds(self, interaction: discord.Interaction, spot: str | None) -> None:
        """낚시터와 내 낚싯대 기준 확률을 본인에게만 보여 줍니다."""
        await self.respond(
            interaction,
            lambda: self.fishing.odds(interaction.user.id, spot),
            lambda odds: Card("🎲 확률 정보", fishing_odds_body(odds, self.money), ACCENT_WATER),
            private=True,
        )

    def money(self, amount: int) -> str:
        return self.currency.format(amount)

    async def respond[T](
        self,
        interaction: discord.Interaction,
        call: Callable[[], Awaitable[T]],
        card: Callable[[T], Card],
        *,
        private: bool = False,
        refresh: bool = False,
    ) -> None:
        """API를 부르고 결과 카드나 오류 메시지로 답합니다. 결과는 `private`이 아니면 공개입니다."""
        try:
            result = await call()
            if refresh:
                await self.currency.refresh(interaction.user.id)
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        await interaction.response.send_message(
            view=card_view(card(result)), ephemeral=private, allowed_mentions=NO_MENTIONS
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
