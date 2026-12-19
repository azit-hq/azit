use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};

use crate::error::{ErrorBody, ErrorDetail};
use crate::routes::{admin, fishing, fishing_social, game, inventory, platform, wallet};

/// internal API의 OpenAPI 문서
#[derive(OpenApi)]
#[openapi(
    info(title = "Azit internal API", description = "봇이 쓰는 internal API입니다."),
    paths(
        wallet::get_wallet,
        wallet::get_ledger,
        wallet::checkin,
        wallet::transfer,
        admin::adjust,
        admin::list_settings,
        game::coinflip,
        inventory::get_items,
        inventory::get_inventory,
        platform::get_currency,
        platform::get_odds,
        fishing::cast,
        fishing::shown,
        fishing::reel,
        fishing::get_storage,
        fishing::upgrade_storage,
        fishing::sell,
        fishing::plan_sale,
        fishing::enhance_rod,
        fishing::get_aquarium,
        fishing::put_in_aquarium,
        fishing::expand_aquarium,
        fishing::take_from_aquarium,
        fishing::get_spots,
        fishing::unlock_spot,
        fishing::get_dex,
        fishing::get_ranking,
        fishing::get_species,
        fishing::get_today,
        fishing::get_odds,
        fishing_social::get_bottle,
        fishing_social::throw_bottle,
        fishing_social::delete_bottle,
        fishing_social::challenge,
        fishing_social::latest_duel,
        fishing_social::accept,
        fishing_social::decline
    ),
    components(schemas(ErrorBody, ErrorDetail)),
    modifiers(&ServiceKey),
    tags(
        (name = "wallet", description = "지갑"),
        (name = "admin", description = "관리자"),
        (name = "game", description = "게임"),
        (name = "inventory", description = "인벤토리"),
        (name = "fishing", description = "낚시"),
        (name = "platform", description = "운영 설정")
    )
)]
pub struct ApiDoc;

struct ServiceKey;

impl Modify for ServiceKey {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "service_key",
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build()),
        );
    }
}
