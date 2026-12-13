from datetime import UTC, date, datetime
from unittest.mock import AsyncMock

from fakes import buttons, deps, interaction, press, shown, texts, user

from azit_bot import wallet_app
from azit_bot.api import (
    ApiError,
    CheckinOdds,
    CheckinResult,
    CoinflipOdds,
    GameOdds,
    Inventory,
    LedgerItem,
    LedgerPage,
    TransferResult,
    Wallet,
)
from azit_bot.router import Key, Router


def entry(i: int, amount: int = 10, reason: str = "checkin") -> LedgerItem:
    return LedgerItem(
        id=i,
        amount=amount,
        balance_after=100,
        reason=reason,  # type: ignore[arg-type]
        created_at=datetime(2026, 12, 12, tzinfo=UTC),
    )


def wallet_deps(**extra: object):
    apis: dict[str, object] = {
        "wallet": AsyncMock(return_value=Wallet(user_id="1", balance=12_340)),
        "ledger": AsyncMock(
            return_value=LedgerPage(
                entries=[entry(2, 1520), entry(1, -500, "game_bet")], next_before=None
            )
        ),
    }
    apis.update(extra)
    return deps(**apis)


async def test_home_shows_balance_recent_and_actions() -> None:
    view = await wallet_app.home(wallet_deps(), user(1))  # type: ignore[arg-type]

    assert "### 💰 유저1의 지갑" in texts(view)
    assert "잔액 : **12,340톨**" in texts(view)
    assert "최근 거래 +1,520톨 출석 · -500톨 동전 배팅" in texts(view)
    labels = [label for label, _, _ in buttons(view)]
    assert labels == ["거래 내역", "가방", "출석하기", "송금", "출석 보상"]


async def test_checkin_press_rewrites_the_same_card() -> None:
    d = wallet_deps(
        checkin=AsyncMock(
            return_value=CheckinResult(date=date(2026, 12, 12), reward=1520, bonus=False, balance=1)
        )
    )
    p = press(Key("wal", "checkin", 1), d)

    await Router.handlers[("wal", "checkin")](p)

    d.api.checkin.assert_awaited_once_with(1, "99")
    view = shown(p.interaction)
    assert "### 📅 12월 12일 출석 완료! +1,520톨" in texts(view)
    assert "잔액 : **1톨** (+1,520톨)" in texts(view)
    assert buttons(view) == [("돌아가기", "az1:wal:home:1:", False)]


async def test_checkin_command_card_has_no_buttons_and_bonus_is_big() -> None:
    d = wallet_deps(
        checkin=AsyncMock(
            return_value=CheckinResult(
                date=date(2026, 12, 12), reward=51_480, bonus=True, balance=9
            )
        )
    )
    view = await wallet_app.checkin(d, user(1), "5")  # type: ignore[arg-type]

    assert "## ✨ 출석 대박! +51,480톨" in texts(view)
    assert buttons(view) == []


async def test_checkin_error_is_private() -> None:
    d = wallet_deps(checkin=AsyncMock(side_effect=ApiError("ALREADY", "이미 출석했습니다.")))
    p = press(Key("wal", "checkin", 1), d)

    await Router.handlers[("wal", "checkin")](p)

    p.interaction.response.send_message.assert_awaited_once_with(
        content="이미 출석했습니다.", ephemeral=True
    )


async def test_ledger_pages_with_cursor_in_the_button() -> None:
    d = wallet_deps(
        ledger=AsyncMock(return_value=LedgerPage(entries=[entry(5, 30)], next_before=5))
    )
    p = press(Key("wal", "ledger", 1, "9"), d)

    await Router.handlers[("wal", "ledger")](p)

    d.api.ledger.assert_awaited_once_with(1, before=9)
    view = shown(p.interaction)
    assert "이 쪽 합계 +30톨" in texts(view)
    assert "**+30톨 출석**\n-# └ <t:" in texts(view)
    assert "잔액 100톨" in texts(view)
    assert ("돌아가기", "az1:wal:home:1:", False) in buttons(view)
    assert ("최근", "az1:wal:ledger:1:latest", False) in buttons(view)
    assert ("이전", "az1:wal:ledger:1:5", False) in buttons(view)


