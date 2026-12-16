import asyncio
from datetime import UTC, datetime
from unittest.mock import AsyncMock

import pytest
from fakes import buttons, deps, interaction, press, shown, texts

from azit_bot import fishing_app, fishing_duel, fishing_more, fishing_storage
from azit_bot.api import ApiError, Wallet
from azit_bot.fishing_api import (
    Aquarium,
    Cast,
    CaughtFish,
    Dex,
    DexEntry,
    Duel,
    LatestDuel,
    Reel,
    Sale,
    SaleGrade,
    SalePlan,
    Species,
    Spot,
    Spots,
    Stack,
    Storage,
    Today,
)
from azit_bot.router import Key, Router

NOW = datetime(2026, 12, 12, tzinfo=UTC)
CARP = Species(
    id=2,
    name="붕어",
    description="",
    grade="common",
    spot="river",
    min_length=100,
    max_length=400,
    is_variant=False,
    is_junk=False,
)


def storage() -> Storage:
    return Storage(
        level=1,
        name="양동이",
        capacity=30,
        held=2,
        next_upgrade_cost=1000,
        rod_level=0,
        next_enhance=None,
        sell_all_value=300,
        stacks=[Stack(species=CARP, length=250, quantity=2, value=150)],
    )


def dex() -> Dex:
    entry = DexEntry(
        species=CARP,
        caught_count=2,
        max_length=250,
        first_caught_at=NOW,
        server_count=3,
        first_discoverer="1",
    )
    return Dex(discovered=1, total=1, entries=[entry])


def spots(*extra: Spot) -> Spots:
    river = Spot(key="river", name="강", unlock_cost=0, unlocked=True)
    return Spots(spots=[river, *extra])


def plan(token: str = "ab12") -> SalePlan:
    grades = [
        SaleGrade(grade=g, included=g == "common", count=2 if g == "common" else 0, value=0)
        for g in ("common", "uncommon", "rare", "epic", "legendary", "mythic")
    ]
    return SalePlan(
        grades=grades,
        protected=1,
        count=1,
        payout=150,
        token=token,
    )


def cast() -> Cast:
    return Cast(
        cast_id="c1",
        spot_name="강",
        rod_level=0,
        rod_granted=False,
        wait_ms=10**9,
        bite_at=NOW,
        duel_id=None,
    )


def reel() -> Reel:
    fish = CaughtFish(
        species=CARP,
        length=250,
        value=150,
        first_catch=False,
        personal_record=False,
        server_record=False,
        first_catch_bonus=0,
        todays_fish_bonus=0,
        announce=False,
    )
    return Reel(outcome="caught", fish=fish, bottle=None, duel_id=None, balance=None)


def duel(status: str = "pending") -> Duel:
    return Duel(
        id="d1",
        challenger_id="1",
        opponent_id="2",
        stake=0,
        casts=3,
        status=status,  # type: ignore[arg-type]
        challenger_score=0,
        opponent_score=0,
        challenger_casts=0,
        opponent_casts=0,
        winner_id=None,
        accept_by=NOW,
        ends_at=None,
    )


def fishing_deps(**extra: object):
    apis: dict[str, object] = {
        "wallet": AsyncMock(return_value=Wallet(user_id="1", balance=5000)),
        "f_storage": AsyncMock(return_value=storage()),
        "f_dex": AsyncMock(return_value=dex()),
        "f_today": AsyncMock(return_value=Today(species=None, bonus=0)),
        "f_spots": AsyncMock(return_value=spots()),
        "f_plan_sale": AsyncMock(return_value=plan()),
        "f_aquarium": AsyncMock(
            return_value=Aquarium(level=1, slots=3, next_expand_cost=500, fish=[])
        ),
        "f_cast": AsyncMock(return_value=cast()),
        "f_reel": AsyncMock(return_value=reel()),
        "f_latest_duel": AsyncMock(return_value=LatestDuel(duel=None)),
    }
    apis.update(extra)
    return deps(**apis)


@pytest.fixture(autouse=True)
def clean_state():
    yield
    for task in list(fishing_app._tasks):
        task.cancel()
    fishing_app.LIVE.clear()
    fishing_app.LAST.clear()
    fishing_duel.BOARDS.clear()


