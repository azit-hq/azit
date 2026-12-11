use crate::user::UserId;

/// 아이템 ID
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemId(pub i64);

/// 아이템 수량이 바뀐 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemLedgerReason {
    /// 운영자 지급
    Grant,
    /// 운영자 회수
    Revoke,
    /// 낚시로 잡음
    Catch,
    /// 팔아서 없어짐
    Sell,
    /// 첫 낚시 때 받은 기본 장비
    Starter,
    /// 강화로 단계가 바뀜
    Enhance,
    /// 수족관에 넣음
    AquariumIn,
    /// 수족관에서 꺼냄
    AquariumOut,
}

/// 아이템 거래 내역 한 줄
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemLedgerEntry {
    pub user_id: UserId,
    pub item_id: ItemId,
    /// 늘어난 수량 (줄어들면 음수)
    pub delta: i64,
    pub quantity_after: i64,
    pub reason: ItemLedgerReason,
}

/// 아이템 지급·차감이 거부된 이유
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InventoryError {
    /// 수량이 잘못된 경우 (0 이하)
    InvalidQuantity,
    /// 보유 수량이 부족한 경우
    InsufficientQuantity,
    /// 지급 후 수량이 아이템의 최대 보유 수량을 넘어가는 경우
    StackLimitExceeded,
    /// 지급 후 수량이 i64 범위를 넘어가는 경우
    QuantityOverflow,
}

/// 아이템을 지급합니다.
///
/// # Arguments
/// - `held`: 지금 보유한 수량
/// - `max_stack`: 아이템의 최대 보유 수량 (없으면 제한 없음)
pub fn grant(
    user_id: UserId,
    item_id: ItemId,
    quantity: i64,
    held: i64,
    max_stack: Option<i64>,
    reason: ItemLedgerReason,
) -> Result<ItemLedgerEntry, InventoryError> {
    if quantity <= 0 {
        return Err(InventoryError::InvalidQuantity);
    }
    let quantity_after = held
        .checked_add(quantity)
        .ok_or(InventoryError::QuantityOverflow)?;
    if max_stack.is_some_and(|max| quantity_after > max) {
        return Err(InventoryError::StackLimitExceeded);
    }

    Ok(ItemLedgerEntry {
        user_id,
        item_id,
        delta: quantity,
        quantity_after,
        reason,
    })
}

/// 아이템을 차감합니다.
///
/// # Arguments
/// - `held`: 지금 보유한 수량
pub fn take(
    user_id: UserId,
    item_id: ItemId,
    quantity: i64,
    held: i64,
    reason: ItemLedgerReason,
) -> Result<ItemLedgerEntry, InventoryError> {
    if quantity <= 0 {
        return Err(InventoryError::InvalidQuantity);
    }
    if held < quantity {
        return Err(InventoryError::InsufficientQuantity);
    }

    Ok(ItemLedgerEntry {
        user_id,
        item_id,
        delta: -quantity,
        quantity_after: held - quantity,
        reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: UserId = UserId(1);
    const ITEM: ItemId = ItemId(7);
    const GRANT: ItemLedgerReason = ItemLedgerReason::Grant;
    const REVOKE: ItemLedgerReason = ItemLedgerReason::Revoke;

    #[test]
    fn grant_adds_quantity() {
        let entry = grant(USER, ITEM, 3, 2, None, GRANT).unwrap();
        assert_eq!(entry.user_id, USER);
        assert_eq!(entry.item_id, ITEM);
        assert_eq!(entry.delta, 3);
        assert_eq!(entry.quantity_after, 5);
        assert_eq!(entry.reason, GRANT);
    }

    #[test]
    fn grant_rejects_non_positive_quantity() {
        assert_eq!(
            grant(USER, ITEM, 0, 0, None, GRANT),
            Err(InventoryError::InvalidQuantity)
        );
        assert_eq!(
            grant(USER, ITEM, -1, 5, None, GRANT),
            Err(InventoryError::InvalidQuantity)
        );
    }

    #[test]
    fn grant_rejects_overflow() {
        assert_eq!(
            grant(USER, ITEM, 1, i64::MAX, None, GRANT),
            Err(InventoryError::QuantityOverflow)
        );
    }

    #[test]
    fn grant_allows_filling_up_to_max_stack() {
        assert_eq!(
            grant(USER, ITEM, 1, 0, Some(1), GRANT)
                .unwrap()
                .quantity_after,
            1
        );
    }

    #[test]
    fn grant_rejects_exceeding_max_stack() {
        assert_eq!(
            grant(USER, ITEM, 1, 1, Some(1), GRANT),
            Err(InventoryError::StackLimitExceeded)
        );
        assert_eq!(
            grant(USER, ITEM, 3, 0, Some(2), GRANT),
            Err(InventoryError::StackLimitExceeded)
        );
    }

    #[test]
    fn take_subtracts_quantity() {
        let entry = take(USER, ITEM, 2, 5, REVOKE).unwrap();
        assert_eq!(entry.delta, -2);
        assert_eq!(entry.quantity_after, 3);
        assert_eq!(entry.reason, REVOKE);
    }

    #[test]
    fn take_allows_using_up_everything() {
        assert_eq!(take(USER, ITEM, 5, 5, REVOKE).unwrap().quantity_after, 0);
    }

    #[test]
    fn take_rejects_insufficient_quantity() {
        assert_eq!(
            take(USER, ITEM, 6, 5, REVOKE),
            Err(InventoryError::InsufficientQuantity)
        );
    }

    #[test]
    fn take_rejects_non_positive_quantity() {
        assert_eq!(
            take(USER, ITEM, 0, 5, REVOKE),
            Err(InventoryError::InvalidQuantity)
        );
    }

    #[test]
    fn entry_matches_held_plus_delta() {
        for entry in [
            grant(USER, ITEM, 4, 10, None, GRANT).unwrap(),
            take(USER, ITEM, 4, 10, REVOKE).unwrap(),
        ] {
            assert_eq!(entry.quantity_after, 10 + entry.delta);
        }
    }
}
