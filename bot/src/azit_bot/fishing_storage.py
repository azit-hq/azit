"""낚시 앱의 보관함 탭과 판매 화면. 판매는 여기 한 곳에서만 합니다."""

from __future__ import annotations

import asyncio
import re
import time

import discord

from azit_bot.api import ApiError
from azit_bot.fishing_api import Grade, SalePlan
from azit_bot.fishing_app import APP, SEP, User, screen, short_id
from azit_bot.fishing_text import GRADE_EMOJIS, GRADE_LABELS
from azit_bot.router import Deps, Key, Press, Router, button, select
from azit_bot.sale_text import (
    Money,
    discount_reason,
    format_bps,
    is_discounted,
    reset_text,
    sale_gauge,
)
from azit_bot.storage_text import arrange, group_line, group_stacks, page_count, page_of
from azit_bot.ui import info_button, row

GRADES: tuple[Grade, ...] = ("common", "uncommon", "rare", "epic", "legendary", "mythic")
# 자주 쓰는 기준: 팔 등급 묶음(비트) → 이름. 비트 0이 일반입니다.
PRESETS = {1: "고급 미만 (일반만)", 3: "희귀 미만", 7: "영웅 미만", 63: "전부"}
DEFAULT_MASK = 3
INVALID_PRICE_MESSAGE = "가격은 숫자로 적어 주세요. (예: 500)"


class Rule:
    """판매 기준. 버튼 custom_id에 `등급비트.가격상한.보호`로 들어갑니다."""

    def __init__(
        self, mask: int = DEFAULT_MASK, max_value: int | None = None, keep_best: bool = True
    ) -> None:
        self.mask = mask & 63
        self.max_value = max_value
        self.keep_best = keep_best

    @property
    def grades(self) -> list[str]:
        return [g for i, g in enumerate(GRADES) if self.mask >> i & 1]

    def encode(self) -> str:
        max_value = "" if self.max_value is None else str(self.max_value)
        return SEP.join([str(self.mask), max_value, "1" if self.keep_best else "0"])

    @classmethod
    def decode(cls, text: str) -> Rule:
        match = re.fullmatch(r"(\d{1,2})\.(\d{0,19})\.([01])", text)
        if match is None:
            return cls()
        max_value = int(match[2]) if match[2] else None
        return cls(int(match[1]), max_value, match[3] == "1")

    def toggled(self, grade: Grade) -> Rule:
        return Rule(self.mask ^ (1 << GRADES.index(grade)), self.max_value, self.keep_best)

    def label(self, money: Money) -> str:
        names = PRESETS.get(self.mask) or (
            ", ".join(GRADE_LABELS[g] for g in self.grades) or "고른 등급 없음"
        )
        if self.max_value is not None:
            names += f" · 한 마리 {money(self.max_value)} 이하"
        return names


async def storage(
    deps: Deps, user: User, page: int = 0, note: str | None = None
) -> discord.ui.LayoutView:
    """어종별로 묶은 보관함 한 쪽과 [판매], 보관함 넓히기."""
    data, wallet = await asyncio.gather(deps.fishing.storage(user.id), deps.api.wallet(user.id))
    money = deps.money
    groups = arrange(group_stacks(data.stacks), "all", "value")
    pages = page_count(groups)
    page = min(max(page, 0), pages - 1)
    lines = [group_line(g, money) for g in page_of(groups, page)] or ["보관함이 비어 있습니다."]
    if note:
        lines.insert(0, f"{note}\n")
    lines.append(f"\n{sale_gauge(data.sale, money)}")
    actions: list[discord.ui.Item] = [
        button(
            Key(APP, "sale", user.id, Rule().encode()),
            "판매",
            emoji="💰",
            style=discord.ButtonStyle.success,
            disabled=not data.stacks,
        )
    ]
    if data.next_upgrade_cost is not None:
        actions.append(
            button(
                Key(APP, "upgrade", user.id, short_id(_nonce())),
                f"넓히기 {money(data.next_upgrade_cost)}",
                emoji="⬆️",
                disabled=wallet.balance < data.next_upgrade_cost,
            )
        )
    if pages > 1:
        actions.append(
            button(Key(APP, "storage", user.id, str(page - 1)), "", emoji="◀️", disabled=page == 0)
        )
        actions.append(
            button(
                Key(APP, "storage", user.id, str(page + 1)),
                "",
                emoji="▶️",
                disabled=page >= pages - 1,
            )
        )
    return screen(
        user,
        "보관함",
        tab="storage",
        title=f"🧺 {data.name} {data.held:,}/{data.capacity:,}마리",
        body="\n".join(lines),
        footer=f"{page + 1}/{pages}쪽 · {len(groups):,}종",
        actions=(row(*actions),),
        balance=money(wallet.balance),
    ).view()