def ids(view) -> list[str]:
    return [custom_id for _, custom_id, _ in buttons(view)]


async def test_home_is_a_hub_with_nav_row_and_green_cast() -> None:
    fishing_app.LAST[1] = "🔵 붕어 34.2cm"
    view = await fishing_app.home(fishing_deps(), interaction().user)

    labels = [label for label, _, _ in buttons(view)]
    assert labels == [
        "보관함",
        "수족관",
        "도감",
        "랭킹",
        "병 편지",
        "낚시터",
        "낚싯대",
        "낚시하기",
        "확률",
    ]
    assert "az1:fish:cast:1:river.1" in ids(view) or "az1:fish:cast:1:.1" in ids(view)
    assert "잔액 5,000톨 · 직전 🔵 붕어 34.2cm" in texts(view)
    assert all(len(i) <= 100 for i in ids(view))


async def test_cast_then_reel_on_the_same_card() -> None:
    d = fishing_deps()
    p = press(Key("fish", "cast", 1, ".1"), d)
    await Router.handlers[("fish", "cast")](p)
    assert "찌" in texts(shown(p.interaction)) or buttons(shown(p.interaction))

    r = press(Key("fish", "reel", 1, "c1..1"), d)
    await Router.handlers[("fish", "reel")](r)
    labels = [label or "" for label, _, _ in buttons(shown(r.interaction))]
    assert "다시 던지기" in labels
    assert any(label.startswith("팔기") for label in labels)
    d.fishing.reel.assert_awaited_once_with(1, "reel-c1", "c1")


async def test_second_reel_of_a_finished_cast_is_ignored() -> None:
    d = fishing_deps()
    live = fishing_app.Live(reeled=True)
    fishing_app.LIVE["c1"] = live
    p = press(Key("fish", "reel", 1, "c1..1"), d)

    await Router.handlers[("fish", "reel")](p)

    p.interaction.response.defer.assert_awaited_once()
    d.fishing.reel.assert_not_awaited()


async def test_sale_screen_sells_exactly_the_planned_token() -> None:
    sale = Sale(sold=1, payout=150, balance=5150)
    d = fishing_deps(f_sell_by_rule=AsyncMock(return_value=sale))
    view = await fishing_storage.sale(d, interaction().user, fishing_storage.Rule(1, None, True))
    sold = [i for i in ids(view) if i.startswith("az1:fish:sold:")]
    assert len(sold) == 1
    assert sold[0].endswith(".ab12")

    p = press(Key.decode(sold[0]), d)  # type: ignore[arg-type]
    await Router.handlers[("fish", "sold")](p)

    args = d.fishing.sell_by_rule.await_args.args
    assert args[1] == "rule-ab12"
    assert args[-1] == "ab12"
    assert "판매" in texts(shown(p.interaction))


async def test_stale_sale_redraws_and_explains() -> None:
    stale = ApiError("STALE_SALE", "보관함이 바뀌었어요")
    d = fishing_deps(f_sell_by_rule=AsyncMock(side_effect=stale))
    p = press(Key("fish", "sold", 1, "1.0.1.zz"), d)

    await Router.handlers[("fish", "sold")](p)

    p.interaction.response.edit_message.assert_awaited_once()
    p.interaction.followup.send.assert_awaited_once()


async def test_other_fishing_tabs_render() -> None:
    d = fishing_deps()
    user = interaction().user
    for view in [
        await fishing_storage.storage(d, user),
        await fishing_more.dex(d, user),
        await fishing_more.aquarium(d, user),
        await fishing_more.spots(d, user),
        await fishing_more.rod(d, user),
    ]:
        assert texts(view)
        assert all(len(i) <= 100 and Key.decode(i) for i in ids(view))


async def test_duel_offer_is_ownerless_and_ignores_strangers() -> None:
    d = fishing_deps(f_accept_duel=AsyncMock(side_effect=ApiError("DUEL_NOT_FOUND", "x")))
    view = fishing_duel.board_view(d, duel())
    assert ids(view) == ["az1:fish:daccept:-:d1", "az1:fish:ddecline:-:d1"]

    p = press(Key("fish", "daccept", None, "d1"), d, user_id=3)
    await Router.handlers[("fish", "daccept")](p)

    p.interaction.response.defer.assert_awaited_once()
    p.interaction.followup.send.assert_not_awaited()


