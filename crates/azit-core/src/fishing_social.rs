use crate::ledger::{LedgerEntry, LedgerReason};
use crate::user::UserId;

/// 병 속 편지 규칙
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BottleRules {
    /// 병을 던지는 비용
    pub cost: i64,
    /// 편지 최대 길이 (글자 수)
    pub max_chars: usize,
    /// 낚시 한 판이 물고기 대신 병을 낚을 확률 (bps)
    pub catch_bps: u32,
    /// 낚은 병에 쌀이 들어 있을 확률 (bps)
    pub gift_bps: u32,
    pub gift_amount: i64,
    /// 아직 아무도 건지지 않은 채로 띄워 둘 수 있는 병 수
    pub max_pending: i64,
    /// 공개 미리보기의 최대 줄 수
    pub preview_lines: usize,
    /// 공개 미리보기의 최대 글자 수
    pub preview_chars: usize,
}

/// 낚시 대결 규칙
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DuelRules {
    /// 한 사람이 던지는 판 수
    pub casts: u32,
    /// 신청을 수락할 수 있는 시간
    pub accept_seconds: i64,
    /// 수락한 뒤 대결이 끝나는 시간
    pub duration_seconds: i64,
}

impl DuelRules {
    pub fn is_valid(&self) -> bool {
        self.casts >= 1 && self.accept_seconds > 0 && self.duration_seconds > 0
    }
}

/// 대결 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DuelOutcome {
    Winner(UserId),
    Draw,
}

/// 대결 한쪽의 점수와 잔액
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DuelSide {
    pub user_id: UserId,
    /// 잡은 물고기 가치 합계
    pub score: i64,
    pub balance: i64,
}

/// 대결 정산 결과
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuelSettlement {
    pub outcome: DuelOutcome,
    /// 판돈을 돌려주거나 지급하는 항목
    pub entries: Vec<LedgerEntry>,
}

/// 편지가 거부된 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottleError {
    Empty,
    TooLong,
    /// 멘션(`@everyone`, `<@...>` 등)이 들어 있는 경우
    ContainsMention,
    ContainsLink,
}

/// 채널에 공개하는 편지 앞부분
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BottlePreview {
    pub text: String,
    /// 전문이 더 남아 있는지
    pub truncated: bool,
}

/// 대결이 거부된 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuelError {
    InvalidRules,
    /// 판돈이 음수인 경우
    InvalidStake,
    InsufficientFunds,
    /// 정산 후 잔액이 최대 한도를 넘어가는 경우
    BalanceOverflow,
}

/// 편지 내용을 검사하고 앞뒤 공백을 뺀 내용을 돌려줍니다.
pub fn validate_message(text: &str, max_chars: usize) -> Result<String, BottleError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(BottleError::Empty);
    }
    if text.chars().count() > max_chars {
        return Err(BottleError::TooLong);
    }
    let lower = text.to_lowercase();
    if lower.contains("@everyone") || lower.contains("@here") || lower.contains("<@") {
        return Err(BottleError::ContainsMention);
    }
    if LINK_MARKERS.iter().any(|marker| lower.contains(marker)) {
        return Err(BottleError::ContainsLink);
    }
    Ok(text.to_owned())
}

/// 편지 앞부분을 줄 수와 글자 수 안에서 잘라 돌려줍니다.
pub fn preview_message(text: &str, max_lines: usize, max_chars: usize) -> BottlePreview {
    let mut kept: String = text.lines().take(max_lines).collect::<Vec<_>>().join("\n");
    if kept.chars().count() > max_chars {
        kept = kept.chars().take(max_chars).collect();
    }
    let kept = kept.trim_end().to_owned();
    BottlePreview {
        truncated: kept.chars().count() < text.trim_end().chars().count(),
        text: kept,
    }
}

/// 판돈을 미리 떼어 보관하는 항목을 만듭니다. 판돈이 0이면 항목이 없습니다.
pub fn stake(user_id: UserId, amount: i64, balance: i64) -> Result<Option<LedgerEntry>, DuelError> {
    if amount < 0 {
        return Err(DuelError::InvalidStake);
    }
    if amount == 0 {
        return Ok(None);
    }
    if balance < amount {
        return Err(DuelError::InsufficientFunds);
    }
    Ok(Some(LedgerEntry {
        user_id,
        amount: -amount,
        balance_after: balance - amount,
        reason: LedgerReason::DuelStake,
    }))
}

