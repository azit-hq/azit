"""지갑 앱: 지갑 허브에서 거래 내역·가방으로 들어갔다가 [돌아가기]로 나옵니다."""

from __future__ import annotations

import asyncio
import logging
import re
from collections.abc import Awaitable, Callable

import discord

from azit_bot.api import ApiError, CheckinResult, LedgerItem, LedgerPage
from azit_bot.odds_text import checkin_odds_line
from azit_bot.router import NO_MENTIONS, Deps, Key, Press, Router, button
from azit_bot.sale_text import Money
from azit_bot.storage_text import format_items
from azit_bot.ui import (
    ACCENT_BIG,
    ACCENT_NEUTRAL,
    ACCENT_OK,
    ACCENT_WALLET,
    Card,
    Page,
    avatar_url,
    back_button,
    balance_line,
    info_button,
    item_line,
    notice,
    object_particle,
    row,
)

APP = "wal"
RECENT_COUNT = 3
INVALID_AMOUNT_MESSAGE = "보낼 금액은 1 이상의 숫자로 적어 주세요. (예: 5000, 5,000)"
PICK_RECIPIENT_MESSAGE = "받는 사람을 골라 주세요."
SELF_TRANSFER_MESSAGE = "자기 자신에게는 보낼 수 없습니다."
# 정수 옵션 한도와 맞춘 금액 상한입니다. 실제 잔액 검사는 API가 합니다.
MAX_AMOUNT = 2**53 - 1
REASON_LABELS = {
    "checkin": "출석",
    "transfer": "송금",
    "game_bet": "동전 배팅",
    "game_payout": "동전 지급",
    "fish_sale": "낚시 판매",
    "fishing_reward": "낚시 보상",
    "rod_enhance": "낚싯대 강화",
    "fishing_upgrade": "낚시 업그레이드",
    "bottle_throw": "병 편지",
    "duel_stake": "대결 판돈",
    "duel_payout": "대결 정산",
    "fish_theft": "물고기에게 뺏김",
}

log = logging.getLogger(__name__)

type User = discord.User | discord.Member


async def home(deps: Deps, user: User) -> discord.ui.LayoutView:
    """지갑 허브입니다. 위는 잔액과 최근 거래, 아래는 이동 줄과 실행 줄입니다."""
    wallet, recent = await asyncio.gather(
        deps.api.wallet(user.id), deps.api.ledger(user.id, RECENT_COUNT)
    )
    await deps.currency.refresh(user.id)
    money = deps.money
    body = balance_line(money(wallet.balance))
    if recent.entries:
        body += "\n-# 최근 거래 " + " · ".join(_short_entry(e, money) for e in recent.entries)
    return Page(
        title=f"💰 {user.display_name}의 지갑",
        accent=ACCENT_WALLET,
        body=body,
        thumbnail=avatar_url(user),
        actions=(
            row(
                button(Key(APP, "ledger", user.id), "거래 내역", emoji="📒"),
                button(Key(APP, "bag", user.id), "가방", emoji="🎒"),
            ),
            row(
                button(
                    Key(APP, "checkin", user.id),
                    "출석하기",
                    emoji="✅",
                    style=discord.ButtonStyle.success,
                ),
                button(
                    Key(APP, "send", user.id),
                    "송금",
                    emoji="💸",
                    style=discord.ButtonStyle.primary,
                ),
                info_button(APP, user.id, "checkin", "출석 보상"),
            ),
        ),
    ).view()


async def ledger(deps: Deps, user: User, before: int | None = None) -> discord.ui.LayoutView:
    """거래 내역 한 쪽입니다. 쪽 위치는 버튼에 들어 있어서 하루 뒤에도 넘길 수 있습니다."""
    page = await deps.api.ledger(user.id, before=before)
    await deps.currency.refresh(user.id)
    return ledger_page(deps, user, page, first=before is None).view()


def ledger_page(deps: Deps, user: User, page: LedgerPage, *, first: bool) -> Page:
    money = deps.money
    lines = [_ledger_line(e, money) for e in page.entries]
    older = page.next_before
    return Page(
        title="📒 거래 내역",
        body="\n".join(lines) or "거래 내역이 없습니다.",
        footer=f"이 쪽 합계 {_signed(sum(e.amount for e in page.entries), money)}",
        actions=(
            row(
                back_button(Key(APP, "home", user.id)),
                button(Key(APP, "ledger", user.id, "latest"), "최근", emoji="⏮", disabled=first),
                button(
                    Key(APP, "ledger", user.id, "end" if older is None else str(older)),
                    "이전",
                    emoji="▶",
                    disabled=older is None,
                ),
            ),
        ),
    )


async def bag(deps: Deps, user: User) -> discord.ui.LayoutView:
    """가진 아이템입니다. 물고기는 낚시 앱의 보관함에 있습니다."""
    inventory, storage = await asyncio.gather(
        deps.api.inventory(user.id), deps.fishing.storage(user.id)
    )
    fish_ids = {s.species.id for s in storage.stacks}
    return Page(
        title="🎒 가방",
        body=format_items(inventory.entries, fish_ids),
        footer=f"물고기 {storage.held:,}마리는 낚시 보관함에 있어요 (`/낚시`)",
        actions=(row(back_button(Key(APP, "home", user.id))),),
    ).view()


