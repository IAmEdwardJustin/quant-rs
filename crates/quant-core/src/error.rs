use rust_decimal::Decimal;
use thiserror::Error;

use crate::types::OrderId;

/// Unified error type across the quant-rs core engine.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum QuantError {
    #[error("instrument not found: {0}")]
    InstrumentNotFound(String),

    #[error("order not found: {0}")]
    OrderNotFound(OrderId),

    #[error("invalid order: {0}")]
    InvalidOrder(String),

    #[error("insufficient funds: required {required}, available {available}")]
    InsufficientFunds {
        required: Decimal,
        available: Decimal,
    },

    #[error("insufficient available position for {symbol}: required {required}, available {available}")]
    InsufficientPosition {
        symbol: String,
        required: Decimal,
        available: Decimal,
    },

    #[error("invalid lot size for {symbol}: quantity {quantity} is not a positive multiple of lot size {lot_size}")]
    InvalidLotSize {
        symbol: String,
        quantity: Decimal,
        lot_size: Decimal,
    },

    #[error("risk check rejected: {0}")]
    RiskRejected(String),

    #[error("data error: {0}")]
    DataError(String),

    #[error("strategy error ({strategy_id}): {message}")]
    StrategyError {
        strategy_id: String,
        message: String,
    },

    #[error("config error: {0}")]
    ConfigError(String),
}

pub type QuantResult<T> = Result<T, QuantError>;
