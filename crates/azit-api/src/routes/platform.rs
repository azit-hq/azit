use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::Actor;
use crate::error::{ApiError, ErrorBody};
use crate::routes::wallet::ActAsHeader;
use crate::settings;
use crate::state::AppState;

/// 화폐 표시 설정
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CurrencyResponse {
    #[schema(example = "쌀")]
    pub name: String,
    /// 금액 뒤에 붙는 단위
    #[schema(example = "톨")]
    pub unit: String,
}

/// 화폐 이름과 단위를 조회합니다. 운영 설정에서 바꿀 수 있습니다.
#[utoipa::path(
    get,
    path = "/v1/settings/currency",
    tag = "platform",
    params(ActAsHeader),
    responses(
        (status = 200, description = "성공", body = CurrencyResponse),
        (status = "4XX", description = "요청 오류", body = ErrorBody),
    ),
    security(("service_key" = []))
)]
pub async fn get_currency(
    State(state): State<AppState>,
    Actor(_): Actor,
) -> Result<Json<CurrencyResponse>, ApiError> {
    let mut conn = state.pool.acquire().await?;
    let currency = settings::currency(&mut conn).await?;
    Ok(Json(CurrencyResponse {
        name: currency.name,
        unit: currency.unit,
    }))
}