async def test_bag_lists_items() -> None:
    d = wallet_deps(
        inventory=AsyncMock(return_value=Inventory(entries=[])),
        f_storage=AsyncMock(return_value=type("S", (), {"stacks": [], "held": 3})()),
    )
    view = await wallet_app.bag(d, user(1))  # type: ignore[arg-type]

    assert "가진 아이템이 없습니다." in texts(view)
    assert "물고기 3마리" in texts(view)


async def test_confirm_puts_recipient_amount_and_key_in_the_button() -> None:
    screen = await wallet_app.confirm(wallet_deps(), user(1), user(2), 5000, "77")  # type: ignore[arg-type]
    view = screen.view()

    assert "<@2>님에게 **5,000톨**을 보냅니다." in texts(view)
    assert "보낸 뒤 잔액 : **7,340톨**" in texts(view)
    assert buttons(view) == [
        ("취소", "az1:wal:home:1:cancel", False),
        ("5,000톨 보내기", "az1:wal:pay:1:2.5000.0.77", False),
    ]


async def test_confirm_disables_send_when_short() -> None:
    screen = await wallet_app.confirm(wallet_deps(), user(1), user(2), 20_000, "77")  # type: ignore[arg-type]

    view = screen.view()
    assert "7,660톨 모자라요" in texts(view)
    assert ("20,000톨 보내기", "az1:wal:pay:1:-", True) in buttons(view)


async def test_pay_sends_once_per_confirm_and_announces() -> None:
    d = wallet_deps(transfer=AsyncMock(return_value=TransferResult(amount=5000, balance=7340)))
    p = press(Key("wal", "pay", 1, "2.5000.0.77"), d)

    await Router.handlers[("wal", "pay")](p)

    d.api.transfer.assert_awaited_once_with(1, "pay-77", 2, 5000, False)
    view = shown(p.interaction)
    assert "### 💸 송금 완료" in texts(view)
    assert "잔액 : **7,340톨** (-5,000톨)" in texts(view)
    announce = p.interaction.followup.send.await_args.kwargs
    assert "<@1> → <@2> **5,000톨**" in texts(announce["view"])


async def test_ask_transfer_rejects_self() -> None:
    i = interaction(1)

    await wallet_app.ask_transfer(wallet_deps(), i, user(1), 10)  # type: ignore[arg-type]

    i.response.send_message.assert_awaited_once_with(
        wallet_app.SELF_TRANSFER_MESSAGE, ephemeral=True
    )


async def test_ask_transfer_from_a_command_opens_a_new_card() -> None:
    i = interaction(1)

    await wallet_app.ask_transfer(wallet_deps(), i, user(2), 10)  # type: ignore[arg-type]

    assert "송금할까요?" in texts(i.response.send_message.await_args.kwargs["view"])


async def test_info_shows_checkin_odds_privately() -> None:
    odds = GameOdds(
        checkin=CheckinOdds(
            reward_min=1000, reward_max=2000, reward_step=1, bonus=50000, bonus_bps=30
        ),
        coinflip=CoinflipOdds(win_bonus_bps=0, loss_divisor_min=1, loss_divisor_max=1),
    )
    p = press(Key("wal", "info", 1, "checkin"), wallet_deps(odds=AsyncMock(return_value=odds)))

    await Router.handlers[("wal", "info")](p)

    sent = p.interaction.response.send_message.await_args.kwargs
    assert sent["ephemeral"]
    assert "1,000톨~2,000톨" in texts(sent["view"])


def test_parse_amount() -> None:
    assert wallet_app.parse_amount("5,000") == 5000
    assert wallet_app.parse_amount(" 5000톨 ") == 5000
    assert wallet_app.parse_amount("0") is None
    assert wallet_app.parse_amount("abc") is None
