from unittest.mock import AsyncMock

from fakes import buttons, deps, interaction, press, shown, texts, user

from azit_bot import coin_app
from azit_bot.api import CoinflipResult, Wallet
from azit_bot.router import Key, Router


def coin_deps(**extra: object):
    apis: dict[str, object] = {
        "wallet": AsyncMock(return_value=Wallet(user_id="1", balance=10_000))
    }
    apis.update(extra)
    return deps(**apis)


def won(net: int = 1000, balance: int = 11_000) -> CoinflipResult:
    return CoinflipResult(
        choice="heads",
        outcome="heads",
        won=True,
        bet=1000,
        net=net,
        loss_divisor=None,
        balance=balance,
    )


async def test_board_shows_bet_buttons_and_amount_on_sides() -> None:
    view = await coin_app.board(coin_deps(), user(1), "p30", nonce="5")  # type: ignore[arg-type]

    found = buttons(view)
    assert ("10%", "az1:coin:bet:1:p10.tenth", False) in found
    assert ("½", "az1:coin:bet:1:p15.half", False) in found
    assert ("2배", "az1:coin:bet:1:p60.double", False) in found
    assert ("올인", "az1:coin:bet:1:all.all", False) in found
    assert ("앞면 3,000톨", "az1:coin:flip:1:heads.p30.5", False) in found
    assert ("뒷면 3,000톨", "az1:coin:flip:1:tails.p30.5", False) in found
    assert "잔액 : **10,000톨**" in texts(view)
    assert "다음 판 걸 금액 30%" in texts(view)


async def test_flip_uses_the_card_nonce_as_key_and_keeps_the_board() -> None:
    d = coin_deps(coinflip=AsyncMock(return_value=won()))
    p = press(Key("coin", "flip", 1, "heads.p10.5"), d)

    await Router.handlers[("coin", "flip")](p)

    d.api.coinflip.assert_awaited_once_with(
        1, "coin-5", "heads", {"kind": "percent", "percent": 10}
    )
    view = shown(p.interaction)
    assert "🪙 앞면! 성공 +1,000톨" in texts(view)
    assert "(+1,000톨)" in texts(view)
    # 다음 판은 새 멱등키를 씁니다.
    assert ("앞면 1,100톨", "az1:coin:flip:1:heads.p10.99", False) in buttons(view)


async def test_recent_results_show_in_the_footer() -> None:
    coin_app.RECENT.clear()
    d = coin_deps(coinflip=AsyncMock(return_value=won()))

    for nonce in "123456":
        view = await coin_app.flip(d, user(1), "heads", "p10", "k", nonce)  # type: ignore[arg-type]

    assert "최근 5판 🟢🟢🟢🟢🟢" in texts(view)


async def test_lost_flip_shows_share() -> None:
    result = CoinflipResult(
        choice="heads", outcome="tails", won=False, bet=1000, net=-500, loss_divisor=2, balance=9500
    )
    title, body = coin_app.result_text(result, lambda a: f"{a:,}톨")

    assert title == "🪙 뒷면... 실패 -500톨"
    assert "1/2" in body


async def test_custom_bet_label() -> None:
    view = await coin_app.board(coin_deps(), user(1), "e2500", nonce="5")  # type: ignore[arg-type]

    assert "다음 판 걸 금액 2,500톨" in texts(view)
    assert ("2배", "az1:coin:bet:1:e5000.double", False) in buttons(view)
    assert ("앞면 2,500톨", "az1:coin:flip:1:heads.e2500.5", False) in buttons(view)


async def test_empty_wallet_disables_sides() -> None:
    d = coin_deps(wallet=AsyncMock(return_value=Wallet(user_id="1", balance=0)))
    view = await coin_app.board(d, user(1), nonce="5")  # type: ignore[arg-type]

    assert ("앞면 0톨", "az1:coin:flip:1:heads.p10.5", True) in buttons(view)


def test_parse_bet() -> None:
    assert coin_app.parse_bet("30%") == "p30"
    assert coin_app.parse_bet("1,000") == "e1000"
    assert coin_app.parse_bet("올인") == "all"
    assert coin_app.parse_bet("절반") == "p50"
    assert coin_app.parse_bet("0") is None
    assert coin_app.parse_bet("101%") is None


def test_to_api() -> None:
    assert coin_app.to_api("all") == {"kind": "all"}
    assert coin_app.to_api("e5") == {"kind": "exact", "amount": 5}


async def test_modal_submit_redraws_with_custom_bet() -> None:
    modal = coin_app.BetModal(coin_deps())
    modal.amount._value = "2500"  # type: ignore[attr-defined]
    i = interaction(1)

    await modal.on_submit(i)  # type: ignore[arg-type]

    assert ("앞면 2,500톨", "az1:coin:flip:1:heads.e2500.99", False) in buttons(shown(i))


def test_half_and_double() -> None:
    assert coin_app.half("all") == "p50"
    assert coin_app.double("p60") == "all"
    assert coin_app.double("e3") == "e6"
