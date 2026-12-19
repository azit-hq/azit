pub mod auth;
pub mod config;
pub mod defaults;
pub mod error;
pub mod idempotency;
pub mod openapi;
mod rng;
pub mod routes;
mod settings;
pub mod state;

use axum::Router;
use axum::routing::{get, post};

use crate::routes::{admin, fishing, fishing_social, game, health, inventory, platform, wallet};
use crate::state::AppState;

/// 봇이 쓰는 internal 라우터를 만듭니다.
pub fn internal_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health::health))
        .route("/ready", get(health::ready))
        .route("/v1/me/wallet", get(wallet::get_wallet))
        .route("/v1/me/ledger", get(wallet::get_ledger))
        .route("/v1/me/checkin", post(wallet::checkin))
        .route("/v1/transfers", post(wallet::transfer))
        .route("/v1/admin/settings", get(admin::list_settings))
        .route("/v1/admin/wallet/adjust", post(admin::adjust))
        .route("/v1/games/coinflip", post(game::coinflip))
        .route("/v1/items", get(inventory::get_items))
        .route("/v1/me/inventory", get(inventory::get_inventory))
        .route("/v1/settings/currency", get(platform::get_currency))
        .route("/v1/settings/odds", get(platform::get_odds))
        .route("/v1/fishing/casts", post(fishing::cast))
        .route("/v1/fishing/casts/{cast_id}/shown", post(fishing::shown))
        .route("/v1/fishing/casts/{cast_id}/reel", post(fishing::reel))
        .route("/v1/fishing/storage", get(fishing::get_storage))
        .route(
            "/v1/fishing/storage/upgrade",
            post(fishing::upgrade_storage),
        )
        .route("/v1/fishing/sell", post(fishing::sell))
        .route("/v1/fishing/sell/plan", post(fishing::plan_sale))
        .route("/v1/fishing/rod/enhance", post(fishing::enhance_rod))
        .route(
            "/v1/fishing/aquarium",
            get(fishing::get_aquarium).post(fishing::put_in_aquarium),
        )
        .route(
            "/v1/fishing/aquarium/expand",
            post(fishing::expand_aquarium),
        )
        .route(
            "/v1/fishing/aquarium/{id}/take",
            post(fishing::take_from_aquarium),
        )
        .route("/v1/fishing/spots", get(fishing::get_spots))
        .route("/v1/fishing/spots/{key}/unlock", post(fishing::unlock_spot))
        .route("/v1/fishing/dex", get(fishing::get_dex))
        .route(
            "/v1/fishing/species/{species_id}/ranking",
            get(fishing::get_ranking),
        )
        .route(
            "/v1/fishing/species/{species_id}",
            get(fishing::get_species),
        )
        .route("/v1/fishing/today", get(fishing::get_today))
        .route("/v1/fishing/odds", get(fishing::get_odds))
        .route("/v1/fishing/bottles", post(fishing_social::throw_bottle))
        .route(
            "/v1/fishing/bottles/{id}",
            get(fishing_social::get_bottle).delete(fishing_social::delete_bottle),
        )
        .route("/v1/fishing/duels", post(fishing_social::challenge))
        .route("/v1/fishing/duels/latest", get(fishing_social::latest_duel))
        .route(
            "/v1/fishing/duels/{duel_id}/accept",
            post(fishing_social::accept),
        )
        .route(
            "/v1/fishing/duels/{duel_id}/decline",
            post(fishing_social::decline),
        )
        .with_state(state)
}
