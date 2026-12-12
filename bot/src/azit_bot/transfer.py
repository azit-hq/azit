from __future__ import annotations

import logging
import re
from collections.abc import Awaitable, Callable
from typing import TYPE_CHECKING

import discord

from azit_bot.api import ApiError
from azit_bot.ui import (
    ACCENT_INFO,
    ACCENT_SUCCESS,
    Card,
    OwnedLayoutView,
    card_view,
    container,
    send_error,
)

if TYPE_CHECKING:
    from azit_bot.wallet import Wallet

INVALID_AMOUNT_MESSAGE = "보낼 금액은 1 이상의 숫자로 적어 주세요. (예: 5000, 5,000)"
PICK_RECIPIENT_MESSAGE = "받는 사람을 골라 주세요."
SELF_TRANSFER_MESSAGE = "자기 자신에게는 보낼 수 없습니다."
CONFIRM_TIMEOUT = 120.0
# 정수 옵션 한도와 맞춘 금액 상한입니다. 실제 잔액 검사는 API가 합니다.
MAX_AMOUNT = 2**53 - 1

log = logging.getLogger(__name__)

type Recipient = discord.User | discord.Member
type OnSent = Callable[[int], Awaitable[None]]


class TransferModal(discord.ui.Modal, title="💸 송금"):
    """받는 사람과 금액을 한 번에 받는 입력창. 받는 사람이 정해져 있으면 금액만 묻습니다."""

    def __init__(
        self, cog: Wallet, recipient: Recipient | None = None, on_sent: OnSent | None = None
    ) -> None:
        super().__init__()
        self.cog = cog
        self.recipient = recipient
        self.on_sent = on_sent
        self.picker: discord.ui.UserSelect | None = None
        if recipient is None:
            self.picker = discord.ui.UserSelect(placeholder="멤버 고르기", required=True)
            self.add_item(discord.ui.Label(text="받는 사람", component=self.picker))
        self.amount = discord.ui.TextInput(placeholder="5000", min_length=1, max_length=25)
        label = "금액" if recipient is None else f"{recipient.display_name}님에게 보낼 금액"
        self.add_item(discord.ui.Label(text=label[:45], component=self.amount))

    async def on_submit(self, interaction: discord.Interaction) -> None:
        recipient = self.recipient
        if self.picker is not None:
            recipient = self.picker.values[0] if self.picker.values else None
        if recipient is None:
            await send_error(interaction, PICK_RECIPIENT_MESSAGE)
            return
        amount = parse_amount(self.amount.value)
        if amount is None:
            await send_error(interaction, INVALID_AMOUNT_MESSAGE)
            return
        await ask_transfer(self.cog, interaction, recipient, amount, self.on_sent)


class TransferConfirmView(OwnedLayoutView):
    """보내기 전에 받는 사람·금액·보낸 뒤 잔액을 보여 주고 한 번 더 묻는 화면 (본인에게만)"""

    def __init__(
        self,
        cog: Wallet,
        sender: Recipient,
        recipient: Recipient,
        amount: int,
        balance: int,
        on_sent: OnSent | None = None,
    ) -> None:
        super().__init__(sender.id, timeout=CONFIRM_TIMEOUT)
        self.cog = cog
        self.recipient = recipient
        self.amount = amount
        self.on_sent = on_sent
        money = cog.format_amount
        confirm = discord.ui.Button(
            label=f"{money(amount)} 보내기", emoji="💸", style=discord.ButtonStyle.success
        )
        confirm.callback = self.confirm
        cancel = discord.ui.Button(label="취소", style=discord.ButtonStyle.secondary)
        cancel.callback = self.cancel
        card = Card(
            "💸 이대로 보낼까요?",
            f"{recipient.mention}님에게 **{money(amount)}**\n"
            f"-# 보낸 뒤 잔액 {money(balance - amount)} · 보내면 되돌릴 수 없어요",
            ACCENT_INFO,
        )
        self.add_item(container(card, discord.ui.ActionRow(confirm, cancel)))

    async def confirm(self, interaction: discord.Interaction) -> None:
        await self.exclusive(lambda: self.send(interaction))

    async def send(self, interaction: discord.Interaction) -> None:
        money = self.cog.format_amount
        try:
            result = await self.cog.api.transfer(
                self.owner_id,
                str(interaction.id),
                self.recipient.id,
                self.amount,
                self.recipient.bot,
            )
            await self.cog.currency.refresh(self.owner_id)
        except ApiError as err:
            await send_error(interaction, err.message)
            return
        self.stop()
        done = Card("💸 보냈습니다", f"잔액 {money(result.balance)}", ACCENT_SUCCESS)
        await interaction.response.edit_message(view=card_view(done))
        result_card = Card(
            "💸 송금",
            f"{interaction.user.mention} → {self.recipient.mention} **{money(result.amount)}**",
            ACCENT_SUCCESS,
            f"보낸 사람 잔액 {money(result.balance)}",
        )
        await interaction.followup.send(
            view=card_view(result_card),
            allowed_mentions=discord.AllowedMentions(users=[self.recipient]),
        )
        if self.on_sent is not None:
            await self.on_sent(result.balance)

    async def cancel(self, interaction: discord.Interaction) -> None:
        self.stop()
        await interaction.response.edit_message(
            view=card_view(Card("송금을 취소했습니다.", accent=ACCENT_INFO))
        )


async def ask_transfer(
    cog: Wallet,
    interaction: discord.Interaction,
    recipient: Recipient,
    amount: int,
    on_sent: OnSent | None = None,
) -> None:
    """받는 사람과 금액이 정해졌으면 본인에게만 보이는 확인 화면을 띄웁니다."""
    if recipient.id == interaction.user.id:
        await send_error(interaction, SELF_TRANSFER_MESSAGE)
        return
    try:
        balance = (await cog.api.wallet(interaction.user.id)).balance
    except ApiError as err:
        await send_error(interaction, err.message)
        return
    view = TransferConfirmView(cog, interaction.user, recipient, amount, balance, on_sent)
    await interaction.response.send_message(view=view, ephemeral=True)


def parse_amount(text: str) -> int | None:
    """송금 금액 입력을 읽습니다. 쉼표는 무시합니다."""
    text = text.strip().replace(",", "")
    if not re.fullmatch(r"\d{1,16}", text):
        return None
    amount = int(text)
    return amount if 0 < amount <= MAX_AMOUNT else None
