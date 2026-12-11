use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use azit_core::inventory::{self, InventoryError, ItemId, ItemLedgerEntry, ItemLedgerReason};
use azit_core::user::UserId;

use crate::wallet::ensure_user;

/// 카탈로그에 등록된 아이템
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: ItemId,
    /// 코드에서 아이템을 가리킬 때 쓰는 고정 식별자
    pub key: String,
    pub name: String,
    pub description: String,
    /// 한 유저가 가질 수 있는 최대 수량 (없으면 제한 없음)
    pub max_stack: Option<i64>,
    /// 꺼져 있으면 더 지급하지 않습니다
    pub is_active: bool,
}

/// 카탈로그에 새로 등록할 아이템
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewItem<'a> {
    pub key: &'a str,
    pub name: &'a str,
    pub description: &'a str,
    pub max_stack: Option<i64>,
}

/// 유저가 가진 아이템과 수량
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventorySlot {
    pub item: Item,
    pub quantity: i64,
}

/// 아이템 작업이 실패한 이유
#[derive(Debug)]
pub enum ItemError {
    /// Core 규칙이 거부한 경우
    Rule(InventoryError),
    /// 아이템이 없거나 지급이 중지된 경우
    ItemUnavailable,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for ItemError {
    fn from(err: sqlx::Error) -> Self {
        ItemError::Db(err)
    }
}

/// 아이템을 지급합니다. 호출하는 쪽이 연 트랜잭션 안에서 불러야 합니다.
///
/// # Arguments
/// - `ref_id`: 같은 작업으로 생긴 거래 내역끼리 공유하는 ID
pub async fn grant(
    conn: &mut PgConnection,
    user: UserId,
    item: ItemId,
    quantity: i64,
    reason: ItemLedgerReason,
    ref_id: Uuid,
) -> Result<ItemLedgerEntry, ItemError> {
    // 지급 도중 아이템이 꺼지지 않도록 공유 잠금을 겁니다.
    let row = sqlx::query!(
        "SELECT max_stack, is_active FROM items WHERE id = $1 FOR SHARE",
        item.0
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row.filter(|row| row.is_active) else {
        return Err(ItemError::ItemUnavailable);
    };

    ensure_user(conn, user, false).await?;
    sqlx::query!(
        "INSERT INTO inventories (user_id, item_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        user.0,
        item.0
    )
    .execute(&mut *conn)
    .await?;
    let held = lock_slot(conn, user, item).await?.unwrap_or(0);

    let entry = inventory::grant(user, item, quantity, held, row.max_stack, reason)
        .map_err(ItemError::Rule)?;
    apply_entry(conn, &entry, ref_id).await?;
    Ok(entry)
}

/// 아이템을 차감합니다. 호출하는 쪽이 연 트랜잭션 안에서 불러야 합니다.
///
/// 지급이 중지된 아이템도 차감할 수 있습니다.
///
/// # Arguments
/// - `ref_id`: 같은 작업으로 생긴 거래 내역끼리 공유하는 ID
pub async fn take(
    conn: &mut PgConnection,
    user: UserId,
    item: ItemId,
    quantity: i64,
    reason: ItemLedgerReason,
    ref_id: Uuid,
) -> Result<ItemLedgerEntry, ItemError> {
    let held = lock_slot(conn, user, item).await?.unwrap_or(0);
    let entry = inventory::take(user, item, quantity, held, reason).map_err(ItemError::Rule)?;
    apply_entry(conn, &entry, ref_id).await?;
    Ok(entry)
}

/// 유저가 가진 아이템을 아이템 ID 순으로 조회합니다. 수량이 0인 아이템은 뺍니다.
pub async fn inventory(pool: &PgPool, user: UserId) -> Result<Vec<InventorySlot>, sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT i.id, i.key, i.name, i.description, i.max_stack, i.is_active, v.quantity
         FROM inventories v
         JOIN items i ON i.id = v.item_id
         WHERE v.user_id = $1 AND v.quantity > 0
         ORDER BY i.id",
        user.0
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|row| InventorySlot {
            item: Item {
                id: ItemId(row.id),
                key: row.key,
                name: row.name,
                description: row.description,
                max_stack: row.max_stack,
                is_active: row.is_active,
            },
            quantity: row.quantity,
        })
        .collect())
}

/// 지급 중인 아이템을 아이템 ID 순으로 조회합니다.
pub async fn active_items(pool: &PgPool) -> Result<Vec<Item>, sqlx::Error> {
    sqlx::query_as!(
        ItemRow,
        "SELECT id, key, name, description, max_stack, is_active
         FROM items
         WHERE is_active
         ORDER BY id"
    )
    .fetch_all(pool)
    .await
    .map(|rows| rows.into_iter().map(Item::from).collect())
}

/// 카탈로그에 아이템을 등록합니다.
pub async fn create_item(pool: &PgPool, new: &NewItem<'_>) -> Result<Item, sqlx::Error> {
    sqlx::query_as!(
        ItemRow,
        "INSERT INTO items (key, name, description, max_stack)
         VALUES ($1, $2, $3, $4)
         RETURNING id, key, name, description, max_stack, is_active",
        new.key,
        new.name,
        new.description,
        new.max_stack
    )
    .fetch_one(pool)
    .await
    .map(Item::from)
}

struct ItemRow {
    id: i64,
    key: String,
    name: String,
    description: String,
    max_stack: Option<i64>,
    is_active: bool,
}

impl From<ItemRow> for Item {
    fn from(row: ItemRow) -> Self {
        Item {
            id: ItemId(row.id),
            key: row.key,
            name: row.name,
            description: row.description,
            max_stack: row.max_stack,
            is_active: row.is_active,
        }
    }
}

/// 보유 행을 잠그고 수량을 돌려줍니다. 행이 없으면 None입니다.
async fn lock_slot(
    conn: &mut PgConnection,
    user: UserId,
    item: ItemId,
) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT quantity FROM inventories WHERE user_id = $1 AND item_id = $2 FOR UPDATE",
        user.0,
        item.0
    )
    .fetch_optional(&mut *conn)
    .await
}

async fn apply_entry(
    conn: &mut PgConnection,
    entry: &ItemLedgerEntry,
    ref_id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO item_ledger (user_id, item_id, delta, quantity_after, reason, ref_id)
         VALUES ($1, $2, $3, $4, $5, $6)",
        entry.user_id.0,
        entry.item_id.0,
        entry.delta,
        entry.quantity_after,
        reason_str(entry.reason),
        ref_id
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE inventories SET quantity = $3, updated_at = now()
         WHERE user_id = $1 AND item_id = $2",
        entry.user_id.0,
        entry.item_id.0,
        entry.quantity_after
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

fn reason_str(reason: ItemLedgerReason) -> &'static str {
    match reason {
        ItemLedgerReason::Grant => "grant",
        ItemLedgerReason::Revoke => "revoke",
        ItemLedgerReason::Catch => "catch",
        ItemLedgerReason::Sell => "sell",
        ItemLedgerReason::Starter => "starter",
        ItemLedgerReason::Enhance => "enhance",
        ItemLedgerReason::AquariumIn => "aquarium_in",
        ItemLedgerReason::AquariumOut => "aquarium_out",
    }
}
