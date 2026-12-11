import logging
import time
from collections.abc import Callable

from azit_bot.api import ApiError, AzitClient

DEFAULT_NAME = "쌀"
DEFAULT_UNIT = "톨"
# 운영 설정을 바꾸면 늦어도 이 시간 뒤에는 봇 문구에 반영됩니다.
REFRESH_INTERVAL = 60.0

log = logging.getLogger(__name__)


class Currency:
    """API 운영 설정에서 받아 오는 화폐 이름과 단위"""

    def __init__(
        self,
        api: AzitClient,
        *,
        refresh_interval: float = REFRESH_INTERVAL,
        clock: Callable[[], float] = time.monotonic,
    ) -> None:
        self.api = api
        self.name = DEFAULT_NAME
        self.unit = DEFAULT_UNIT
        self._refresh_interval = refresh_interval
        self._clock = clock
        self._fetched_at: float | None = None

    async def refresh(self, user_id: int) -> None:
        """오래된 값이면 새로 받아 옵니다. 실패하면 이전 값을 그대로 씁니다."""
        now = self._clock()
        if self._fetched_at is not None and now - self._fetched_at < self._refresh_interval:
            return
        try:
            info = await self.api.currency(user_id)
        except ApiError as err:
            log.warning("failed to refresh currency settings: %s", err.code)
            return
        self.name = info.name
        self.unit = info.unit
        self._fetched_at = now

    def format(self, amount: int) -> str:
        """금액을 화폐 단위와 함께 표시합니다. (예: 1,234톨)"""
        return f"{amount:,}{self.unit}"