async def sale(deps: Deps, user: User, rule: Rule) -> discord.ui.LayoutView:
    """판매 화면입니다. 기준대로 고른 미리보기를 보여 주고 [팔기]는 그 금액 그대로만 팝니다."""
    plan, wallet = await asyncio.gather(
        deps.fishing.plan_sale(user.id, rule.grades, rule.max_value, rule.keep_best),
        deps.api.wallet(user.id),
    )
    return sale_screen(deps, user, rule, plan, wallet.balance).view()


def sale_screen(deps: Deps, user: User, rule: Rule, plan: SalePlan, balance: int):
    money = deps.money
    items: list[discord.ui.Item] = [rule_select(user.id, rule, money)]
    for group in plan.grades:
        mark = "✅" if group.included else "◻️"
        text = (
            f"{mark} {GRADE_EMOJIS[group.grade]} {GRADE_LABELS[group.grade]} {group.count:,}마리 · "
            f"{money(group.raw)}"
        )
        toggle = button(
            Key(APP, "sale", user.id, rule.toggled(group.grade).encode()),
            "빼기" if group.included else "넣기",
            style=discord.ButtonStyle.secondary if group.included else discord.ButtonStyle.primary,
        )
        items.append(discord.ui.Section(discord.ui.TextDisplay(text), accessory=toggle))
    if not plan.grades:
        items.append(discord.ui.TextDisplay("팔 수 있는 물고기가 없습니다."))
    keep = Rule(rule.mask, rule.max_value, not rule.keep_best)
    if rule.keep_best:
        guard = f"🔒 보호 {plan.protected:,}마리 · 어종마다 제일 긴 1마리는 남겨요"
    else:
        guard = "🔓 보호 꺼짐 · 어종마다 제일 긴 것도 팔아요"
    items.append(
        discord.ui.Section(
            discord.ui.TextDisplay(guard),
            accessory=button(
                Key(APP, "sale", user.id, keep.encode()), "끄기" if rule.keep_best else "켜기"
            ),
        )
    )
    discounted = is_discounted(plan.parts)
    summary = f"### 팔 것 {plan.count:,}마리 · 받는 돈 {money(plan.payout)}"
    if discounted:
        reason = discount_reason(plan.parts, plan.sale.sold_today, plan.sale.tiers, money)
        summary += f"\n-# 정가 {money(plan.raw)} → 받는 돈 {money(plan.payout)} · {reason}"
    elif plan.count:
        summary += f"\n-# 정가 그대로 · 판매 후 잔액 {money(balance + plan.payout)}"
    items.append(discord.ui.TextDisplay(summary))
    sell = button(
        Key(APP, "sold", user.id, f"{rule.encode()}{SEP}{plan.token}"),
        f"{'깎인 값으로 ' if discounted else ''}팔기 {money(plan.payout)}",
        emoji="💰",
        style=discord.ButtonStyle.danger if discounted else discord.ButtonStyle.success,
        disabled=plan.count == 0,
    )
    return screen(
        user,
        "판매",
        tab=None,
        title="💰 판매",
        footer=_merchant(plan, money),
        items=tuple(items),
        actions=(
            row(
                sell,
                button(
                    Key(APP, "rulemodal", user.id, rule.encode()), "기준 직접 정하기", emoji="✏️"
                ),
                button(Key(APP, "storage", user.id, "0"), "보관함", emoji="🧺"),
                info_button(APP, user.id, "sale", "판매가"),
            ),
        ),
        balance=money(balance),
    )


def rule_select(owner: int, rule: Rule, money: Money) -> discord.ui.ActionRow:
    options = [
        discord.SelectOption(label=label, value=str(mask), default=mask == rule.mask)
        for mask, label in PRESETS.items()
    ]
    if rule.mask not in PRESETS:
        options.insert(
            0,
            discord.SelectOption(label=rule.label(money)[:100], value=str(rule.mask), default=True),
        )
    keep = "" if rule.max_value is None else str(rule.max_value)
    return row(
        select(
            Key(APP, "rule", owner, f"{keep}{SEP}{int(rule.keep_best)}"),
            options,
            placeholder="판매 기준",
        )
    )


def _merchant(plan: SalePlan, money: Money) -> str:
    """오늘 정가로 팔 수 있는 남은 한도를 상인이 사 주는 한도처럼 보여 줍니다."""
    status = plan.sale
    full = next((t.up_to for t in status.tiers if t.up_to is not None), None)
    if full is None:
        return reset_text(status)
    left = max(0, full - status.sold_today)
    if left == 0:
        rate = format_bps(status.current_bps)
        return f"🧑‍🌾 오늘 정가 한도를 다 썼어요 · 지금 {rate} · {reset_text(status)}"
    return f"🧑‍🌾 오늘 {money(left)}까지 정가로 사 줘요 · {reset_text(status)}"


