import discord

from azit_bot.bot import AzitBot
from azit_bot.config import Settings


def main() -> None:
    settings = Settings()  # type: ignore[call-arg]
    discord.utils.setup_logging()
    AzitBot(settings).run(settings.discord_token.get_secret_value(), log_handler=None)
