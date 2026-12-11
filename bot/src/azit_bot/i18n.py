import discord
from discord import app_commands

KOREAN: dict[str, str] = {
    "ping": "핑",
    "Check that the bot is alive": "봇이 살아 있는지 확인합니다",
    "wallet": "잔액",
    "Show your balance": "내 잔액을 확인합니다",
    "checkin": "출석",
    "Check in for today's reward": "오늘 출석하고 보상을 받습니다",
    "transfer": "송금",
    "Send money to another member": "다른 멤버에게 송금합니다",
    "user": "받는사람",
    "Member to receive the money": "송금을 받을 멤버",
    "amount": "금액",
    "Amount to send": "보낼 금액",
    "ledger": "내역",
    "Show your recent transactions": "최근 거래 내역을 확인합니다",
    "count": "개수",
    "Number of entries to show": "보여 줄 개수",
    "coinflip": "동전",
    "Bet on a coin flip": "돈을 걸고 동전을 던집니다",
    "side": "면",
    "Side to bet on": "걸 면",
    "heads": "앞",
    "tails": "뒤",
    "bet": "금액",
    "Amount, percent (30%) or all-in": "금액, 백분율(30%) 또는 올인",
    "inventory": "인벤토리",
    "Show your items": "내가 가진 아이템을 확인합니다",
}


class KoreanTranslator(app_commands.Translator):
    """명령어 이름·설명을 한국어로 번역합니다."""

    async def translate(
        self,
        string: app_commands.locale_str,
        locale: discord.Locale,
        context: app_commands.TranslationContextTypes,
    ) -> str | None:
        if locale is not discord.Locale.korean:
            return None
        return KOREAN.get(string.message)
