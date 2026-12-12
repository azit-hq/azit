import logging

import discord
from discord.ext import commands

from azit_bot import coin_app, wallet_app
from azit_bot.api import AzitClient
from azit_bot.config import Settings
from azit_bot.currency import Currency
from azit_bot.fishing import Fishing
from azit_bot.fishing_api import FishingApi
from azit_bot.game import Game
from azit_bot.help import Help
from azit_bot.i18n import KoreanTranslator
from azit_bot.inventory import Inventory
from azit_bot.router import Deps, open_card, register
from azit_bot.ui import ReopenButton, answer_unhandled
from azit_bot.wallet import Wallet

log = logging.getLogger(__name__)


class AzitBot(commands.Bot):
    """Azit Discord 봇"""

    def __init__(self, settings: Settings) -> None:
        super().__init__(
            command_prefix=commands.when_mentioned,
            intents=discord.Intents.default(),
        )
        self.settings = settings
        self.api = AzitClient(settings.azit_api_url, settings.azit_service_key.get_secret_value())
        self.currency = Currency(self.api)

    async def setup_hook(self) -> None:
        await self.tree.set_translator(KoreanTranslator())
        fishing_api = FishingApi(self.api)
        deps = Deps(self.api, fishing_api, self.currency)
        register(self, deps)
        wallet = Wallet(deps)
        await self.add_cog(wallet)
        self.tree.add_command(wallet.send_menu)
        game = Game(deps)
        await self.add_cog(game)
        fishing = Fishing(fishing_api, self.currency)
        await self.add_cog(fishing)

        async def open_wallet(interaction: discord.Interaction, kind: str) -> None:
            await open_card(interaction, lambda: wallet_app.home(deps, interaction.user))

        async def open_coin(interaction: discord.Interaction, kind: str) -> None:
            nonce = str(interaction.id)
            await open_card(
                interaction, lambda: coin_app.board(deps, interaction.user, nonce=nonce)
            )

        ReopenButton.openers.update(
            {"wallet": open_wallet, "coin": open_coin}
            | dict.fromkeys(("home", "spots", "storage", "dex", "aquarium"), fishing.open_screen)
        )
        self.add_dynamic_items(ReopenButton)
        await self.add_cog(Inventory(self.api, fishing))
        await self.add_cog(Help(self.api, fishing))
        if self.settings.discord_dev_guild_id is None:
            synced = await self.tree.sync()
        else:
            guild = discord.Object(id=self.settings.discord_dev_guild_id)
            self.tree.copy_global_to(guild=guild)
            synced = await self.tree.sync(guild=guild)
        log.info("synced %d application commands", len(synced))

    async def close(self) -> None:
        await self.api.aclose()
        await super().close()

    async def on_interaction(self, interaction: discord.Interaction) -> None:
        await answer_unhandled(interaction)