class RuleModal(discord.ui.Modal, title="💰 판매 기준"):
    """판매 기준을 직접 정하는 입력창. 고른 기준은 판매 화면 버튼에 담겨 그대로 쓰입니다."""

    def __init__(self, deps: Deps, rule: Rule) -> None:
        super().__init__()
        self.deps = deps
        self.add_item(
            discord.ui.TextDisplay(
                "기준과 상관없이 보호를 켜 두면 어종마다 제일 긴 1마리는 남겨요."
            )
        )
        choices = [(f"{GRADE_LABELS[g]} 미만", (1 << i) - 1) for i, g in enumerate(GRADES) if i]
        choices.append(("전부", 63))
        self.grade = discord.ui.Select(
            options=[
                discord.SelectOption(label=label, value=str(mask), default=mask == rule.mask)
                for label, mask in choices
            ],
            required=True,
        )
        self.add_item(discord.ui.Label(text="이 등급 미만은 팔기", component=self.grade))
        self.price = discord.ui.TextInput(
            placeholder="비우면 가격 상관없이",
            required=False,
            max_length=19,
            default=None if rule.max_value is None else str(rule.max_value),
        )
        self.add_item(
            discord.ui.Label(
                text="한 마리 가격이 이 값 이하만",
                description="등급과 함께 적용돼요",
                component=self.price,
            )
        )
        self.keep = discord.ui.CheckboxGroup(
            options=[
                discord.CheckboxGroupOption(
                    label="어종마다 제일 긴 1마리 남기기", value="keep", default=rule.keep_best
                )
            ],
            required=False,
            min_values=0,
            max_values=1,
        )
        self.add_item(discord.ui.Label(text="보호", component=self.keep))

    async def on_submit(self, interaction: discord.Interaction) -> None:
        text = self.price.value.replace(",", "").strip()
        if text and not text.isdecimal():
            await interaction.response.send_message(INVALID_PRICE_MESSAGE, ephemeral=True)
            return
        mask = int(self.grade.values[0]) if self.grade.values else DEFAULT_MASK
        rule = Rule(mask, int(text) if text else None, "keep" in self.keep.values)
        try:
            view = await sale(self.deps, interaction.user, rule)
        except ApiError as err:
            await interaction.response.send_message(err.message, ephemeral=True)
            return
        await interaction.response.edit_message(view=view)


@Router.route(APP, "storage")
async def on_storage(press: Press) -> None:
    page = int(press.arg) if press.arg.lstrip("-").isdecimal() else 0
    await press.show_from(lambda: storage(press.deps, press.user, page))


@Router.route(APP, "sale")
async def on_sale(press: Press) -> None:
    await press.show_from(lambda: sale(press.deps, press.user, Rule.decode(press.arg)))


@Router.route(APP, "rule")
async def on_rule(press: Press) -> None:
    keep_text, _, best = press.arg.partition(SEP)
    mask = int(press.values[0]) if press.values and press.values[0].isdecimal() else DEFAULT_MASK
    rule = Rule(mask, int(keep_text) if keep_text else None, best == "1")
    await press.show_from(lambda: sale(press.deps, press.user, rule))


@Router.route(APP, "rulemodal")
async def on_rule_modal(press: Press) -> None:
    await press.interaction.response.send_modal(RuleModal(press.deps, Rule.decode(press.arg)))


@Router.route(APP, "sold")
async def on_sold(press: Press) -> None:
    rule_text, _, token = press.arg.rpartition(SEP)
    rule = Rule.decode(rule_text)
    deps, user = press.deps, press.user
    try:
        done = await deps.fishing.sell_by_rule(
            user.id, f"rule-{token}", rule.grades, rule.max_value, rule.keep_best, token
        )
        await deps.currency.refresh(user.id)
    except ApiError as err:
        if err.code == "STALE_SALE":
            await press.show_from(lambda: sale(deps, user, rule))
        await press.error(err.message)
        return
    note = (
        f"🧾 **{done.sold:,}마리 판매 · +{deps.money(done.payout)}** · "
        f"잔액 {deps.money(done.balance)}"
    )
    await press.show_from(lambda: storage(deps, user, 0, note))


@Router.route(APP, "upgrade")
async def on_upgrade(press: Press) -> None:
    deps, user = press.deps, press.user
    try:
        up = await deps.fishing.upgrade_storage(user.id, f"upgrade-{press.arg}")
        await deps.currency.refresh(user.id)
    except ApiError as err:
        await press.error(err.message)
        return
    note = f"⬆️ 보관함을 {up.level}단계로 넓혔어요. (비용 {deps.money(up.cost)})"
    await press.show_from(lambda: storage(deps, user, 0, note))


def _nonce() -> int:
    """화면을 그릴 때마다 다른 멱등키 조각입니다."""
    return time.time_ns() // 1000
