from azit_bot.wallet import DISCORD_MAX_INT, Wallet


def test_integer_options_fit_discord_limits() -> None:
    for command in Wallet.__cog_app_commands__:
        for param in command.parameters:
            for bound in (param.min_value, param.max_value):
                if isinstance(bound, int):
                    assert -DISCORD_MAX_INT <= bound <= DISCORD_MAX_INT, (command.name, param.name)
