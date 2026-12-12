from __future__ import annotations

import logging
from typing import TYPE_CHECKING, Literal

import discord

from azit_bot.api import ApiError, LedgerPage
from azit_bot.transfer import TransferModal
from azit_bot.ui import (
    ACCENT_GOLD,
    ACCENT_INFO,
    Card,
    OwnedLayoutView,
    avatar_url,
    container,
    reopen_row,
    send_error,
)

if TYPE_CHECKING:
    from azit_bot.wallet import Wallet

VIEW_TIMEOUT = 300.0
# 지갑 화면에는 최근 조작 결과를 이만큼만 남깁니다.
NOTE_LIMIT = 3
NO_MENTIONS = discord.AllowedMentions.none()

log = logging.getLogger(__name__)

type Screen = Literal["home", "ledger"]


class WalletView(OwnedLayoutView):
    """잔액과 출석·거래 내역을 한 카드에서 오가는 지갑 허브"""

    reopen_kind = "wallet"

    def __init__(
        self,
        cog: Wallet,
        owner: discord.User | discord.Member,
        balance: int,
        *,
        screen: Screen = "home",
        ledger: LedgerPage | None = None,
    ) -> None:
        super().__init__(owner.id, timeout=VIEW_TIMEOUT)
        self.cog = cog
        self.owner = owner
        self.balance = balance
        self.screen: Screen = screen
        self.notes: list[str] = []
        self.ledger = ledger
        # 지금 쪽을 불러올 때 쓴 `before` 값들입니다. 마지막이 지금 쪽이고 None은 첫 쪽입니다.
        self.cursors: list[int | None] = [None]
        self.message: discord.InteractionMessage | None = None
        self.render()

    def card(self) -> Card:
        money = self.cog.format_amount
        if self.screen == "ledger":
            entries = self.ledger.entries if self.ledger is not None else []
            body = "\n".join(self.cog.format_entry(e) for e in entries) or "거래 내역이 없습니다."
            return Card(
                f"📒 {self.owner.display_name}님의 거래 내역",
                body,
                ACCENT_INFO,
                f"{len(self.cursors)}쪽 · 잔액 {money(self.balance)}",
                thumbnail=avatar_url(self.owner),
            )
        return Card(
            f"💰 {self.owner.display_name}님의 지갑",
            f"## {money(self.balance)}",
            ACCENT_GOLD,
            thumbnail=avatar_url(self.owner),
        )

    def controls(self) -> list[discord.ui.Item]:
        if self.screen == "ledger":
            newer = discord.ui.Button(emoji="◀️", label="최근", disabled=len(self.cursors) == 1)
            newer.callback = self.newer
            older = discord.ui.Button(
                emoji="▶️",
                label="이전",
                disabled=self.ledger is None or self.ledger.next_before is None,
            )
            older.callback = self.older
            back = discord.ui.Button(label="지갑", emoji="↩️", style=discord.ButtonStyle.secondary)
            back.callback = self.home
            return [discord.ui.ActionRow(newer, older, back)]
        checkin = discord.ui.Button(label="출석하기", emoji="✅", style=discord.ButtonStyle.success)
        checkin.callback = self.checkin
        transfer = discord.ui.Button(label="송금", emoji="💸")
        transfer.callback = self.transfer
        ledger = discord.ui.Button(label="거래 내역", emoji="📒")
        ledger.callback = self.show_ledger
        return [discord.ui.ActionRow(checkin, transfer, ledger)]

    def render(self, *, controls: bool = True) -> None:
        extra: list[discord.ui.Item] = []
        if self.screen == "home":
            extra.extend(discord.ui.TextDisplay(n) for n in self.notes[-NOTE_LIMIT:])
        if controls:
            extra.extend(self.controls())
        else:
            extra.append(reopen_row("wallet"))
        self.clear_items()
        self.add_item(container(self.card(), *extra))

    async def checkin(self, interaction: discord.Interaction) -> None:
        async def checkin() -> None:
            try:
                result = await self.cog.api.checkin(self.owner_id, str(interaction.id))
                await self.cog.currency.refresh(self.owner_id)
            except ApiError as err:
                await send_error(interaction, err.message)
                return
            self.balance = result.balance
            reward = self.cog.format_amount(result.reward)
            if result.bonus:
                self.notes.append(f"🎉 보너스 당첨! 출석 보상 **{reward}**을 받았습니다.")
            else:
                self.notes.append(f"✅ 출석 완료! **{reward}**을 받았습니다.")
            await self.redraw(interaction)

        await self.exclusive(checkin)

    async def transfer(self, interaction: discord.Interaction) -> None:
        await interaction.response.send_modal(TransferModal(self.cog, on_sent=self.after_transfer))

    async def after_transfer(self, balance: int) -> None:
        """송금이 끝나면 허브 카드의 잔액도 맞춥니다."""
        self.balance = balance
        if self.message is None or self.is_finished():
            return
        self.render()
        try:
            await self.message.edit(view=self, allowed_mentions=NO_MENTIONS)
        except discord.HTTPException as err:
            log.warning("failed to refresh wallet after transfer: %s", err.status)

    async def show_ledger(self, interaction: discord.Interaction) -> None:
        self.cursors = [None]
        await self.load_page(interaction)

    async def older(self, interaction: discord.Interaction) -> None:
        if self.ledger is None or self.ledger.next_before is None:
            return
        self.cursors.append(self.ledger.next_before)
        await self.load_page(interaction)

    async def newer(self, interaction: discord.Interaction) -> None:
        if len(self.cursors) > 1:
            self.cursors.pop()
        await self.load_page(interaction)

    async def home(self, interaction: discord.Interaction) -> None:
        self.screen = "home"
        await self.redraw(interaction)

    async def load_page(self, interaction: discord.Interaction) -> None:
        try:
            # 한 쪽 개수는 API 운영 설정의 기본값을 따릅니다.
            self.ledger = await self.cog.api.ledger(self.owner_id, before=self.cursors[-1])
            self.balance = (await self.cog.api.wallet(self.owner_id)).balance
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        self.screen = "ledger"
        await self.redraw(interaction)

    async def redraw(self, interaction: discord.Interaction) -> None:
        self.render()
        await interaction.response.edit_message(view=self, allowed_mentions=NO_MENTIONS)

    async def on_timeout(self) -> None:
        if self.message is None:
            return
        self.render(controls=False)
        try:
            await self.message.edit(view=self, allowed_mentions=NO_MENTIONS)
        except discord.HTTPException as err:
            log.warning("failed to close wallet view: %s", err.status)
