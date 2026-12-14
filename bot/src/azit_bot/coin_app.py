"""동전 앱: 결과 카드 한 장에서 같은 금액으로 다시 걸거나 금액을 바꿉니다."""

from __future__ import annotations

import re
from collections import deque

import discord

from azit_bot.api import ApiError, Bet, CoinflipResult, Side
from azit_bot.router import Deps, Key, Press, Router, button
from azit_bot.sale_text import Money, format_bps
from azit_bot.ui import (
    ACCENT_BAD,
    ACCENT_COIN,
    ACCENT_NEUTRAL,
    ACCENT_OK,
    Card,
    Page,
    balance_line,
    info_button,
    notice,
    row,
)

APP = "coin"
ALL_IN_WORDS = frozenset({"올인", "모두", "전부", "all", "ㅇㅇ", "ㅁㄷ"})
HALF_WORDS = frozenset({"절반", "반", "half"})
INVALID_BET_MESSAGE = "금액은 `1000`, `30%`, `절반`, `올인` 중 하나로 입력해 주세요."
DEFAULT_BET = "p10"
RECENT_LIMIT = 5
SIDES: dict[Side, tuple[str, str]] = {"heads": ("앞면", "🌕"), "tails": ("뒷면", "🌑")}

type User = discord.User | discord.Member

RECENT: dict[int, deque[str]] = {}


async def board(
    deps: Deps,
    user: User,
    bet: str = DEFAULT_BET,
    *,
    nonce: str,
    result: CoinflipResult | None = None,
) -> discord.ui.LayoutView:
    """동전 카드입니다. 던진 뒤에는 결과를 제목으로 쓰고 같은 카드에서 바로 다음 판을 겁니다."""
    balance = result.balance if result is not None else (await deps.api.wallet(user.id)).balance
    await deps.currency.refresh(user.id)
    money = deps.money
    amount = bet_amount(bet, balance)
    if result is None:
        title, body, accent = (
            "🪙 동전 던지기",
            "앞면이나 뒷면을 누르면 바로 던져요.",
            ACCENT_NEUTRAL,
        )
        balance_text = balance_line(money(balance))
    else:
        title, body = result_text(result, money)
        accent = ACCENT_OK if result.won else ACCENT_BAD
        balance_text = balance_line(money(balance), result.net, money)
    if result is not None:
        RECENT.setdefault(user.id, deque(maxlen=RECENT_LIMIT)).append("🟢" if result.won else "🔴")
    recent = RECENT.get(user.id, ())
    footer = f"다음 판 걸 금액 {bet_label(bet, money)}"
    if recent:
        footer += f" · 최근 {len(recent)}판 {''.join(recent)}"
    sides = [
        button(
            Key(APP, "flip", user.id, f"{side}.{bet}.{nonce}"),
            f"{label} {money(amount)}",
            emoji=emoji,
            style=discord.ButtonStyle.success,
            disabled=amount <= 0,
        )
        for side, (label, emoji) in SIDES.items()
    ]
    return Page(
        title=title,
        accent=accent,
        body=f"{body}\n{balance_text}",
        footer=footer,
        actions=(
            row(*sides, info_button(APP, user.id, "odds", "배당")),
            bet_row(user.id, bet),
        ),
    ).view()


def bet_row(owner: int, bet: str) -> discord.ui.ActionRow:
    """금액 바꾸기 줄입니다. 고정 금액 대신 비율이라 돈이 불어나도 그대로 씁니다."""
    choices = [
        ("half", "½", half(bet), discord.ButtonStyle.secondary),
        ("double", "2배", double(bet), discord.ButtonStyle.secondary),
        ("tenth", "10%", "p10", discord.ButtonStyle.secondary),
        ("all", "올인", "all", discord.ButtonStyle.danger),
    ]
    buttons = [
        button(Key(APP, "bet", owner, f"{code}.{slot}"), label, style=style, disabled=code == bet)
        for slot, label, code, style in choices
    ]
    buttons.append(button(Key(APP, "custom", owner), "직접 입력", emoji="✏️"))
    return row(*buttons)


def half(bet: str) -> str:
    if bet == "all":
        return "p50"
    if bet.startswith("p"):
        return f"p{max(1, int(bet[1:]) // 2)}"
    return f"e{max(1, int(bet[1:]) // 2)}"


def double(bet: str) -> str:
    if bet == "all":
        return "all"
    if bet.startswith("p"):
        percent = int(bet[1:]) * 2
        return "all" if percent >= 100 else f"p{percent}"
    return f"e{min(int(bet[1:]) * 2, 2**63 - 1)}"


def result_text(result: CoinflipResult, money: Money) -> tuple[str, str]:
    face = SIDES[result.outcome][0]
    stake = money(result.bet)
    if result.won:
        return (
            f"🪙 {face}! 성공 +{money(result.net)}",
            f"{SIDES[result.choice][0]}에 {stake} 걸어 맞혔어요.",
        )
    share = "전부" if result.net == -result.bet else f"1/{result.loss_divisor}"
    return (
        f"🪙 {face}... 실패 -{money(-result.net)}",
        f"{SIDES[result.choice][0]}에 {stake} 걸어 그중 {share}를 잃었어요.",
    )