async def test_accepted_duel_becomes_a_scoreboard() -> None:
    d = fishing_deps(f_accept_duel=AsyncMock(return_value=duel("active")))
    p = press(Key("fish", "daccept", None, "d1"), d, user_id=2)

    await Router.handlers[("fish", "daccept")](p)

    assert ids(shown(p.interaction)) == ["az1:fish:dcast:-:d1"]


async def test_duel_cast_only_for_players() -> None:
    d = fishing_deps()
    p = press(Key("fish", "dcast", None, "d1"), d, user_id=3)

    await Router.handlers[("fish", "dcast")](p)

    p.interaction.response.defer.assert_awaited_once()
    d.fishing.cast.assert_not_awaited()


async def test_duel_cast_opens_a_new_fishing_card() -> None:
    d = fishing_deps(f_latest_duel=AsyncMock(return_value=LatestDuel(duel=duel("active"))))
    p = press(Key("fish", "dcast", None, "d1"), d, user_id=2)

    await Router.handlers[("fish", "dcast")](p)
    await asyncio.sleep(0)

    p.interaction.response.send_message.assert_awaited_once()
    d.fishing.cast.assert_awaited_once()


def test_bite_keeps_the_label_turns_green_and_pings_the_owner() -> None:
    user = interaction().user
    waiting = fishing_app.waiting_view(user, cast(), None, 1, bitten=False)
    bitten = fishing_app.waiting_view(user, cast(), None, 1, bitten=True)

    assert buttons(waiting) == buttons(bitten)
    assert buttons(bitten)[0][0] == "낚싯대 들기"
    assert "<@1> 입질!" in texts(bitten) and "<@1>" not in texts(waiting)
    mentions = fishing_app.bite_mentions(1)
    assert [u.id for u in mentions.users] == [1]  # type: ignore[union-attr]


async def test_bite_edit_allows_only_the_owner_mention(monkeypatch: pytest.MonkeyPatch) -> None:
    waits: list[float] = []

    async def record(seconds: float) -> None:
        waits.append(seconds)

    monkeypatch.setattr(fishing_app.asyncio, "sleep", record)
    d = fishing_deps(f_shown=AsyncMock())
    i = interaction(1)
    fishing_app.LIVE["c1"] = fishing_app.Live()

    await fishing_app._bite_later(d, i, cast(), None, 1)  # type: ignore[arg-type]

    bite, closed = (c.kwargs for c in i.edit_original_response.await_args_list)
    assert [u.id for u in bite["allowed_mentions"].users] == [1]
    # 결과로 바뀌면 멘션을 다시 막습니다.
    assert closed["allowed_mentions"].users is False
    # 챔질 시간(5초)이 지나면 바로 도망간 것으로 닫습니다.
    assert waits[-1] == 5 + fishing_app.ESCAPE_GRACE


async def test_reel_result_uses_grade_color_and_remembers_last_catch() -> None:
    d = fishing_deps()
    r = press(Key("fish", "reel", 1, "c1..1"), d)

    await Router.handlers[("fish", "reel")](r)

    view = shown(r.interaction)
    assert "⚪ 붕어를 낚았다!" in texts(view)
    labels = [label for label, _, _ in buttons(view)]
    assert labels == ["다시 던지기", "팔기 150톨", "수족관에", "자랑하기", "돌아가기"]
    assert fishing_app.LAST[1] == "⚪ 붕어 25.0cm"


async def test_fish_info_only_for_caught_fish() -> None:
    from azit_bot.fishing_api import RecordHolder, SpeciesStats

    stats = SpeciesStats(
        species=CARP,
        min_value=10,
        max_value=80,
        server_count=3,
        my_count=2,
        first_discoverer="1",
        most_caught=RecordHolder(user_id="1", value=2),
        longest=RecordHolder(user_id="1", value=250),
        shortest=RecordHolder(user_id="2", value=120),
    )
    d = fishing_deps(f_species=AsyncMock(return_value=stats))
    p = press(Key("fish", "fishinfo", 1), d, values=["2"])

    await Router.handlers[("fish", "fishinfo")](p)

    body = texts(shown(p.interaction))
    assert "**가치** 10톨 ~ 80톨" in body
    assert "**가장 작음** <@2> 12.0cm" in body

    stranger = press(Key("fish", "fishinfo", 1), d, values=["99"])
    await Router.handlers[("fish", "fishinfo")](stranger)
    stranger.interaction.response.send_message.assert_awaited_once()
    assert stranger.interaction.response.send_message.await_args.kwargs["ephemeral"]


