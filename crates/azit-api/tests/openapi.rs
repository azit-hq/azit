use utoipa::OpenApi;

use azit_api::openapi::ApiDoc;

const SPEC_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../openapi/azit.json");

/// `AZIT_UPDATE_OPENAPI=1 cargo test -p azit-api --test openapi`로 스펙 파일을 갱신합니다.
#[test]
fn openapi_spec_is_up_to_date() {
    let generated = ApiDoc::openapi().to_pretty_json().unwrap() + "\n";
    if std::env::var_os("AZIT_UPDATE_OPENAPI").is_some() {
        std::fs::write(SPEC_PATH, &generated).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(SPEC_PATH).unwrap_or_default();
    assert!(
        committed == generated,
        "openapi/azit.json is out of date; rerun with AZIT_UPDATE_OPENAPI=1"
    );
}