def bet_amount(bet: str, balance: int) -> int:
    """버튼 라벨에 적을 걸 돈입니다. 실제 금액은 API가 다시 계산합니다."""
    if bet == "all":
        return balance
    if bet.startswith("p"):
        return balance * int(bet[1:]) // 100
    return int(bet[1:])


def bet_label(bet: str, money: Money) -> str:
    if bet == "all":
        return "올인"
    if bet.startswith("p"):
        return f"{bet[1:]}%"
    return money(int(bet[1:]))


def to_api(bet: str) -> Bet:
    if bet == "all":
        return {"kind": "all"}
    if bet.startswith("p"):
        return {"kind": "percent", "percent": int(bet[1:])}
    return {"kind": "exact", "amount": int(bet[1:])}


def parse_bet(text: str) -> str | None:
    """입력한 금액을 버튼에 담는 코드로 바꿉니다. (예: 30% → p30, 1000 → e1000)"""
    text = text.strip().replace(",", "").lower()
    if text in ALL_IN_WORDS:
        return "all"
    if text in HALF_WORDS:
        return "p50"
    if match := re.fullmatch(r"(\d{1,3})\s*%", text):
        percent = int(match.group(1))
        return f"p{percent}" if 1 <= percent <= 100 else None
    if re.fullmatch(r"\d{1,19}", text):
        amount = int(text)
        return f"e{amount}" if 0 < amount < 2**63 else None
    return None


async def flip(
    deps: Deps, user: User, side: Side, bet: str, key: str, nonce: str
) -> discord.ui.LayoutView:
    result = await deps.api.coinflip(user.id, key, side, to_api(bet))
    return await board(deps, user, bet, nonce=nonce, result=result)


class BetModal(discord.ui.Modal, title="🪙 걸 금액"):
    """금액·백분율·올인을 직접 적는 입력창"""

    def __init__(self, deps: Deps) -> None:
        super().__init__()
        self.deps = deps
        self.amount = discord.ui.TextInput(placeholder="1000, 30%, 절반, 올인", max_length=25)
        self.add_item(discord.ui.Label(text="금액", component=self.amount))

    async def on_submit(self, interaction: discord.Interaction) -> None:
        bet = parse_bet(self.amount.value)
        if bet is None:
            await interaction.response.send_message(INVALID_BET_MESSAGE, ephemeral=True)
            return
        try:
            view = await board(self.deps, interaction.user, bet, nonce=str(interaction.id))
        except ApiError as err:
            await interaction.response.send_message(err.message, ephemeral=True)
            return
        await interaction.response.edit_message(view=view)


@Router.route(APP, "bet")
async def on_bet(press: Press) -> None:
    code = press.arg.partition(".")[0]
    bet = code if re.fullmatch(r"all|p\d{1,3}|e\d{1,19}", code) else DEFAULT_BET
    await _show(press, bet, None)


@Router.route(APP, "custom")
async def on_custom(press: Press) -> None:
    await press.interaction.response.send_modal(BetModal(press.deps))


@Router.route(APP, "flip")
async def on_flip(press: Press) -> None:
    match = re.fullmatch(r"(heads|tails)\.([a-z]\d*|all)\.(\d+)", press.arg)
    if match is None:
        return
    side: Side = "heads" if match[1] == "heads" else "tails"
    await _show(press, match[2], (side, f"coin-{match[3]}"))


@Router.route(APP, "info")
async def on_info(press: Press) -> None:
    deps = press.deps
    try:
        coin = (await deps.api.odds(press.user.id)).coinflip
    except ApiError as err:
        await press.error(err.message)
        return
    if coin.loss_divisor_max <= 1:
        loss = "틀리면 배팅액을 전부 잃습니다."
    else:
        loss = (
            "틀리면 배팅액의 1/k를 잃습니다. k는 1부터 상한 사이 무작위이고, 상한은 조금 걸면 "
            f"{coin.loss_divisor_min}, 올인하면 {coin.loss_divisor_max}입니다. "
            "크게 걸수록 덜 잃어요."
        )
    body = f"앞뒤 각 50% · 맞히면 배팅액 + {format_bps(coin.win_bonus_bps)}를 받습니다.\n{loss}"
    await press.private(notice(Card("❔ 동전 배당", body, ACCENT_COIN)))


async def _show(press: Press, bet: str, play: tuple[Side, str] | None) -> None:
    """판을 다시 그립니다. 던진 판이면 다음 판 버튼에 새 멱등키를 넣습니다."""
    nonce = str(press.interaction.id)
    try:
        if play is None:
            view = await board(press.deps, press.user, bet, nonce=nonce)
        else:
            view = await flip(press.deps, press.user, play[0], bet, play[1], nonce)
    except ApiError as err:
        await press.error(err.message)
        return
    await press.show(view)
