use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use azit_db::inventory::{self, Item};

use crate::auth::Actor;
use crate::error::{ApiError, ErrorBody};
use crate::routes::wallet::ActAsHeader;
use crate::state::AppState;

/// 카탈로그의 아이템
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ItemInfo {
    pub id: i64,
    /// 코드에서 아이템을 가리킬 때 쓰는 고정 식별자
    pub key: String,
    pub name: String,
    pub description: String,
    /// 한 유저가 가질 수 있는 최대 수량 (없으면 제한 없음)
    pub max_stack: Option<i64>,
    /// 꺼져 있으면 더 지급하지 않습니다
    pub is_active: bool,
}

/// 카탈로그 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ItemsResponse {
    pub items: Vec<ItemInfo>,
}

/// 가진 아이템 한 종류
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct InventoryEntry {
    pub item: ItemInfo,
    /// 같은 아이템을 나눠 쌓는 값 (예: 물고기 길이, 낚싯대 강화 단계)
    pub variant: i64,
    pub quantity: i64,
}

/// 인벤토리 응답
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct InventoryResponse {
    /// 아이템 ID·variant 순, 수량이 0인 아이템은 빠집니다
    pub entries: Vec<InventoryEntry>,
}

/// 지급 중인 아이템 목록을 조회합니다.
#[utoipa::path(
    get,
    path = "/v1/items",
    tag = "inventory",
    params(ActAsHeader),
    responses(
        (status = 200, description = "성공", body = ItemsResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_items(
    State(state): State<AppState>,
    Actor(_): Actor,
) -> Result<Json<ItemsResponse>, ApiError> {
    let items = inventory::active_items(&state.pool).await?;
    Ok(Json(ItemsResponse {
        items: items.into_iter().map(item_info).collect(),
    }))
}

/// 내가 가진 아이템을 조회합니다.
#[utoipa::path(
    get,
    path = "/v1/me/inventory",
    tag = "inventory",
    params(ActAsHeader),
    responses(
        (status = 200, description = "성공", body = InventoryResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_inventory(
    State(state): State<AppState>,
    Actor(user): Actor,
) -> Result<Json<InventoryResponse>, ApiError> {
    let slots = inventory::inventory(&state.pool, user).await?;
    Ok(Json(InventoryResponse {
        entries: slots
            .into_iter()
            .map(|slot| InventoryEntry {
                item: item_info(slot.item),
                variant: slot.variant,
                quantity: slot.quantity,
            })
            .collect(),
    }))
}

fn item_info(item: Item) -> ItemInfo {
    ItemInfo {
        id: item.id.0,
        key: item.key,
        name: item.name,
        description: item.description,
        max_stack: item.max_stack,
        is_active: item.is_active,
    }
}
