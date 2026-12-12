from __future__ import annotations

import logging
import re
from collections.abc import Awaitable, Callable
from dataclasses import dataclass, field
from typing import TYPE_CHECKING, ClassVar

import discord

if TYPE_CHECKING:
    from azit_bot.api import AzitClient
    from azit_bot.currency import Currency
    from azit_bot.fishing_api import FishingApi

# custom_id 형식 버전입니다. 형식을 바꾸면 올리고, 옛 버튼은 모르는 버튼으로 안내합니다.
VERSION = "az1"
NOBODY = "-"
MAX_CUSTOM_ID = 100
TEMPLATE = re.compile(
    rf"{VERSION}:(?P<app>[a-z]+):(?P<action>[a-z0-9_]+):(?P<owner>\d{{1,20}}|{NOBODY}):(?P<arg>.*)"
)
NO_MENTIONS = discord.AllowedMentions.none()

log = logging.getLogger(__name__)

type Handler = Callable[[Press], Awaitable[None]]


@dataclass(frozen=True)
class Deps:
    """버튼 처리기가 쓰는 API 클라이언트와 설정"""

    api: AzitClient
    fishing: FishingApi
    currency: Currency

    def money(self, amount: int) -> str:
        return self.currency.format(amount)


@dataclass(frozen=True)
class Key:
    """custom_id에 담긴 앱·동작·주인·대상"""

    app: str
    action: str
    # 누구나 누를 수 있으면 None입니다.
    owner: int | None
    arg: str = ""

    def encode(self) -> str:
        owner = NOBODY if self.owner is None else str(self.owner)
        custom_id = f"{VERSION}:{self.app}:{self.action}:{owner}:{self.arg}"
        if len(custom_id) > MAX_CUSTOM_ID:
            raise ValueError(f"custom_id too long: {custom_id!r}")
        return custom_id

    @classmethod
    def decode(cls, custom_id: str) -> Key | None:
        match = TEMPLATE.fullmatch(custom_id)
        if match is None:
            return None
        owner = None if match["owner"] == NOBODY else int(match["owner"])
        return cls(match["app"], match["action"], owner, match["arg"])


@dataclass
class Press:
    """버튼·메뉴 한 번 누름"""

    interaction: discord.Interaction
    key: Key
    deps: Deps
    values: list[str] = field(default_factory=list)

    @property
    def user(self) -> discord.User | discord.Member:
        return self.interaction.user

    @property
    def arg(self) -> str:
        return self.key.arg

    async def show(self, view: discord.ui.LayoutView) -> None:
        """누른 메시지를 새 화면으로 고칩니다."""
        if self.interaction.response.is_done():
            await self.interaction.edit_original_response(view=view, allowed_mentions=NO_MENTIONS)
        else:
            await self.interaction.response.edit_message(view=view, allowed_mentions=NO_MENTIONS)

    async def show_from(self, load: Callable[[], Awaitable[discord.ui.LayoutView]]) -> None:
        """화면을 불러와 고칩니다. API가 거부하면 카드는 두고 이유만 본인에게 보여 줍니다."""
        from azit_bot.api import ApiError

        try:
            view = await load()
        except ApiError as err:
            await self.error(err.message)
            return
        await self.show(view)

    async def private(self, view: discord.ui.LayoutView | None = None, text: str = "") -> None:
        """누른 사람에게만 보이는 창을 띄웁니다."""
        kwargs: dict[str, object] = {"ephemeral": True}
        if view is not None:
            kwargs["view"] = view
        else:
            kwargs["content"] = text
        if self.interaction.response.is_done():
            await self.interaction.followup.send(**kwargs)  # type: ignore[arg-type]
        else:
            await self.interaction.response.send_message(**kwargs)  # type: ignore[arg-type]

    async def error(self, message: str) -> None:
        await self.private(text=message)


class Router:
    """custom_id의 (앱, 동작)을 처리기로 보내는 표"""

    handlers: ClassVar[dict[tuple[str, str], Handler]] = {}
    deps: ClassVar[Deps | None] = None
    # 처리 중인 유저입니다. 연타는 조용히 무시합니다.
    busy: ClassVar[set[int]] = set()

    @classmethod
    def route(cls, app: str, action: str) -> Callable[[Handler], Handler]:
        def register(handler: Handler) -> Handler:
            cls.handlers[(app, action)] = handler
            return handler

        return register

    @classmethod
    async def dispatch(cls, interaction: discord.Interaction, key: Key, values: list[str]) -> None:
        handler = cls.handlers.get((key.app, key.action))
        if handler is None or cls.deps is None:
            log.warning("no handler for %s:%s", key.app, key.action)
            return
        user = interaction.user.id
        if (key.owner is not None and key.owner != user) or user in cls.busy:
            # 남의 화면이나 연타는 아무것도 바꾸지 않고 받기만 합니다.
            await interaction.response.defer()
            return
        cls.busy.add(user)
        try:
            await handler(Press(interaction, key, cls.deps, values))
        finally:
            cls.busy.discard(user)


class AzitItem(discord.ui.DynamicItem[discord.ui.Item], template=TEMPLATE):  # type: ignore[type-arg]
    """봇을 다시 켜도, 시간이 지나도 눌리는 버튼·메뉴"""

    def __init__(self, item: discord.ui.Button | discord.ui.Select) -> None:  # type: ignore[type-arg]
        super().__init__(item)

    @classmethod
    async def from_custom_id(
        cls,
        interaction: discord.Interaction,
        item: discord.ui.Item,  # type: ignore[type-arg]
        match: re.Match[str],
        /,
    ) -> AzitItem:
        return cls(item)  # type: ignore[arg-type]

    async def callback(self, interaction: discord.Interaction) -> None:  # type: ignore[override]
        key = Key.decode(self.custom_id)
        if key is not None:
            values = list(getattr(self.item, "values", []))
            await Router.dispatch(interaction, key, values)


def button(
    key: Key,
    label: str,
    *,
    emoji: str | None = None,
    style: discord.ButtonStyle = discord.ButtonStyle.secondary,
    disabled: bool = False,
) -> AzitItem:
    return AzitItem(
        discord.ui.Button(
            label=label, emoji=emoji, style=style, disabled=disabled, custom_id=key.encode()
        )
    )


def select(
    key: Key,
    options: list[discord.SelectOption],
    *,
    placeholder: str | None = None,
    max_values: int = 1,
) -> AzitItem:
    return AzitItem(
        discord.ui.Select(
            custom_id=key.encode(),
            options=options,
            placeholder=placeholder,
            max_values=min(max_values, len(options)),
        )
    )


async def open_card(
    interaction: discord.Interaction, load: Callable[[], Awaitable[discord.ui.LayoutView]]
) -> bool:
    """앱 카드를 채널에 새로 엽니다. 실패하면 본인에게만 알리고 False입니다."""
    from azit_bot.api import ApiError

    try:
        view = await load()
    except ApiError as err:
        await interaction.response.send_message(err.message, ephemeral=True)
        return False
    await interaction.response.send_message(view=view, allowed_mentions=NO_MENTIONS)
    return True


def register(bot: discord.Client, deps: Deps) -> None:
    """봇이 시작할 때 처리기 표와 영구 버튼을 등록합니다."""
    Router.deps = deps
    bot.add_dynamic_items(AzitItem)
