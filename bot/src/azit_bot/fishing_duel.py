"""낚시 대결: 신청 카드 한 장이 그대로 점수판이 됩니다."""

from __future__ import annotations

import logging

import discord

from azit_bot.api import ApiError
from azit_bot.fishing_api import Duel
from azit_bot.fishing_text import duel_card
from azit_bot.router import NO_MENTIONS, Deps, Key, Press, Router, button
from azit_bot.ui import container, row

APP = "fish"

# 대결별 점수판 메시지 (채널 ID, 메시지 ID). 봇을 다시 켜면 비고, 그때는 끝난 결과만 새로 알립니다.
BOARDS: dict[str, tuple[int, int]] = {}

log = logging.getLogger(__name__)


def board_view(deps: Deps, duel: Duel, note: str | None = None) -> discord.ui.LayoutView:
    """신청 중이면 수락·거절, 진행 중이면 [내 차례 던지기]가 붙은 대결 카드입니다."""
    card = duel_card(duel, deps.money, note)
    if duel.status == "pending":
        actions = row(
            button(
                Key(APP, "daccept", None, duel.id),
                "수락",
                emoji="⚔️",
                style=discord.ButtonStyle.success,
            ),
            button(Key(APP, "ddecline", None, duel.id), "거절"),
        )
        box = container(card, actions)
    elif duel.status == "active":
        box = container(
            card, row(button(Key(APP, "dcast", None, duel.id), "내 차례 던지기", emoji="🎣"))
        )
    else:
        box = container(card)
    view = discord.ui.LayoutView(timeout=None)
    view.add_item(box)
    return view


async def challenge(
    deps: Deps, interaction: discord.Interaction, opponent: discord.abc.User, stake: int
) -> None:
    """대결을 신청하고 상대를 부르는 카드를 채널에 올립니다."""
    if opponent.bot:
        await interaction.response.send_message("봇과는 대결할 수 없습니다.", ephemeral=True)
        return
    try:
        duel = await deps.fishing.challenge(
            interaction.user.id, str(interaction.id), opponent.id, stake
        )
    except ApiError as err:
        await interaction.response.send_message(err.message, ephemeral=True)
        return
    note = f"<@{duel.opponent_id}>님, 낚시 대결 신청이 왔습니다!"
    await interaction.response.send_message(
        view=board_view(deps, duel, note),
        allowed_mentions=discord.AllowedMentions(users=[opponent]),
    )


async def update_board(client: discord.Client, deps: Deps, duel: Duel) -> bool:
    """점수판을 새 점수로 고칩니다. 점수판을 모르면 False입니다."""
    where = BOARDS.get(duel.id)
    if where is None:
        return False
    if duel.status != "active":
        BOARDS.pop(duel.id, None)
    try:
        channel = client.get_partial_messageable(where[0])
        await channel.get_partial_message(where[1]).edit(
            view=board_view(deps, duel), allowed_mentions=NO_MENTIONS
        )
    except discord.HTTPException as err:
        log.info("failed to update duel board: %s", err.status)
        return False
    return True


class StakeModal(discord.ui.Modal, title="⚔️ 낚시 대결 신청"):
    """우클릭 메뉴에서 판돈을 받는 입력창"""

    stake: discord.ui.TextInput[StakeModal] = discord.ui.TextInput(
        label="판돈 (각자 맡길 금액, 없으면 0)", default="0", max_length=16
    )

    def __init__(self, deps: Deps, opponent: discord.abc.User) -> None:
        super().__init__()
        self.deps = deps
        self.opponent = opponent

    async def on_submit(self, interaction: discord.Interaction) -> None:
        text = self.stake.value.replace(",", "").strip()
        if not text.isdecimal():
            await interaction.response.send_message(
                "판돈은 0 이상의 숫자로 적어 주세요.", ephemeral=True
            )
            return
        await challenge(self.deps, interaction, self.opponent, int(text))


async def _latest(press: Press, duel_id: str) -> Duel | None:
    """누른 사람의 최근 대결이 이 대결이면 돌려줍니다. 참가자가 아니면 None입니다."""
    try:
        latest = await press.deps.fishing.latest_duel(press.user.id)
    except ApiError:
        return None
    if latest.duel is None or latest.duel.id != duel_id:
        return None
    return latest.duel


@Router.route(APP, "daccept")
async def on_accept(press: Press) -> None:
    duel_id = press.arg
    try:
        duel = await press.deps.fishing.accept_duel(press.user.id, f"accept-{duel_id}", duel_id)
        await press.deps.currency.refresh(press.user.id)
    except ApiError as err:
        if err.code == "DUEL_NOT_FOUND":
            # 신청받은 사람이 아니면 조용히 무시합니다.
            await press.interaction.response.defer()
            return
        await press.error(err.message)
        return
    message = press.interaction.message
    if message is not None:
        BOARDS[duel.id] = (message.channel.id, message.id)
    await press.show(board_view(press.deps, duel, "⚔️ 대결 시작!"))


@Router.route(APP, "ddecline")
async def on_decline(press: Press) -> None:
    try:
        duel = await press.deps.fishing.decline_duel(press.user.id, press.arg)
    except ApiError as err:
        if err.code == "DUEL_NOT_FOUND":
            await press.interaction.response.defer()
            return
        await press.error(err.message)
        return
    await press.show(board_view(press.deps, duel))


@Router.route(APP, "dcast")
async def on_duel_cast(press: Press) -> None:
    from azit_bot.fishing_app import remember_card, start_cast

    duel = await _latest(press, press.arg)
    if duel is None:
        await press.interaction.response.defer()
        return
    if duel.status != "active":
        await press.show(board_view(press.deps, duel))
        return
    message = press.interaction.message
    if message is not None:
        BOARDS.setdefault(duel.id, (message.channel.id, message.id))
    if await start_cast(press.deps, press.interaction, None, 1, new_card=True):
        await remember_card(press.interaction)
