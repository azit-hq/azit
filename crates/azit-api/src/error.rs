use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use azit_core::checkin::CheckinError;
use azit_core::coinflip::CoinflipError;
use azit_core::fishing_social::BottleError;
use azit_core::game::{BetError, SettleError};
use azit_core::settings::SettingsError;
use azit_core::wallet::{AdjustError, TransferError};
use azit_db::fishing::FishError;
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
    pub const FORBIDDEN: Self = Self::new(
        StatusCode::FORBIDDEN,
        "FORBIDDEN",
        "관리자만 쓸 수 있는 기능입니다.",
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

impl From<AdjustError> for ApiError {
    fn from(err: AdjustError) -> Self {
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        match err {
            AdjustError::ZeroAmount => {
                Self::new(status, "INVALID_AMOUNT", "금액은 0이 아니어야 합니다.")
            }
            AdjustError::InsufficientFunds => Self::new(
                status,
                "INSUFFICIENT_FUNDS",
                "회수할 금액이 잔액보다 많습니다.",
            ),
            AdjustError::BalanceOverflow => {
                Self::new(status, "BALANCE_OVERFLOW", "잔액이 최대 한도를 넘습니다.")
            }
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
            SettingsError::Missing { key } => {
                tracing::error!(key, "platform setting is missing");
                ApiError::INTERNAL
            }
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

impl From<FishError> for ApiError {
    fn from(err: FishError) -> Self {
        let unprocessable = StatusCode::UNPROCESSABLE_ENTITY;
        let not_found = StatusCode::NOT_FOUND;
        let conflict = StatusCode::CONFLICT;
        match err {
            FishError::SpotNotFound => Self::new(not_found, "SPOT_NOT_FOUND", "없는 낚시터입니다."),
            FishError::SpotLocked => {
                Self::new(unprocessable, "SPOT_LOCKED", "아직 열지 않은 낚시터입니다.")
            }
            FishError::SpotAlreadyUnlocked => {
                Self::new(conflict, "SPOT_ALREADY_UNLOCKED", "이미 연 낚시터입니다.")
            }
            FishError::NoSpecies => Self::new(
                unprocessable,
                "NO_SPECIES",
                "이 낚시터에는 아직 물고기가 없습니다.",
            ),
            FishError::StorageFull => Self::new(
                unprocessable,
                "STORAGE_FULL",
                "보관함이 가득 찼습니다. 물고기를 팔거나 보관함을 늘려 주세요.",
            ),
            FishError::CastNotFound => {
                Self::new(not_found, "CAST_NOT_FOUND", "진행 중인 낚시가 없습니다.")
            }
            FishError::CastFinished => {
                Self::new(conflict, "CAST_FINISHED", "이미 끝난 낚시입니다.")
            }
            FishError::FishNotFound => {
                Self::new(unprocessable, "FISH_NOT_FOUND", "해당 물고기가 없습니다.")
            }
            FishError::StaleSale => Self::new(
                conflict,
                "STALE_SALE",
                "보관함이 바뀌어서 금액을 다시 계산했어요. 확인하고 다시 눌러 주세요.",
            ),
            FishError::AquariumFull => {
                Self::new(unprocessable, "AQUARIUM_FULL", "수족관이 가득 찼습니다.")
            }
            FishError::MaxLevel => Self::new(unprocessable, "MAX_LEVEL", "이미 최고 단계입니다."),
            FishError::InsufficientFunds => {
                Self::new(unprocessable, "INSUFFICIENT_FUNDS", "잔액이 부족합니다.")
            }
            FishError::InvalidMessage(reason) => bottle_error(reason),
            FishError::BottleNotFound => {
                Self::new(not_found, "BOTTLE_NOT_FOUND", "병 편지를 찾을 수 없습니다.")
            }
            FishError::TooManyBottles => Self::new(
                unprocessable,
                "TOO_MANY_BOTTLES",
                "아직 건져지지 않은 병 편지가 너무 많아요. 누군가 건져 가면 다시 띄울 수 있어요.",
            ),
            FishError::DuelNotFound => Self::new(
                not_found,
                "DUEL_NOT_FOUND",
                "처리할 수 있는 대결이 없습니다.",
            ),
            FishError::DuelBusy => Self::new(
                conflict,
                "DUEL_BUSY",
                "나나 상대에게 이미 진행 중인 대결이 있습니다.",
            ),
            FishError::InvalidOpponent => Self::new(
                unprocessable,
                "INVALID_OPPONENT",
                "그 상대와는 대결할 수 없습니다.",
            ),
            FishError::InvalidStake => Self::new(
                unprocessable,
                "INVALID_STAKE",
                "판돈은 0 이상이어야 합니다.",
            ),
            FishError::DuelExpired => {
                Self::new(conflict, "DUEL_EXPIRED", "수락 시간이 지났습니다.")
            }
            FishError::Overflow => Self::new(
                unprocessable,
                "BALANCE_OVERFLOW",
                "금액이 최대 한도를 넘습니다.",
            ),
            FishError::InvalidSettings => {
                tracing::error!("invalid fishing settings or catalog");
                ApiError::INTERNAL
            }
            FishError::Db(db) => db.into(),
        }
    }
}

fn bottle_error(reason: BottleError) -> ApiError {
    let status = StatusCode::UNPROCESSABLE_ENTITY;
    match reason {
        BottleError::Empty => ApiError::new(status, "BOTTLE_EMPTY", "편지 내용을 적어 주세요."),
        BottleError::TooLong => ApiError::new(status, "BOTTLE_TOO_LONG", "편지가 너무 깁니다."),
        BottleError::ContainsMention => ApiError::new(
            status,
            "BOTTLE_HAS_MENTION",
            "편지에 멘션을 넣을 수 없습니다.",
        ),
        BottleError::ContainsLink => {
            ApiError::new(status, "BOTTLE_HAS_LINK", "편지에 링크를 넣을 수 없습니다.")
        }
    }
}