async def checkin(
    deps: Deps, user: User, key: str, *, from_hub: bool = False
) -> discord.ui.LayoutView:
    """출석 결과 카드입니다. 허브에서 눌렀으면 [돌아가기]를 붙입니다."""
    result = await deps.api.checkin(user.id, key)
    await deps.currency.refresh(user.id)
    actions = (row(back_button(Key(APP, "home", user.id))),) if from_hub else ()
    return checkin_page(result, deps.money, actions).view()


def checkin_page(result: CheckinResult, money: Money, actions: tuple = ()) -> Page:
    reward = money(result.reward)
    if result.bonus:
        title, accent, note = f"✨ 출석 대박! +{reward}", ACCENT_BIG, "보너스에 당첨됐어요!"
    else:
        day = f"{result.date.month}월 {result.date.day}일"
        title, accent, note = f"📅 {day} 출석 완료! +{reward}", ACCENT_OK, None
    body = balance_line(money(result.balance), result.reward, money)
    if note:
        body = f"{note}\n{body}"
    return Page(
        title=title,
        accent=accent,
        body=body,
        footer="내일 다시 출석할 수 있어요",
        actions=actions,
        large=result.bonus,
    )


async def confirm(deps: Deps, user: User, to: User, amount: int, nonce: str) -> Page:
    """보내기 전 확인 카드입니다. 금액이 적힌 초록 버튼에 받는 사람·금액·멱등키가 들어 있습니다."""
    wallet = await deps.api.wallet(user.id)
    money = deps.money
    after = wallet.balance - amount
    body = f"<@{to.id}>님에게 **{money(amount)}**{object_particle(money(amount))[-1]} 보냅니다."
    if after >= 0:
        body += f" 되돌릴 수 없어요.\n보낸 뒤 {balance_line(money(after))}"
        send = button(
            Key(APP, "pay", user.id, f"{to.id}.{amount}.{int(to.bot)}.{nonce}"),
            f"{money(amount)} 보내기",
            emoji="💸",
            style=discord.ButtonStyle.success,
        )
    else:
        body += f"\n{balance_line(money(wallet.balance))} · {money(-after)} 모자라요"
        send = button(
            Key(APP, "pay", user.id, "-"),
            f"{money(amount)} 보내기",
            emoji="💸",
            style=discord.ButtonStyle.success,
            disabled=True,
        )
    return Page(
        title="💸 송금할까요?",
        accent=ACCENT_NEUTRAL,
        body=body,
        actions=(row(button(Key(APP, "home", user.id, "cancel"), "취소"), send),),
    )


class TransferModal(discord.ui.Modal, title="💸 송금"):
    """받는 사람과 금액을 한 번에 받는 입력창. 받는 사람이 정해져 있으면 금액만 묻습니다."""

    def __init__(self, deps: Deps, recipient: User | None = None, balance: str = "") -> None:
        super().__init__()
        self.deps = deps
        self.recipient = recipient
        if balance:
            self.add_item(discord.ui.TextDisplay(f"지금 잔액 **{balance}**"))
        self.picker: discord.ui.UserSelect | None = None
        if recipient is None:
            self.picker = discord.ui.UserSelect(placeholder="이름을 입력해 찾기", required=True)
            self.add_item(discord.ui.Label(text="받는 사람", component=self.picker))
        self.amount = discord.ui.TextInput(placeholder="5000", min_length=1, max_length=25)
        label = "금액" if recipient is None else f"{recipient.display_name}님에게 보낼 금액"
        self.add_item(discord.ui.Label(text=label[:45], component=self.amount))

    async def on_submit(self, interaction: discord.Interaction) -> None:
        recipient = self.recipient
        if self.picker is not None and self.picker.values:
            recipient = self.picker.values[0]  # type: ignore[assignment]
        if recipient is None:
            await interaction.response.send_message(PICK_RECIPIENT_MESSAGE, ephemeral=True)
            return
        amount = parse_amount(self.amount.value)
        if amount is None:
            await interaction.response.send_message(INVALID_AMOUNT_MESSAGE, ephemeral=True)
            return
        await ask_transfer(self.deps, interaction, recipient, amount)


async def ask_transfer(deps: Deps, interaction: discord.Interaction, to: User, amount: int) -> None:
    """확인 화면을 띄웁니다. 지갑 카드에서 왔으면 그 카드를, 아니면 새 카드를 씁니다."""
    if to.id == interaction.user.id:
        await interaction.response.send_message(SELF_TRANSFER_MESSAGE, ephemeral=True)
        return
    try:
        view = (await confirm(deps, interaction.user, to, amount, str(interaction.id))).view()
    except ApiError as err:
        await interaction.response.send_message(err.message, ephemeral=True)
        return
    if _from_wallet_card(interaction):
        await interaction.response.edit_message(view=view, allowed_mentions=NO_MENTIONS)
    else:
        await interaction.response.send_message(view=view, allowed_mentions=NO_MENTIONS)


