from __future__ import annotations

from dataclasses import dataclass
from typing import TYPE_CHECKING

import discord

from azit_bot.fishing_api import Dex, Spot, Spots, Storage, Today
from azit_bot.fishing_text import species_label
from azit_bot.fishing_views import PANELS, LetterModal, PanelView
from azit_bot.ui import ACCENT_WATER, Card, avatar_url

if TYPE_CHECKING:
    from azit_bot.fishing import Fishing

# [더보기] 메뉴: key → (이름, 이모지)
MORE = {"letter": ("병 편지 쓰기", "🍾"), "duel": ("내 대결", "⚔️"), "odds": ("확률 보기", "🎲")}
SELECT_LIMIT = 25


@dataclass(frozen=True)
class HomeData:
    """낚시 홈 카드에 필요한 것들"""

    storage: Storage
    dex: Dex
    today: Today
    spots: Spots


class FishingHomeView(PanelView):
    """던지기·낚시터·보관함·도감·수족관으로 가는 낚시 허브"""

    reopen_kind = "home"

    def __init__(
        self,
        cog: Fishing,
        owner: discord.User | discord.Member,
        data: HomeData,
        spot: str | None = None,
    ) -> None:
        super().__init__(cog, owner)
        self.data = data
        unlocked = [s.key for s in data.spots.spots if s.unlocked]
        self.spot = spot if spot in unlocked else (unlocked[0] if unlocked else None)
        self.render()

    def card(self) -> Card:
        storage, dex, today = self.data.storage, self.data.dex, self.data.today
        rod = "낚싯대 없음" if storage.rod_level is None else f"낚싯대 +{storage.rod_level}"
        lines = [
            f"{rod} · {storage.name} {storage.held:,}/{storage.capacity:,}마리 · "
            f"도감 {dex.discovered}/{dex.total}"
        ]
        if today.species is not None:
            lines.append(
                f"🌟 오늘의 물고기: **{species_label(today.species)}** "
                f"(오늘 처음 잡으면 보너스 {self.cog.money(today.bonus)})"
            )
        return Card(
            f"🎣 {self.owner.display_name}님의 낚시",
            "\n".join(lines),
            ACCENT_WATER,
            thumbnail=avatar_url(self.owner),
        )

    async def reload(self) -> None:
        self.data = await self.cog.home_data(self.owner_id)

    def controls(self) -> list[discord.ui.Item]:
        items: list[discord.ui.Item] = []
        unlocked = [s for s in self.data.spots.spots if s.unlocked][:SELECT_LIMIT]
        if len(unlocked) > 1:
            items.append(discord.ui.ActionRow(self.spot_select(unlocked)))
        cast = discord.ui.Button(label="던지기", emoji="🎣", style=discord.ButtonStyle.primary)
        cast.callback = self.cast
        spots = discord.ui.Button(label="낚시터", emoji="🗺️")
        spots.callback = self.go_to("spots")
        items.append(discord.ui.ActionRow(cast, spots))
        panels: discord.ui.ActionRow = discord.ui.ActionRow()
        for key, (label, emoji) in PANELS.items():
            button = discord.ui.Button(label=label, emoji=emoji)
            button.callback = self.go_to(key)
            panels.add_item(button)
        items.append(panels)
        items.append(discord.ui.ActionRow(self.more_select()))
        return items

    def spot_select(self, unlocked: list[Spot]) -> discord.ui.Select:
        select: discord.ui.Select = discord.ui.Select(
            placeholder="낚시터 고르기",
            options=[
                discord.SelectOption(label=s.name[:100], value=s.key, default=s.key == self.spot)
                for s in unlocked
            ],
        )

        async def pick(interaction: discord.Interaction) -> None:
            self.spot = select.values[0]
            await self.redraw(interaction)

        select.callback = pick
        return select

    def more_select(self) -> discord.ui.Select:
        select: discord.ui.Select = discord.ui.Select(
            placeholder="더보기",
            options=[
                discord.SelectOption(label=label, value=key, emoji=emoji)
                for key, (label, emoji) in MORE.items()
            ],
        )

        async def pick(interaction: discord.Interaction) -> None:
            key = select.values[0]
            if key == "letter":
                await interaction.response.send_modal(LetterModal(self.cog))
            elif key == "duel":
                await self.cog.send_duel_status(interaction)
            else:
                await self.cog.send_odds(interaction, self.spot)

        select.callback = pick
        return select

    async def cast(self, interaction: discord.Interaction) -> None:
        async def cast() -> None:
            if await self.cog.run_cast(interaction, self.spot, mode="edit"):
                self.stop()

        await self.exclusive(cast)
