from pydantic import Field, SecretStr
from pydantic_settings import BaseSettings, SettingsConfigDict

MIN_SERVICE_KEY_LEN = 32


class Settings(BaseSettings):
    """시작할 때 환경변수에서 읽는 설정"""

    model_config = SettingsConfigDict(
        env_file=".env", env_ignore_empty=True, extra="ignore", hide_input_in_errors=True
    )

    discord_token: SecretStr
    azit_api_url: str = Field(pattern=r"^https?://")
    azit_service_key: SecretStr = Field(min_length=MIN_SERVICE_KEY_LEN)
    discord_dev_guild_id: int | None = None
    currency_name: str = "쌀"
    currency_unit: str = "톨"
