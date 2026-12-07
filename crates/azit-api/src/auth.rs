use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use subtle::ConstantTimeEq;

use azit_core::user::UserId;

use crate::error::ApiError;
use crate::state::AppState;

/// 봇이 대신 행동하는 유저 ID를 담는 헤더
pub const ACT_AS_HEADER: &str = "x-azit-act-as";

/// 인증을 통과한 요청의 행위 유저
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Actor(pub UserId);

impl FromRequestParts<AppState> for Actor {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix(BEARER))
            .ok_or(ApiError::UNAUTHORIZED)?;
        if !bool::from(token.as_bytes().ct_eq(state.service_key.as_bytes())) {
            return Err(ApiError::UNAUTHORIZED);
        }

        let user = parts
            .headers
            .get(ACT_AS_HEADER)
            .and_then(|value| value.to_str().ok())
            .and_then(parse_user_id)
            .ok_or(ApiError::INVALID_ACT_AS)?;
        Ok(Actor(user))
    }
}

/// 문자열로 받은 Discord ID를 유저 ID로 바꿉니다. 양수만 허용합니다.
pub fn parse_user_id(s: &str) -> Option<UserId> {
    s.parse::<i64>().ok().filter(|id| *id > 0).map(UserId)
}

const BEARER: &str = "Bearer ";