async def test_anyone_can_read_found_letter_privately() -> None:
    from azit_bot.fishing_api import BottleLetter

    letter = BottleLetter(id=4, thrower_id="2", message="안녕", found_by="1", found_at=NOW)
    d = fishing_deps(f_bottle=AsyncMock(return_value=letter))

    p = press(Key("fish", "readletter", None, "4"), d, user_id=3)
    await Router.handlers[("fish", "readletter")](p)

    sent = p.interaction.response.send_message.await_args.kwargs
    assert sent["ephemeral"] and ">>> 안녕" in texts(sent["view"])
    d.fishing.bottle.assert_awaited_once_with(3, 4)


async def test_hub_marks_todays_fish_as_caught() -> None:
    d = fishing_deps(f_today=AsyncMock(return_value=Today(species=CARP, bonus=500, caught=True)))
    view = await fishing_app.home(d, interaction().user)  # type: ignore[arg-type]

    assert "**오늘의 물고기** ⚪ 붕어 (✅ 오늘 잡음)" in texts(view)


async def test_thief_info_shows_stolen_rice_as_negative() -> None:
    from azit_bot.fishing_api import SpeciesStats

    thief = CARP.model_copy(update={"steals": True})
    stats = SpeciesStats(
        species=thief,
        min_value=10,
        max_value=80,
        server_count=1,
        my_count=1,
        first_discoverer="1",
        most_caught=None,
        longest=None,
        shortest=None,
    )
    d = fishing_deps(f_species=AsyncMock(return_value=stats))
    view = await fishing_more.fish_info(d, interaction().user, 2)  # type: ignore[arg-type]

    assert "**뺏어 가는 쌀** 최대 80톨" in texts(view)


async def test_big_catch_posts_nothing_extra_to_the_channel() -> None:
    big = reel()
    big.fish.announce = True  # type: ignore[union-attr]
    big.fish.server_record = True  # type: ignore[union-attr]
    d = fishing_deps(f_reel=AsyncMock(return_value=big))
    r = press(Key("fish", "reel", 1, "c1..1"), d)

    await Router.handlers[("fish", "reel")](r)

    r.interaction.followup.send.assert_not_awaited()


async def test_found_letter_is_posted_to_the_channel_apart_from_the_result_card() -> None:
    from azit_bot.fishing_api import Bottle

    found = reel()
    found.bottle = Bottle(id=9, thrower_id="2", message="앞부분", truncated=True, gift=0)
    d = fishing_deps(f_reel=AsyncMock(return_value=found))
    r = press(Key("fish", "reel", 1, "c1..1"), d)

    await Router.handlers[("fish", "reel")](r)

    assert "앞부분" not in texts(shown(r.interaction))
    sent = r.interaction.followup.send.await_args.kwargs
    assert "ephemeral" not in sent
    assert ">>> 앞부분…" in texts(sent["view"])
    assert "az1:fish:readletter:-:9" in ids(sent["view"])


async def test_brag_posts_card_once_and_removes_button() -> None:
    d = fishing_deps(f_reel=AsyncMock(return_value=reel()))
    r = press(Key("fish", "reel", 1, "c1..1"), d)
    await Router.handlers[("fish", "reel")](r)
    result = shown(r.interaction)
    brag_id = next(i for i in ids(result) if ":brag:" in i)

    b = press(Key.decode(brag_id), d)  # type: ignore[arg-type]
    await Router.handlers[("fish", "brag")](b)

    assert not any(":brag:" in i for i in ids(shown(b.interaction)))
    sent = b.interaction.followup.send.await_args.kwargs
    assert "<@1>님이 낚았어요" in texts(sent["view"])
    assert "붕어" in texts(sent["view"])

    again = press(Key.decode(brag_id), d)  # type: ignore[arg-type]
    await Router.handlers[("fish", "brag")](again)
    again.interaction.followup.send.assert_not_awaited()
