use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};

use crate::error::{ErrorBody, ErrorDetail};
use crate::routes::{game, inventory, wallet};

/// internal API의 OpenAPI 문서
#[derive(OpenApi)]
#[openapi(
    info(title = "Azit internal API", description = "봇이 쓰는 internal API입니다."),
    paths(
        wallet::get_wallet,
        wallet::get_ledger,
        wallet::checkin,
        wallet::transfer,
        game::coinflip,
        inventory::get_items,
        inventory::get_inventory
    ),
    components(schemas(ErrorBody, ErrorDetail)),
    modifiers(&ServiceKey),
    tags(
        (name = "wallet", description = "지갑"),
        (name = "game", description = "게임"),
        (name = "inventory", description = "인벤토리")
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
