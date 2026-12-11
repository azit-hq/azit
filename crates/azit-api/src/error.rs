use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use azit_core::checkin::CheckinError;
use azit_core::coinflip::CoinflipError;
use azit_core::game::{BetError, SettleError};
use azit_core::settings::SettingsError;
use azit_core::wallet::TransferError;
use azit_db::wallet::WalletError;

/// 클라이언트에 돌려주는 오류
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: &'static str,
}

/// 오류 응답 본문
#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

/// 오류 코드와 사용자에게 보여 줄 메시지
#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorDetail {
    #[schema(example = "INSUFFICIENT_FUNDS")]
    pub code: String,
    #[schema(example = "잔액이 부족합니다.")]
    pub message: String,
}

impl ApiError {
    pub const UNAUTHORIZED: Self = Self::new(
        StatusCode::UNAUTHORIZED,
        "UNAUTHORIZED",
        "인증에 실패했습니다.",
    );
    pub const INVALID_ACT_AS: Self = Self::new(
        StatusCode::BAD_REQUEST,
        "INVALID_ACT_AS",
        "X-Azit-Act-As 헤더가 없거나 잘못되었습니다.",
    );
    pub const INVALID_REQUEST: Self = Self::new(
        StatusCode::BAD_REQUEST,
        "INVALID_REQUEST",
        "요청 형식이 잘못되었습니다.",
    );
    pub const IDEMPOTENCY_KEY_REQUIRED: Self = Self::new(
        StatusCode::BAD_REQUEST,
        "IDEMPOTENCY_KEY_REQUIRED",
        "Idempotency-Key 헤더가 없거나 잘못되었습니다.",
    );
    pub const IDEMPOTENCY_KEY_REUSED: Self = Self::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "IDEMPOTENCY_KEY_REUSED",
        "같은 Idempotency-Key로 다른 요청을 보냈습니다.",
    );
    pub const INTERNAL: Self = Self::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "INTERNAL",
        "서버 오류가 발생했습니다.",
    );

    pub const fn new(status: StatusCode, code: &'static str, message: &'static str) -> Self {
        Self {
            status,
            code,
            message,
        }
    }

    /// 응답 본문을 JSON 값으로 만듭니다.
    pub fn body(&self) -> Value {
        json!({ "error": { "code": self.code, "message": self.message } })
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body())).into_response()
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        tracing::error!(error = %err, "database error");
        ApiError::INTERNAL
    }
}

impl From<TransferError> for ApiError {
    fn from(err: TransferError) -> Self {
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        match err {
            TransferError::SelfTransfer => {
                Self::new(status, "SELF_TRANSFER", "자기 자신에게는 보낼 수 없습니다.")
            }
            TransferError::RecipientCannotReceive => Self::new(
                status,
                "RECIPIENT_CANNOT_RECEIVE",
                "송금을 받을 수 없는 계정입니다.",
            ),
            TransferError::InvalidAmount => {
                Self::new(status, "INVALID_AMOUNT", "금액은 1 이상이어야 합니다.")
            }
            TransferError::BelowMinimum => Self::new(
                status,
                "TRANSFER_TOO_SMALL",
                "송금액이 최소 금액보다 적습니다.",
            ),
            TransferError::AboveMaximum => Self::new(
                status,
                "TRANSFER_TOO_LARGE",
                "송금액이 최대 금액보다 많습니다.",
            ),
            TransferError::InsufficientFunds => {
                Self::new(status, "INSUFFICIENT_FUNDS", "잔액이 부족합니다.")
            }
            TransferError::InvalidLimits => {
                tracing::error!("invalid transfer limits");
                ApiError::INTERNAL
            }
            TransferError::BalanceOverflow => Self::new(
                status,
                "BALANCE_OVERFLOW",
                "받는 쪽 잔액이 최대 한도를 넘습니다.",
            ),
        }
    }
}

impl From<CheckinError> for ApiError {
    fn from(err: CheckinError) -> Self {
        match err {
            CheckinError::AlreadyCheckedIn => Self::new(
                StatusCode::CONFLICT,
                "ALREADY_CHECKED_IN",
                "오늘은 이미 출석했습니다.",
            ),
            CheckinError::InvalidReward => {
                tracing::error!("invalid checkin reward configuration");
                ApiError::INTERNAL
            }
            CheckinError::InvalidRewardRules => {
                tracing::error!("invalid checkin reward rules");
                ApiError::INTERNAL
            }
            CheckinError::BalanceOverflow => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "BALANCE_OVERFLOW",
                "잔액이 최대 한도를 넘습니다.",
            ),
        }
    }
}

impl From<SettingsError> for ApiError {
    fn from(err: SettingsError) -> Self {
        match err {
            SettingsError::Invalid { key } => {
                tracing::error!(key, "invalid platform setting value");
                ApiError::INTERNAL
            }
        }
    }
}

impl From<CoinflipError> for ApiError {
    fn from(err: CoinflipError) -> Self {
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        match err {
            CoinflipError::Bet(BetError::InvalidPercent) => Self::new(
                status,
                "INVALID_PERCENT",
                "백분율은 1에서 100 사이여야 합니다.",
            ),
            CoinflipError::Bet(BetError::BelowMinimum) => {
                Self::new(status, "BET_TOO_SMALL", "배팅액이 최소 금액보다 적습니다.")
            }
            CoinflipError::Bet(BetError::AboveMaximum) => {
                Self::new(status, "BET_TOO_LARGE", "배팅액이 최대 금액보다 많습니다.")
            }
            CoinflipError::Bet(BetError::InsufficientFunds) => {
                Self::new(status, "INSUFFICIENT_FUNDS", "잔액이 부족합니다.")
            }
            CoinflipError::Settle(SettleError::BalanceOverflow) | CoinflipError::PayoutOverflow => {
                Self::new(status, "BALANCE_OVERFLOW", "잔액이 최대 한도를 넘습니다.")
            }
            CoinflipError::InvalidRules | CoinflipError::Settle(SettleError::NegativePayout) => {
                tracing::error!(?err, "invalid coinflip rules");
                ApiError::INTERNAL
            }
        }
    }
}

impl<E: Into<ApiError>> From<WalletError<E>> for ApiError {
    fn from(err: WalletError<E>) -> Self {
        match err {
            WalletError::Rule(rule) => rule.into(),
            WalletError::Db(db) => db.into(),
        }
    }
}
