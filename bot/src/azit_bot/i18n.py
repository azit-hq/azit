import discord
from discord import app_commands

KOREAN: dict[str, str] = {
    "ping": "핑",
    "Check that the bot is alive": "봇이 살아 있는지 확인합니다",
    "wallet": "지갑",
    "Show your balance": "지갑을 엽니다 (잔액·출석·송금·거래 내역)",
    "checkin": "출석",
    "Check in for today's reward": "오늘 출석하고 보상을 받습니다",
    "transfer": "송금",
    "Send money to another member": "다른 멤버에게 송금합니다",
    "Send money": "송금하기",
    "user": "받는사람",
    "Member to receive the money": "송금을 받을 멤버",
    "amount": "금액",
    "Amount to send": "보낼 금액",
    "ledger": "거래내역",
    "Show your recent transactions": "최근 거래 내역을 확인합니다",
    "coinflip": "동전",
    "Bet on a coin flip": "돈을 걸고 동전을 던집니다",
    "side": "면",
    "Side to bet on": "걸 면",
    "heads": "앞",
    "tails": "뒤",
    "bet": "금액",
    "Amount, percent (30%) or all-in": "금액, 백분율(30%) 또는 올인",
    "help": "도움말",
    "Show how to use the bot": "봇 사용법과 확률 정보를 봅니다",
    "fishing": "낚시",
    "Go fishing": "낚시를 합니다",
    "start": "시작",
    "Cast your line": "낚시 카드를 열고 바로 던집니다",
    "home": "홈",
    "Open the fishing hub": "낚시 허브를 엽니다 (보관함·도감·순위·병 편지·낚싯대)",
    "spot": "낚시터",
    "Fishing spot": "낚시할 곳",
    "fish": "물고기",
    "storage": "보관함",
    "Show your storage box and sell fish": "보관함을 열고 물고기를 팝니다",
    "letter": "편지",
    "aquarium": "수족관",
    "dex": "도감",
    "Show your fish dex": "물고기 도감을 확인합니다",
    "ranking": "랭킹",
    "Show the longest catches of a fish": "어종별 최대 길이 랭킹을 확인합니다",
    "Fish species": "어종",
    "Show your aquarium": "수족관을 확인합니다",
    "delete_letter": "편지삭제",
    "Delete a message in a bottle": "병 편지를 지웁니다 (관리자)",
    "Letter number": "편지 번호",
    "duel": "대결",
    "Fishing duel": "낚시 대결 신청",
    "Challenge someone to a fishing duel": "낚시 대결을 신청합니다",
    "opponent": "상대",
    "Member to challenge": "대결할 멤버",
    "stake": "판돈",
    "Stake for each player": "각자 거는 판돈",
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
