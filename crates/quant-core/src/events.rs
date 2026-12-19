use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::types::{Bar, Tick, Timestamp};

/// Stock corporate action event (cash dividends, bonus shares, stock splits).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorporateAction {
    pub symbol: String,
    pub timestamp: Timestamp,
    /// Cash dividend per share (e.g., `0.50` per share).
    pub cash_dividend_per_share: Decimal,
    /// Bonus share ratio per share (e.g., `0.10` means +0.1 share per held share / 10送1).
    pub stock_dividend_ratio: Decimal,
    /// Split ratio multiplier (e.g., `2.0` for 2-for-1 split; `1.0` means no split).
    pub split_ratio: Decimal,
}

/// Futures main-contract rollover event (移仓换月).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FuturesRollover {
    pub old_symbol: String,
    pub new_symbol: String,
    pub timestamp: Timestamp,
    pub old_close_price: Decimal,
    pub new_open_price: Decimal,
}

/// End-of-day settlement event triggering stock T+1 unfreeze and futures mark-to-market.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayClose {
    /// Trading date string (e.g., `"2025-01-02"`).
    pub trading_date: String,
    pub timestamp: Timestamp,
    /// Symbol -> daily settlement price (used for futures daily mark-to-market).
    pub settle_prices: BTreeMap<String, Decimal>,
}

/// Unified event stream consumed by the event-driven backtest engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event_type", rename_all = "snake_case")]
pub enum MarketEvent {
    Bar(Bar),
    Tick(Tick),
    CorporateAction(CorporateAction),
    FuturesRollover(FuturesRollover),
    DayClose(DayClose),
}

impl MarketEvent {
    /// Returns the logical timestamp of this event.
    pub fn timestamp(&self) -> Timestamp {
        match self {
            MarketEvent::Bar(b) => b.timestamp,
            MarketEvent::Tick(t) => t.timestamp,
            MarketEvent::CorporateAction(ca) => ca.timestamp,
            MarketEvent::FuturesRollover(fr) => fr.timestamp,
            MarketEvent::DayClose(dc) => dc.timestamp,
        }
    }

    /// Deterministic tie-breaker priority when multiple events share the exact same timestamp.
    /// Lower value executes first:
    /// 0: CorporateAction (pre-market ex-dividend adjustment)
    /// 1: FuturesRollover
    /// 2: Bar
    /// 3: Tick
    /// 4: DayClose (end-of-day settlement runs last)
    pub fn priority(&self) -> u8 {
        match self {
            MarketEvent::CorporateAction(_) => 0,
            MarketEvent::FuturesRollover(_) => 1,
            MarketEvent::Bar(_) => 2,
            MarketEvent::Tick(_) => 3,
            MarketEvent::DayClose(_) => 4,
        }
    }
}
