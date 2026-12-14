from datetime import date, datetime
from typing import Literal

import httpx
from pydantic import BaseModel, ValidationError

REQUEST_TIMEOUT = 10.0
UNAVAILABLE_MESSAGE = "지금은 서버와 통신할 수 없습니다. 잠시 후 다시 시도해 주세요."


class Wallet(BaseModel):
    """잔액"""

    user_id: str
    balance: int


class LedgerItem(BaseModel):
    """거래 내역 한 줄"""

    id: int
    amount: int
    balance_after: int
    reason: Literal[
        "checkin",
        "transfer",
        "game_bet",
        "game_payout",
        "fish_sale",
        "fishing_reward",
        "rod_enhance",
        "fishing_upgrade",
        "bottle_throw",
        "duel_stake",
        "duel_payout",
        "fish_theft",
        "admin_adjust",
    ]
    created_at: datetime


class LedgerPage(BaseModel):
    """최근 거래 내역"""

    entries: list[LedgerItem]
    next_before: int | None


class CheckinResult(BaseModel):
    """출석 결과"""

    date: date
    reward: int
    bonus: bool
    balance: int


class TransferResult(BaseModel):
    """송금 결과"""

    amount: int
    balance: int


class AdjustResult(BaseModel):
    """관리자 쌀 조정 결과"""

    user_id: str
    amount: int
    balance: int


type Side = Literal["heads", "tails"]
type Bet = dict[str, str | int]


class CoinflipResult(BaseModel):
    """동전 뒤집기 결과"""

    choice: Side
    outcome: Side
    won: bool
    bet: int
    net: int
    loss_divisor: int | None
    balance: int


class ItemInfo(BaseModel):
    """카탈로그의 아이템"""

    id: int
    key: str
    name: str
    description: str
    max_stack: int | None
    is_active: bool


class InventoryEntry(BaseModel):
    """가진 아이템 한 종류"""

    item: ItemInfo
    variant: int = 0
    quantity: int


class Inventory(BaseModel):
    """가진 아이템 목록"""

    entries: list[InventoryEntry]


class CurrencyInfo(BaseModel):
    """화폐 이름과 단위"""

    name: str
    unit: str


class CheckinOdds(BaseModel):
    """출석 보상 범위"""

    reward_min: int
    reward_max: int
    reward_step: int
    bonus: int
    bonus_bps: int


class CoinflipOdds(BaseModel):
    """동전 뒤집기 배당"""

    win_bonus_bps: int
    loss_divisor_min: int
    loss_divisor_max: int


class GameOdds(BaseModel):
    """출석·동전 확률 안내"""

    checkin: CheckinOdds
    coinflip: CoinflipOdds


class ApiError(Exception):
    """API가 거부했거나 호출에 실패한 경우. `message`는 사용자에게 그대로 보여 줍니다."""

    def __init__(self, code: str, message: str) -> None:
        super().__init__(f"{code}: {message}")
        self.code = code
        self.message = message


