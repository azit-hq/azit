use sqlx::PgPool;
use uuid::Uuid;

use azit_core::inventory::{InventoryError, ItemId, ItemLedgerReason};
use azit_core::user::UserId;
use azit_db::inventory::{self, Item, ItemError, NewItem};

const ALICE: UserId = UserId(1);
const BOB: UserId = UserId(2);

const GRANT: ItemLedgerReason = ItemLedgerReason::Grant;
const REVOKE: ItemLedgerReason = ItemLedgerReason::Revoke;

async fn create(pool: &PgPool, key: &str, max_stack: Option<i64>) -> Item {
    let new = NewItem {
        key,
        name: key,
        description: "",
        max_stack,
    };
    inventory::create_item(pool, &new).await.unwrap()
}

/// 마이그레이션이 넣은 아이템을 꺼서 테스트가 만든 아이템만 보이게 합니다.
async fn hide_seeded_items(pool: &PgPool) {
    sqlx::query("UPDATE items SET is_active = FALSE")
        .execute(pool)
        .await
        .unwrap();
}

async fn grant(pool: &PgPool, user: UserId, item: ItemId, quantity: i64) -> Result<i64, ItemError> {
    let mut tx = pool.begin().await?;
    let entry = inventory::grant(&mut tx, user, item, quantity, GRANT, Uuid::new_v4()).await?;
    tx.commit().await?;
    Ok(entry.quantity_after)
}

async fn take(pool: &PgPool, user: UserId, item: ItemId, quantity: i64) -> Result<i64, ItemError> {
    let mut tx = pool.begin().await?;
    let entry = inventory::take(&mut tx, user, item, quantity, REVOKE, Uuid::new_v4()).await?;
    tx.commit().await?;
    Ok(entry.quantity_after)
}