def parse_amount(text: str) -> int | None:
    """보낼 금액을 읽습니다. 쉼표와 단위는 무시합니다."""
    digits = re.sub(r"[,\s]", "", text)
    digits = re.sub(r"[^\d]+$", "", digits)
    if not re.fullmatch(r"\d{1,19}", digits):
        return None
    amount = int(digits)
    return amount if 0 < amount <= MAX_AMOUNT else None


@Router.route(APP, "home")
async def on_home(press: Press) -> None:
    await _show(press, lambda: home(press.deps, press.user))


@Router.route(APP, "ledger")
async def on_ledger(press: Press) -> None:
    before = int(press.arg) if press.arg.isdecimal() else None
    await _show(press, lambda: ledger(press.deps, press.user, before))


@Router.route(APP, "bag")
async def on_bag(press: Press) -> None:
    await _show(press, lambda: bag(press.deps, press.user))


@Router.route(APP, "checkin")
async def on_checkin(press: Press) -> None:
    await _show(
        press,
        lambda: checkin(press.deps, press.user, str(press.interaction.id), from_hub=True),
    )


@Router.route(APP, "send")
async def on_send(press: Press) -> None:
    balance = ""
    try:
        balance = press.deps.money((await press.deps.api.wallet(press.user.id)).balance)
    except ApiError as err:
        log.warning("failed to load balance for transfer form: %s", err.code)
    await press.interaction.response.send_modal(TransferModal(press.deps, balance=balance))


@Router.route(APP, "pay")
async def on_pay(press: Press) -> None:
    match = re.fullmatch(r"(\d+)\.(\d+)\.([01])\.(\d+)", press.arg)
    if match is None:
        return
    to_id, amount, to_bot, nonce = int(match[1]), int(match[2]), match[3] == "1", match[4]
    deps = press.deps
    try:
        result = await deps.api.transfer(press.user.id, f"pay-{nonce}", to_id, amount, to_bot)
        await deps.currency.refresh(press.user.id)
    except ApiError as err:
        await press.error(err.message)
        return
    view = sent_page(deps.money, press.user.id, to_id, result.amount, result.balance).view()
    await press.show(view)
    await press.interaction.followup.send(
        view=notice(
            Card(
                "💸 송금",
                f"<@{press.user.id}> → <@{to_id}> **{deps.money(result.amount)}**",
                ACCENT_WALLET,
            )
        ),
        allowed_mentions=discord.AllowedMentions(users=[discord.Object(to_id)]),
    )


def sent_page(money: Money, owner: int, to_id: int, amount: int, balance: int) -> Page:
    sent = money(amount)
    return Page(
        title="💸 송금 완료",
        accent=ACCENT_OK,
        body=(
            f"<@{to_id}>님에게 **{sent}**{object_particle(sent)[-1]} 보냈어요.\n"
            f"{balance_line(money(balance), -amount, money)}"
        ),
        actions=(row(back_button(Key(APP, "home", owner))),),
    )


@Router.route(APP, "info")
async def on_info(press: Press) -> None:
    deps = press.deps
    try:
        odds = (await deps.api.odds(press.user.id)).checkin
    except ApiError as err:
        await press.error(err.message)
        return
    body = (
        f"{checkin_odds_line(odds, deps.money)}\n"
        "하루에 한 번 받을 수 있고, 날짜는 서버 설정 시간대로 바뀝니다."
    )
    await press.private(notice(Card("❔ 출석 보상", body, ACCENT_WALLET)))


async def _show(press: Press, load: Callable[[], Awaitable[discord.ui.LayoutView]]) -> None:
    try:
        view = await load()
    except ApiError as err:
        await press.error(err.message)
        return
    await press.show(view)


def _from_wallet_card(interaction: discord.Interaction) -> bool:
    """버튼을 눌러 연 입력창이면 그 카드를 확인 화면으로 고칩니다."""
    message = interaction.message
    if message is None or not message.components:
        return False
    return any(
        Key.decode(getattr(child, "custom_id", "") or "") is not None
        for child in _walk(message.components)
    )


def _walk(components: list[discord.Component]) -> list[discord.Component]:
    found: list[discord.Component] = []
    for component in components:
        found.append(component)
        children = getattr(component, "children", None) or []
        found.extend(_walk(list(children)))
        accessory = getattr(component, "accessory", None)
        if accessory is not None:
            found.append(accessory)
    return found


def _short_entry(entry: LedgerItem, money: Money) -> str:
    return f"{_signed(entry.amount, money)} {REASON_LABELS[entry.reason]}"


def _ledger_line(entry: LedgerItem, money: Money) -> str:
    stamp = int(entry.created_at.timestamp())
    return item_line(
        f"{_signed(entry.amount, money)} {REASON_LABELS[entry.reason]}",
        f"<t:{stamp}:f> · 잔액 {money(entry.balance_after)}",
    )


def _signed(amount: int, money: Money) -> str:
    sign = "+" if amount > 0 else "-" if amount < 0 else ""
    return f"{sign}{money(abs(amount))}"