class AzitClient:
    """azit-api internal 라우터 클라이언트"""

    def __init__(
        self,
        base_url: str,
        service_key: str,
        transport: httpx.AsyncBaseTransport | None = None,
    ) -> None:
        self._http = httpx.AsyncClient(
            base_url=base_url,
            headers={"Authorization": f"Bearer {service_key}"},
            timeout=REQUEST_TIMEOUT,
            transport=transport,
        )

    async def aclose(self) -> None:
        await self._http.aclose()

    async def wallet(self, user_id: int) -> Wallet:
        return await self.request(Wallet, "GET", "/v1/me/wallet", user_id)

    async def ledger(
        self, user_id: int, limit: int | None = None, before: int | None = None
    ) -> LedgerPage:
        """`limit`이 없으면 API 운영 설정의 기본 개수만큼 가져옵니다. `before`는 이전 쪽의
        `next_before`입니다."""
        params: dict[str, int] = {}
        if limit is not None:
            params["limit"] = limit
        if before is not None:
            params["before"] = before
        return await self.request(
            LedgerPage, "GET", "/v1/me/ledger", user_id, params=params or None
        )

    async def inventory(self, user_id: int) -> Inventory:
        return await self.request(Inventory, "GET", "/v1/me/inventory", user_id)

    async def currency(self, user_id: int) -> CurrencyInfo:
        return await self.request(CurrencyInfo, "GET", "/v1/settings/currency", user_id)

    async def odds(self, user_id: int) -> GameOdds:
        return await self.request(GameOdds, "GET", "/v1/settings/odds", user_id)

    async def checkin(self, user_id: int, idempotency_key: str) -> CheckinResult:
        return await self.request(
            CheckinResult, "POST", "/v1/me/checkin", user_id, idempotency_key=idempotency_key
        )

    async def transfer(
        self,
        user_id: int,
        idempotency_key: str,
        to_user_id: int,
        amount: int,
        to_is_bot: bool,
    ) -> TransferResult:
        body = {"to_user_id": str(to_user_id), "amount": amount, "to_is_bot": to_is_bot}
        return await self.request(
            TransferResult,
            "POST",
            "/v1/transfers",
            user_id,
            idempotency_key=idempotency_key,
            json=body,
        )

    async def adjust(
        self, admin_id: int, idempotency_key: str, user_id: int, amount: int
    ) -> AdjustResult:
        """`amount`가 양수면 지급, 음수면 회수입니다. 관리자인지는 API가 확인합니다."""
        return await self.request(
            AdjustResult,
            "POST",
            "/v1/admin/wallet/adjust",
            admin_id,
            idempotency_key=idempotency_key,
            json={"user_id": str(user_id), "amount": amount},
        )

    async def coinflip(
        self, user_id: int, idempotency_key: str, choice: Side, bet: Bet
    ) -> CoinflipResult:
        return await self.request(
            CoinflipResult,
            "POST",
            "/v1/games/coinflip",
            user_id,
            idempotency_key=idempotency_key,
            json={"choice": choice, "bet": bet},
        )

    async def request[T: BaseModel](
        self,
        model: type[T],
        method: str,
        path: str,
        user_id: int,
        *,
        idempotency_key: str | None = None,
        params: dict[str, int | str] | None = None,
        json: dict[str, object] | None = None,
    ) -> T:
        """API를 부르고 응답 본문을 `model`로 읽습니다."""
        response = await self._send(method, path, user_id, idempotency_key, params, json)
        try:
            return model.model_validate_json(response.content)
        except ValidationError as err:
            raise ApiError("INVALID_RESPONSE", UNAVAILABLE_MESSAGE) from err

    async def request_no_content(self, method: str, path: str, user_id: int) -> None:
        """응답 본문이 없는 API를 부릅니다."""
        await self._send(method, path, user_id, None, None, None)

    async def _send(
        self,
        method: str,
        path: str,
        user_id: int,
        idempotency_key: str | None,
        params: dict[str, int | str] | None,
        json: dict[str, object] | None,
    ) -> httpx.Response:
        headers = {"X-Azit-Act-As": str(user_id)}
        if idempotency_key is not None:
            headers["Idempotency-Key"] = idempotency_key
        try:
            response = await self._http.request(
                method, path, headers=headers, params=params, json=json
            )
        except httpx.HTTPError as err:
            raise ApiError("UNAVAILABLE", UNAVAILABLE_MESSAGE) from err
        if response.is_success:
            return response
        raise _error_from(response)


def _error_from(response: httpx.Response) -> ApiError:
    try:
        error = response.json()["error"]
        return ApiError(str(error["code"]), str(error["message"]))
    except ValueError, KeyError, TypeError:
        return ApiError(f"HTTP_{response.status_code}", UNAVAILABLE_MESSAGE)
