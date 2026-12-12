"""버튼 처리기 테스트에 쓰는 가짜 Discord 인터랙션과 API"""

from types import SimpleNamespace
from unittest.mock import AsyncMock

import discord

from azit_bot.router import Deps, Key, Press

AVATAR = "https://cdn.example.com/avatar.png"


def user(user_id: int = 1, *, bot: bool = False) -> SimpleNamespace:
    return SimpleNamespace(
        id=user_id,
        bot=bot,
        display_name=f"유저{user_id}",
        display_avatar=SimpleNamespace(with_size=lambda size: SimpleNamespace(url=AVATAR)),
    )


def interaction(user_id: int = 1, interaction_id: int = 99) -> SimpleNamespace:
    done = {"value": False}

    def mark(*args: object, **kwargs: object) -> None:
        done["value"] = True

    response = SimpleNamespace(
        edit_message=AsyncMock(side_effect=mark),
        send_message=AsyncMock(side_effect=mark),
        send_modal=AsyncMock(side_effect=mark),
        defer=AsyncMock(side_effect=mark),
        is_done=lambda: done["value"],
    )
    return SimpleNamespace(
        id=interaction_id,
        user=user(user_id),
        response=response,
        followup=SimpleNamespace(send=AsyncMock()),
        edit_original_response=AsyncMock(),
        original_response=AsyncMock(),
        message=None,
        channel=None,
    )


def deps(**apis: object) -> Deps:
    api = SimpleNamespace(**{k: v for k, v in apis.items() if not k.startswith("f_")})
    fishing = SimpleNamespace(**{k[2:]: v for k, v in apis.items() if k.startswith("f_")})
    currency = SimpleNamespace(refresh=AsyncMock(), format=lambda amount: f"{amount:,}톨")
    return Deps(api, fishing, currency)  # type: ignore[arg-type]


def press(key: Key, d: Deps, *, user_id: int = 1, values: list[str] | None = None) -> Press:
    return Press(interaction(user_id), key, d, values or [])  # type: ignore[arg-type]


def shown(i: SimpleNamespace) -> discord.ui.LayoutView:
    """처리기가 같은 메시지를 고친 화면입니다."""
    if i.response.edit_message.await_count:
        return i.response.edit_message.await_args.kwargs["view"]
    return i.edit_original_response.await_args.kwargs["view"]


def texts(view: discord.ui.LayoutView) -> str:
    return "\n".join(
        item.content for item in view.walk_children() if isinstance(item, discord.ui.TextDisplay)
    )


def buttons(view: discord.ui.LayoutView) -> list[tuple[str | None, str, bool]]:
    """(이름, custom_id, 비활성) 목록입니다."""
    found = []
    for item in view.walk_children():
        inner = getattr(item, "item", item)
        if isinstance(inner, discord.ui.Button):
            found.append((inner.label, inner.custom_id or "", inner.disabled))
    return found
