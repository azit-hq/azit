import asyncio
import logging
from collections.abc import Awaitable, Callable
from typing import TYPE_CHECKING

import discord

from azit_bot.api import ApiError
from azit_bot.fishing_api import (
    Aquarium,
    Cast,
    CaughtFish,
    Dex,
    Duel,
    Reel,
    SellPreview,
    SellTarget,
    Spots,
)
from azit_bot.fishing_text import (
    GRADE_LABELS,
    angler_header,
    aquarium_card,
    dex_card,
    dex_page_count,
    duel_card,
    duel_progress,
    format_length,
    is_notable,
    reel_card,
    species_label,
    spot_line,
    stack_emoji,
)
from azit_bot.sale_text import is_discounted, sale_confirm_text
from azit_bot.ui import (
    ACCENT_DANGER,
    ACCENT_SUCCESS,
    ACCENT_WATER,
    Card,
    OwnedLayoutView,
    avatar_url,
    card_view,
    container,
    reopen_row,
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
CAST_TIP = "너무 일찍 들면 물고기가 달아나요"
# 화면 사이를 오가는 버튼: key → (이름, 이모지)
PANELS = {"storage": ("보관함", "🧺"), "dex": ("도감", "📖"), "aquarium": ("수족관", "🐠")}

log = logging.getLogger(__name__)

type Editable = discord.InteractionMessage | discord.WebhookMessage


class CastView(OwnedLayoutView):
    """찌를 던진 뒤 입질을 기다리는 화면"""

    def __init__(
        self,
        cog: Fishing,
        angler: discord.User | discord.Member,
        cast: Cast,
        spot: str | None,
        recap: str | None = None,
    ) -> None:
        super().__init__(angler.id, timeout=cast.wait_ms / 1000 + REEL_TIMEOUT)
        self.cog = cog
        self.angler = angler
        self.cast = cast
        self.spot = spot
        # 같은 카드에서 다시 던졌을 때 남기는 직전 결과 한 줄
        self.recap = recap
        self.bitten = False
        self.message: Editable | None = None
        # 대결 결과를 새 메시지로 올릴 때 씁니다.
        self.followup: discord.Webhook | None = None
        # 입질 표시와 챔질 결과가 같은 메시지를 고치므로
        # 늦게 온 입질 화면이 결과를 덮지 않게 합니다.
        self.lock = asyncio.Lock()
        # 입질 전후로 같은 ID를 써서, 화면이 바뀌는 순간 누른 옛 버튼도 챔질로 받습니다.
        self.button: discord.ui.Button = discord.ui.Button(custom_id=f"azit:reel:{cast.cast_id}")
        self.button.callback = self.reel
        self.render()

    def render(self) -> None:
        if self.bitten:
            card = Card(
                "❗ 입질이 왔습니다!",
                "찌가 쑥 들어갔습니다. 지금 챔질하세요!",
                ACCENT_SUCCESS,
                CAST_TIP,
                header=self.header(),
                thumbnail=avatar_url(self.angler),
            )
            label, style = "챔질!", discord.ButtonStyle.success
        else:
            body = "찌가 물 위에 떠 있습니다..."
            if self.cast.rod_granted:
                body += "\n처음 낚시라 +0 낚싯대를 받았습니다."
            card = Card(
                "🌊 입질을 기다리는 중",
                body,
                ACCENT_WATER,
                CAST_TIP,
                header=self.header(),
                thumbnail=avatar_url(self.angler),
            )
            label, style = "낚싯대 들기", discord.ButtonStyle.secondary
        button = self.button
        button.label, button.emoji, button.style = label, "🎣", style
        extra: list[discord.ui.Item] = []
        if self.recap:
            extra.append(discord.ui.TextDisplay(f"-# 직전: {self.recap}"))
        extra.append(discord.ui.ActionRow(button))
        self.clear_items()
        self.add_item(container(card, *extra))

    def header(self) -> str:
        return angler_header(self.angler.id, self.cast.spot_name, self.cast.rod_level)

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
            duel = await self.duel_after(result)
            view = ResultView(self.cog, self.angler, self.cast, self.spot, result, duel)
            await interaction.response.edit_message(view=view, allowed_mentions=NO_MENTIONS)
            view.message = interaction.message
            await self.announce_if_settled(duel)

    async def on_timeout(self) -> None:
        if self.message is None:
            return
        async with self.lock:
            duel: Duel | None = None
            try:
                result = await self.cog.fishing.reel(
                    self.owner_id, f"timeout-{self.cast.cast_id}", self.cast.cast_id
                )
                duel = await self.duel_after(result)
                view: discord.ui.LayoutView = ResultView(
                    self.cog, self.angler, self.cast, self.spot, result, duel
                )
            except ApiError as err:
                view = self.error_view(err.message)
            if isinstance(view, ResultView):
                view.message = self.message
            try:
                await self.message.edit(view=view, allowed_mentions=NO_MENTIONS)
            except discord.HTTPException as err:
                log.warning("failed to close fishing cast: %s", err.status)
            await self.announce_if_settled(duel)

    async def duel_after(self, result: Reel) -> Duel | None:
        """대결 중인 낚시였으면 점수가 반영된 대결 상태를 불러옵니다."""
        if result.duel_id is None:
            return None
        try:
            latest = await self.cog.fishing.latest_duel(self.owner_id)
        except ApiError as err:
            log.warning("failed to load duel after reel: %s", err.code)
            return None
        if latest.duel is None or latest.duel.id != result.duel_id:
            return None
        return latest.duel

    async def announce_if_settled(self, duel: Duel | None) -> None:
        """이 낚시로 대결이 끝났으면 두 사람을 불러 결과 카드를 채널에 올립니다."""
        if duel is None or duel.status != "settled" or self.followup is None:
            return
        players = [discord.Object(int(duel.challenger_id)), discord.Object(int(duel.opponent_id))]
        try:
            await self.followup.send(
                view=card_view(duel_card(duel, self.cog.money)),
                allowed_mentions=discord.AllowedMentions(users=players),
            )
        except discord.HTTPException as err:
            log.warning("failed to announce duel result: %s", err.status)

    def error_view(self, message: str) -> discord.ui.LayoutView:
        card = Card(
            "⚠️ 낚시를 마치지 못했습니다",
            message,
            ACCENT_DANGER,
            header=self.header(),
            thumbnail=avatar_url(self.angler),
        )
        return card_view(card)


class ResultView(OwnedLayoutView):
    """챔질 결과와 다시 던지기·팔기·수족관 버튼"""

    reopen_kind = "home"

    def __init__(
        self,
        cog: Fishing,
        angler: discord.User | discord.Member,
        cast: Cast,
        spot: str | None,
        result: Reel,
        duel: Duel | None = None,
    ) -> None:
        super().__init__(angler.id, timeout=RESULT_TIMEOUT)
        self.cog = cog
        self.angler = angler
        self.spot = spot
        self.card = reel_card(
            result,
            cog.money,
            angler_header(angler.id, cast.spot_name),
            avatar_url(angler),
            None if duel is None else duel_progress(duel, angler.id, cog.money),
        )
        self.result = result
        self.fish = result.fish if result.outcome == "caught" else None
        # 잡은 물고기를 어떻게 했는지 (직전 결과 한 줄에 씁니다)
        self.fate: str | None = None
        # 판매가가 깎일 때 한 번 더 묻는 동안의 미리보기
        self.pending: SellPreview | None = None
        self.notes: list[str] = []
        self.recast_used = False
        self.message: Editable | None = None
        self.render(buttons=True)

    def render(self, *, buttons: bool) -> None:
        extra: list[discord.ui.Item] = [discord.ui.TextDisplay(n) for n in self.notes]
        if buttons and self.pending is not None:
            extra.append(discord.ui.TextDisplay(sale_confirm_text(self.pending, self.cog.money)))
            extra.append(self.confirm_row(self.pending))
        elif buttons:
            extra.append(self.button_row())
        else:
            extra.append(reopen_row("home"))
        self.clear_items()
        self.add_item(container(self.card, *extra))

    def confirm_row(self, preview: SellPreview) -> discord.ui.ActionRow:
        confirm = discord.ui.Button(
            label=f"그래도 팔기 {self.cog.money(preview.payout)}",
            emoji="💰",
            style=discord.ButtonStyle.danger,
        )
        confirm.callback = self.sell_confirmed
        cancel = discord.ui.Button(label="취소", style=discord.ButtonStyle.secondary)
        cancel.callback = self.cancel_sell
        return discord.ui.ActionRow(confirm, cancel)

    def button_row(self) -> discord.ui.ActionRow:
        recast = discord.ui.Button(
            label="다시 던지기",
            emoji="🎣",
            style=discord.ButtonStyle.primary,
            disabled=self.recast_used,
        )
        recast.callback = self.recast
        row: discord.ui.ActionRow = discord.ui.ActionRow(recast)
        odds = discord.ui.Button(label="확률", emoji="🎲", style=discord.ButtonStyle.secondary)
        odds.callback = self.show_odds
        if self.fish is not None:
            sell = discord.ui.Button(label="팔기", emoji="💰", style=discord.ButtonStyle.success)
            sell.callback = self.sell
            keep = discord.ui.Button(
                label="수족관에 넣기", emoji="🐠", style=discord.ButtonStyle.secondary
            )
            keep.callback = self.keep
            row.add_item(sell)
            row.add_item(keep)
        row.add_item(odds)
        home = discord.ui.Button(label="낚시 홈", emoji="🏠", style=discord.ButtonStyle.secondary)
        home.callback = self.go_home
        row.add_item(home)
        return row

    async def go_home(self, interaction: discord.Interaction) -> None:
        await self.cog.switch_panel(interaction, "home", self, spot=self.spot)

    async def show_odds(self, interaction: discord.Interaction) -> None:
        await self.cog.send_odds(interaction, self.spot)

    async def recast(self, interaction: discord.Interaction) -> None:
        """평범한 결과는 같은 카드를 찌 화면으로 바꾸고, 눈에 띄는 결과는 남긴 채 새로 던집니다."""

        async def recast() -> None:
            self.recast_used = True
            if not is_notable(self.result):
                if await self.cog.run_cast(interaction, self.spot, mode="edit", recap=self.recap()):
                    self.stop()
                    return
                self.recast_used = False
                return
            self.render(buttons=True)
            await interaction.response.edit_message(view=self, allowed_mentions=NO_MENTIONS)
            if await self.cog.run_cast(interaction, self.spot, mode="followup"):
                return
            self.recast_used = False
            self.render(buttons=True)
            await interaction.edit_original_response(view=self, allowed_mentions=NO_MENTIONS)

        await self.exclusive(recast)

    def recap(self) -> str:
        """(예: 🐠 잉어 32.1cm → 120톨에 팔았음)"""
        result = self.result
        if result.outcome == "too_early":
            return "💨 너무 일찍 들어 놓침"
        if result.outcome == "missed" or result.fish is None:
            return "🫧 놓침"
        fish = result.fish
        text = f"{stack_emoji(fish.species)} {fish.species.name} {format_length(fish.length)}"
        if fish.species.steals:
            return f"{text} → 💸 -{self.cog.money(fish.stolen)}"
        return f"{text} → {self.fate or '보관함에 넣음'}"

    async def sell(self, interaction: discord.Interaction) -> None:
        await self.exclusive(lambda: self.check_sale(interaction))

    async def check_sale(self, interaction: discord.Interaction) -> None:
        """지금 값을 다시 봅니다. 낚은 뒤 다른 판매로 값이 깎였으면 한 번 더 묻습니다."""
        fish = self.fish
        if fish is None:
            return
        try:
            preview = await self.cog.fishing.preview_sell(self.owner_id, [self.sell_target(fish)])
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        if not is_discounted(preview.parts):
            await self.sell_fish(interaction)
            return
        self.pending = preview
        self.render(buttons=True)
        await interaction.response.edit_message(view=self, allowed_mentions=NO_MENTIONS)

    def sell_target(self, fish: CaughtFish) -> SellTarget:
        return {
            "kind": "stack",
            "species_id": fish.species.id,
            "length": fish.length,
            "quantity": 1,
        }

    async def sell_confirmed(self, interaction: discord.Interaction) -> None:
        self.pending = None
        await self.exclusive(lambda: self.sell_fish(interaction))

    async def cancel_sell(self, interaction: discord.Interaction) -> None:
        self.pending = None
        self.render(buttons=True)
        await interaction.response.edit_message(view=self, allowed_mentions=NO_MENTIONS)

    async def sell_fish(self, interaction: discord.Interaction) -> None:
        fish = self.fish
        if fish is None:
            return
        try:
            sale = await self.cog.fishing.sell(
                self.owner_id, str(interaction.id), self.sell_target(fish)
            )
            await self.cog.currency.refresh(self.owner_id)
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        money = self.cog.money
        self.fate = f"{money(sale.payout)}에 팔았음"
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
        self.fate = "수족관에 넣음"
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
        elif self.reopen_kind is not None:
            extra.append(reopen_row(self.reopen_kind))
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

    def nav_row(self, current: str) -> discord.ui.ActionRow:
        """낚시 홈·보관함·도감·수족관 사이를 오가는 버튼과 확률 보기 버튼입니다."""
        home = discord.ui.Button(label="낚시 홈", emoji="🏠", style=discord.ButtonStyle.secondary)
        home.callback = self.go_to("home")
        row: discord.ui.ActionRow = discord.ui.ActionRow(home)
        for key, (label, emoji) in PANELS.items():
            if key == current:
                continue
            button = discord.ui.Button(
                label=label, emoji=emoji, style=discord.ButtonStyle.secondary
            )
            button.callback = self.go_to(key)
            row.add_item(button)
        odds = discord.ui.Button(label="확률", emoji="🎲", style=discord.ButtonStyle.secondary)
        odds.callback = self.show_odds
        row.add_item(odds)
        return row

    def go_to(self, key: str) -> Callable[[discord.Interaction], Awaitable[None]]:
        async def callback(interaction: discord.Interaction) -> None:
            await self.cog.switch_panel(interaction, key, self)

        return callback

    async def show_odds(self, interaction: discord.Interaction) -> None:
        await self.cog.send_odds(interaction, None)

    async def on_timeout(self) -> None:
        if self.message is None:
            return
        self.render(controls=False)
        try:
            await self.message.edit(view=self, allowed_mentions=NO_MENTIONS)
        except discord.HTTPException as err:
            log.warning("failed to close fishing panel: %s", err.status)


class DexView(PanelView):
    """등급 필터와 쪽 넘기기가 있는 도감"""

    reopen_kind = "dex"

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
        return [
            discord.ui.ActionRow(select),
            discord.ui.ActionRow(prev, label, after),
            self.nav_row("dex"),
        ]

    def turn(self, step: int) -> Callable[[discord.Interaction], Awaitable[None]]:
        async def callback(interaction: discord.Interaction) -> None:
            self.page += step
            await self.redraw(interaction)

        return callback


class SpotsView(PanelView):
    """낚시터 목록과 바로 낚시하기·열기 버튼"""

    reopen_kind = "spots"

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
        home = discord.ui.Button(label="낚시 홈", emoji="🏠", style=discord.ButtonStyle.secondary)
        home.callback = self.go_to("home")
        items.append(discord.ui.ActionRow(home))
        return items

    def fish_at(self, key: str) -> Callable[[discord.Interaction], Awaitable[None]]:
        async def callback(interaction: discord.Interaction) -> None:
            await self.cog.run_cast(interaction, key)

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

    reopen_kind = "aquarium"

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
        items.append(self.nav_row("aquarium"))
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
        card = duel_card(duel, self.cog.money, "⚔️ 대결 시작! 각자 `/낚시 시작`으로 낚시하세요.")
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
