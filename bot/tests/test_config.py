import pytest

from azit_bot.config import Settings


def test_empty_dev_guild_id_means_global_sync(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("DISCORD_TOKEN", "token")
    monkeypatch.setenv("AZIT_API_URL", "http://api:8081")
    monkeypatch.setenv("AZIT_SERVICE_KEY", "k" * 32)
    monkeypatch.setenv("DISCORD_DEV_GUILD_ID", "")

    settings = Settings(_env_file=None)  # type: ignore[call-arg]

    assert settings.discord_dev_guild_id is None