/// 점수로 승부를 가리고 보관한 판돈을 나눕니다. 이긴 쪽이 양쪽 판돈을 받고, 비기면 돌려줍니다.
pub fn settle(a: DuelSide, b: DuelSide, stake: i64) -> Result<DuelSettlement, DuelError> {
    if stake < 0 {
        return Err(DuelError::InvalidStake);
    }
    let outcome = match a.score.cmp(&b.score) {
        std::cmp::Ordering::Greater => DuelOutcome::Winner(a.user_id),
        std::cmp::Ordering::Less => DuelOutcome::Winner(b.user_id),
        std::cmp::Ordering::Equal => DuelOutcome::Draw,
    };
    if stake == 0 {
        return Ok(DuelSettlement {
            outcome,
            entries: Vec::new(),
        });
    }
    let payouts = match outcome {
        DuelOutcome::Draw => vec![(a, stake), (b, stake)],
        DuelOutcome::Winner(winner) => {
            let side = if winner == a.user_id { a } else { b };
            let pot = stake.checked_mul(2).ok_or(DuelError::BalanceOverflow)?;
            vec![(side, pot)]
        }
    };
    let entries = payouts
        .into_iter()
        .map(|(side, amount)| {
            Ok(LedgerEntry {
                user_id: side.user_id,
                amount,
                balance_after: side
                    .balance
                    .checked_add(amount)
                    .ok_or(DuelError::BalanceOverflow)?,
                reason: LedgerReason::DuelPayout,
            })
        })
        .collect::<Result<Vec<_>, DuelError>>()?;
    Ok(DuelSettlement { outcome, entries })
}

const LINK_MARKERS: [&str; 4] = ["http://", "https://", "discord.gg/", "www."];

#[cfg(test)]
mod tests {
    use super::*;

    const ALICE: UserId = UserId(1);
    const BOB: UserId = UserId(2);

    fn side(user_id: UserId, score: i64) -> DuelSide {
        DuelSide {
            user_id,
            score,
            balance: 100,
        }
    }

    #[test]
    fn message_is_trimmed() {
        assert_eq!(validate_message("  안녕  ", 300), Ok("안녕".to_owned()));
    }

    #[test]
    fn rejects_bad_messages() {
        assert_eq!(validate_message("   ", 300), Err(BottleError::Empty));
        assert_eq!(
            validate_message(&"가".repeat(301), 300),
            Err(BottleError::TooLong)
        );
        assert!(validate_message(&"가".repeat(300), 300).is_ok());
        for text in ["@everyone 안녕", "hi @HERE", "<@123> 안녕"] {
            assert_eq!(
                validate_message(text, 300),
                Err(BottleError::ContainsMention)
            );
        }
        for text in ["https://example.com", "discord.gg/abc", "WWW.example.com"] {
            assert_eq!(validate_message(text, 300), Err(BottleError::ContainsLink));
        }
    }

    #[test]
    fn stake_deducts_amount() {
        let entry = stake(ALICE, 30, 100).unwrap().unwrap();
        assert_eq!(entry.amount, -30);
        assert_eq!(entry.balance_after, 70);
        assert_eq!(entry.reason, LedgerReason::DuelStake);
        assert_eq!(stake(ALICE, 0, 0), Ok(None));
        assert_eq!(stake(ALICE, -1, 100), Err(DuelError::InvalidStake));
        assert_eq!(stake(ALICE, 101, 100), Err(DuelError::InsufficientFunds));
    }

    #[test]
    fn winner_takes_both_stakes() {
        let result = settle(side(ALICE, 10), side(BOB, 30), 50).unwrap();
        assert_eq!(result.outcome, DuelOutcome::Winner(BOB));
        assert_eq!(result.entries.len(), 1);
        assert_eq!(result.entries[0].user_id, BOB);
        assert_eq!(result.entries[0].amount, 100);
        assert_eq!(result.entries[0].reason, LedgerReason::DuelPayout);
    }

    #[test]
    fn draw_refunds_both() {
        let result = settle(side(ALICE, 7), side(BOB, 7), 50).unwrap();
        assert_eq!(result.outcome, DuelOutcome::Draw);
        assert_eq!(result.entries.len(), 2);
        assert!(result.entries.iter().all(|e| e.amount == 50));
    }

    #[test]
    fn free_duel_has_no_entries() {
        let result = settle(side(ALICE, 1), side(BOB, 0), 0).unwrap();
        assert_eq!(result.outcome, DuelOutcome::Winner(ALICE));
        assert!(result.entries.is_empty());
    }

    #[test]
    fn stakes_and_payouts_balance() {
        let pot = 40;
        let staked: i64 = [stake(ALICE, pot, 100), stake(BOB, pot, 100)]
            .into_iter()
            .map(|e| e.unwrap().unwrap().amount)
            .sum();
        for (a, b) in [(1, 2), (2, 1), (3, 3)] {
            let paid: i64 = settle(side(ALICE, a), side(BOB, b), pot)
                .unwrap()
                .entries
                .iter()
                .map(|e| e.amount)
                .sum();
            assert_eq!(staked + paid, 0);
        }
    }

    #[test]
    fn preview_keeps_short_message_whole() {
        let preview = preview_message("안녕하세요\n반가워요", 5, 300);
        assert_eq!(preview.text, "안녕하세요\n반가워요");
        assert!(!preview.truncated);
    }

    #[test]
    fn preview_cuts_extra_lines() {
        let preview = preview_message("가\n나\n다\n라", 3, 300);
        assert_eq!(preview.text, "가\n나\n다");
        assert!(preview.truncated);
    }

    #[test]
    fn preview_cuts_long_text_by_chars() {
        let preview = preview_message(&"가".repeat(400), 5, 300);
        assert_eq!(preview.text.chars().count(), 300);
        assert!(preview.truncated);
        assert!(!preview_message(&"가".repeat(300), 5, 300).truncated);
    }
}