fn rule(result: Result<i64, ItemError>) -> InventoryError {
    match result {
        Err(ItemError::Rule(err)) => err,
        other => panic!("expected rule error, got {other:?}"),
    }
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

async fn assert_invariants(pool: &PgPool) {
    let mismatched = count(
        pool,
        "SELECT count(*) FROM inventories v
         WHERE v.quantity <> (
             SELECT coalesce(sum(delta), 0) FROM item_ledger l
             WHERE l.user_id = v.user_id AND l.item_id = v.item_id AND l.variant = v.variant
         )",
    )
    .await;
    assert_eq!(
        mismatched, 0,
        "inventory quantity differs from item ledger sum"
    );

    let negative = count(pool, "SELECT count(*) FROM inventories WHERE quantity < 0").await;
    assert_eq!(negative, 0);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn grant_and_take_update_inventory(pool: PgPool) {
    let rod = create(&pool, "test_rod", None).await;

    assert_eq!(grant(&pool, ALICE, rod.id, 3).await.unwrap(), 3);
    assert_eq!(grant(&pool, ALICE, rod.id, 2).await.unwrap(), 5);
    assert_eq!(take(&pool, ALICE, rod.id, 4).await.unwrap(), 1);

    let slots = inventory::inventory(&pool, ALICE).await.unwrap();
    assert_eq!(slots.len(), 1);
    assert_eq!(slots[0].item, rod);
    assert_eq!(slots[0].quantity, 1);
    assert!(inventory::inventory(&pool, BOB).await.unwrap().is_empty());
    assert_eq!(count(&pool, "SELECT count(*) FROM item_ledger").await, 3);
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn grant_creates_user_and_wallet(pool: PgPool) {
    let rod = create(&pool, "test_rod", None).await;
    grant(&pool, ALICE, rod.id, 1).await.unwrap();
    assert_eq!(
        count(&pool, "SELECT count(*) FROM users WHERE id = 1").await,
        1
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM wallets WHERE user_id = 1").await,
        1
    );
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn grant_rejects_unknown_or_inactive_item(pool: PgPool) {
    let rod = create(&pool, "test_rod", None).await;
    sqlx::query("UPDATE items SET is_active = FALSE WHERE id = $1")
        .bind(rod.id.0)
        .execute(&pool)
        .await
        .unwrap();

    for item in [rod.id, ItemId(rod.id.0 + 100)] {
        assert!(matches!(
            grant(&pool, ALICE, item, 1).await,
            Err(ItemError::ItemUnavailable)
        ));
    }
    assert_eq!(count(&pool, "SELECT count(*) FROM item_ledger").await, 0);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn grant_respects_max_stack(pool: PgPool) {
    let rod = create(&pool, "test_rod", Some(1)).await;
    grant(&pool, ALICE, rod.id, 1).await.unwrap();
    assert_eq!(
        rule(grant(&pool, ALICE, rod.id, 1).await),
        InventoryError::StackLimitExceeded
    );
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn take_rejects_more_than_held(pool: PgPool) {
    let rod = create(&pool, "test_rod", None).await;
    assert_eq!(
        rule(take(&pool, ALICE, rod.id, 1).await),
        InventoryError::InsufficientQuantity
    );

    grant(&pool, ALICE, rod.id, 2).await.unwrap();
    assert_eq!(
        rule(take(&pool, ALICE, rod.id, 3).await),
        InventoryError::InsufficientQuantity
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM item_ledger").await, 1);
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn inactive_item_can_still_be_taken_and_listed(pool: PgPool) {
    hide_seeded_items(&pool).await;
    let rod = create(&pool, "test_rod", None).await;
    grant(&pool, ALICE, rod.id, 2).await.unwrap();
    sqlx::query("UPDATE items SET is_active = FALSE WHERE id = $1")
        .bind(rod.id.0)
        .execute(&pool)
        .await
        .unwrap();

    assert!(inventory::active_items(&pool).await.unwrap().is_empty());
    let slots = inventory::inventory(&pool, ALICE).await.unwrap();
    assert!(!slots[0].item.is_active);
    assert_eq!(take(&pool, ALICE, rod.id, 1).await.unwrap(), 1);
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn used_up_items_are_hidden(pool: PgPool) {
    let rod = create(&pool, "test_rod", None).await;
    let bait = create(&pool, "bait", None).await;
    grant(&pool, ALICE, rod.id, 1).await.unwrap();
    grant(&pool, ALICE, bait.id, 1).await.unwrap();
    take(&pool, ALICE, rod.id, 1).await.unwrap();

    let slots = inventory::inventory(&pool, ALICE).await.unwrap();
    assert_eq!(slots.len(), 1);
    assert_eq!(slots[0].item.id, bait.id);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn active_items_are_listed_in_id_order(pool: PgPool) {
    hide_seeded_items(&pool).await;
    let rod = create(&pool, "test_rod", Some(1)).await;
    let bait = create(&pool, "bait", None).await;
    assert_eq!(
        inventory::active_items(&pool).await.unwrap(),
        vec![rod, bait]
    );
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn concurrent_takes_never_go_negative(pool: PgPool) {
    let bait = create(&pool, "bait", None).await;
    grant(&pool, ALICE, bait.id, 5).await.unwrap();

    let tasks: Vec<_> = (0..10)
        .map(|_| {
            let pool = pool.clone();
            tokio::spawn(async move { take(&pool, ALICE, bait.id, 1).await })
        })
        .collect();
    let mut succeeded = 0;
    for task in tasks {
        match task.await.unwrap() {
            Ok(_) => succeeded += 1,
            Err(ItemError::Rule(InventoryError::InsufficientQuantity)) => {}
            Err(other) => panic!("unexpected error: {other:?}"),
        }
    }

    assert_eq!(succeeded, 5);
    assert!(inventory::inventory(&pool, ALICE).await.unwrap().is_empty());
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn concurrent_grants_respect_max_stack(pool: PgPool) {
    let rod = create(&pool, "test_rod", Some(1)).await;

    let tasks: Vec<_> = (0..10)
        .map(|_| {
            let pool = pool.clone();
            tokio::spawn(async move { grant(&pool, ALICE, rod.id, 1).await })
        })
        .collect();
    let mut succeeded = 0;
    for task in tasks {
        if task.await.unwrap().is_ok() {
            succeeded += 1;
        }
    }

    assert_eq!(succeeded, 1);
    assert_invariants(&pool).await;
}

async fn grant_v(
    pool: &PgPool,
    user: UserId,
    item: ItemId,
    variant: i64,
    quantity: i64,
) -> Result<i64, ItemError> {
    let mut tx = pool.begin().await?;
    let entry = inventory::grant_variant(
        &mut tx,
        user,
        item,
        variant,
        quantity,
        GRANT,
        Uuid::new_v4(),
    )
    .await?;
    tx.commit().await?;
    Ok(entry.quantity_after)
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn variants_stack_separately(pool: PgPool) {
    let fish = create(&pool, "carp", None).await;
    assert_eq!(grant_v(&pool, ALICE, fish.id, 305, 1).await.unwrap(), 1);
    assert_eq!(grant_v(&pool, ALICE, fish.id, 305, 1).await.unwrap(), 2);
    assert_eq!(grant_v(&pool, ALICE, fish.id, 412, 1).await.unwrap(), 1);

    let mut tx = pool.begin().await.unwrap();
    let entry = inventory::take_variant(&mut tx, ALICE, fish.id, 305, 2, REVOKE, Uuid::new_v4())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(entry.quantity_after, 0);

    let slots = inventory::inventory(&pool, ALICE).await.unwrap();
    assert_eq!(slots.len(), 1);
    assert_eq!((slots[0].variant, slots[0].quantity), (412, 1));
    assert_invariants(&pool).await;
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn max_stack_counts_all_variants(pool: PgPool) {
    let rod = create(&pool, "test_rod", Some(1)).await;
    grant_v(&pool, ALICE, rod.id, 0, 1).await.unwrap();
    assert_eq!(
        rule(grant_v(&pool, ALICE, rod.id, 3, 1).await),
        InventoryError::StackLimitExceeded
    );
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn concurrent_variant_grants_respect_max_stack(pool: PgPool) {
    let rod = create(&pool, "test_rod", Some(1)).await;
    let handles: Vec<_> = (0..8)
        .map(|variant| {
            let pool = pool.clone();
            tokio::spawn(async move { grant_v(&pool, ALICE, rod.id, variant, 1).await })
        })
        .collect();
    let mut granted = 0;
    for handle in handles {
        if handle.await.unwrap().is_ok() {
            granted += 1;
        }
    }
    assert_eq!(granted, 1);
    assert_invariants(&pool).await;
}
