use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Logical simulation timestamp in Unix epoch milliseconds (UTC).
/// Strategies may only observe time via `StrategyContext::current_time()`.
pub type Timestamp = i64;

/// Unique monotonic order identifier assigned by the broker.
pub type OrderId = u64;

/// Unique monotonic fill identifier assigned by the broker.
pub type FillId = u64;

/// Convert a millisecond Unix timestamp to a UTC `DateTime<Utc>`.
pub fn timestamp_to_datetime(ts: Timestamp) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp_millis(ts)
}

/// Extract the UTC calendar date (`YYYY-MM-DD`) from a millisecond Unix timestamp.
pub fn timestamp_to_date(ts: Timestamp) -> Option<NaiveDate> {
    timestamp_to_datetime(ts).map(|dt| dt.date_naive())
}

/// Asset-class specific contract specifications.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AssetClass {
    /// Equities & ETFs (e.g., China A-shares with `t_plus_n = 1`, `lot_size = 100`).
    Stock {
        /// Settlement cycle in trading days (0 for T+0, 1 for T+1).
        t_plus_n: u8,
        /// Minimum tradable board lot size (e.g., 100 shares).
        lot_size: Decimal,
    },
    /// Commodity & index futures.
    Future {
        /// Contract multiplier (value per 1 index/price point).
        multiplier: Decimal,
        /// Initial/maintenance margin ratio (e.g., 0.12 for 12%).
        margin_rate: Decimal,
        /// Contract expiration timestamp (Unix epoch milliseconds).
        expire_ts: Timestamp,
    },
}

/// Tradable instrument metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instrument {
    pub symbol: String,
    pub name: String,
    pub exchange: String,
    pub asset_class: AssetClass,
    /// Minimum price tick increment.
    pub price_tick: Decimal,
    /// Optional daily price limit percentage (e.g., `0.10` for +/-10%).
    pub price_limit_pct: Option<Decimal>,
}

impl Instrument {
    pub fn is_stock(&self) -> bool {
        matches!(self.asset_class, AssetClass::Stock { .. })
    }

    pub fn is_future(&self) -> bool {
        matches!(self.asset_class, AssetClass::Future { .. })
    }

    /// Returns contract multiplier (`1` for stocks, `multiplier` for futures).
    pub fn multiplier(&self) -> Decimal {
        match self.asset_class {
            AssetClass::Stock { .. } => Decimal::ONE,
            AssetClass::Future { multiplier, .. } => multiplier,
        }
    }

    /// Returns margin rate (`1` for fully-funded stocks, `margin_rate` for futures).
    pub fn margin_rate(&self) -> Decimal {
        match self.asset_class {
            AssetClass::Stock { .. } => Decimal::ONE,
            AssetClass::Future { margin_rate, .. } => margin_rate,
        }
    }
}

/// OHLCV candlestick bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bar {
    pub symbol: String,
    pub timestamp: Timestamp,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
    pub volume: Decimal,
    pub turnover: Decimal,
    /// Futures daily settlement price (used for mark-to-market at DayClose).
    pub settle_price: Option<Decimal>,
    /// Futures open interest.
    pub open_interest: Option<Decimal>,
    /// Upper price limit for the session (涨停价).
    pub limit_up: Option<Decimal>,
    /// Lower price limit for the session (跌停价).
    pub limit_down: Option<Decimal>,
}

/// Level-1 market tick snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tick {
    pub symbol: String,
    pub timestamp: Timestamp,
    pub last_price: Decimal,
    pub volume: Decimal,
    pub bid_price: Decimal,
    pub bid_volume: Decimal,
    pub ask_price: Decimal,
    pub ask_volume: Decimal,
}

/// Trade direction / position side.
/// For positions: `Side::Buy` denotes Long, `Side::Sell` denotes Short.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Buy,
    Sell,
}

impl Side {
    pub fn opposite(self) -> Self {
        match self {
            Side::Buy => Side::Sell,
            Side::Sell => Side::Buy,
        }
    }
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Side::Buy => write!(f, "BUY"),
            Side::Sell => write!(f, "SELL"),
        }
    }
}

/// Position offset flag (especially important for China futures markets).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Offset {
    /// Default for spot/stock orders (Buy opens/adds long, Sell closes long).
    #[default]
    None,
    /// Open new position (long if Buy, short if Sell).
    Open,
    /// Close existing opposite position (FIFO / yesterday first).
    Close,
    /// Close intraday (today's) position (平今).
    CloseToday,
    /// Close historical (yesterday's) position (平昨).
    CloseYesterday,
}

impl Offset {
    pub fn is_close(self) -> bool {
        matches!(
            self,
            Offset::Close | Offset::CloseToday | Offset::CloseYesterday
        )
    }
}

/// Order execution type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderType {
    Market,
    Limit,
}

/// Order lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderStatus {
    Pending,
    PartiallyFilled,
    Filled,
    Cancelled,
    Rejected,
}

impl OrderStatus {
    pub fn is_active(self) -> bool {
        matches!(self, OrderStatus::Pending | OrderStatus::PartiallyFilled)
    }
}

/// Strategy-submitted order request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderRequest {
    pub strategy_id: String,
    pub symbol: String,
    pub side: Side,
    pub offset: Offset,
    pub order_type: OrderType,
    /// Required for `OrderType::Limit`; ignored for `OrderType::Market`.
    pub price: Option<Decimal>,
    pub quantity: Decimal,
    pub client_order_id: Option<String>,
}

/// Tracked order inside the broker / matching engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub order_id: OrderId,
    pub strategy_id: String,
    pub symbol: String,
    pub side: Side,
    pub offset: Offset,
    pub order_type: OrderType,
    pub price: Option<Decimal>,
    pub quantity: Decimal,
    pub filled_quantity: Decimal,
    pub avg_fill_price: Decimal,
    pub status: OrderStatus,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// Timestamp of the bar/event during which the order was submitted.
    /// MatchingEngine strictly refuses to match on `bar.timestamp <= submit_bar_ts`
    /// to prevent lookahead bias (T bar order matches earliest on T+1 bar).
    pub submit_bar_ts: Timestamp,
    pub reject_reason: Option<String>,
    pub client_order_id: Option<String>,
}

impl Order {
    pub fn remaining_quantity(&self) -> Decimal {
        (self.quantity - self.filled_quantity).max(Decimal::ZERO)
    }
}

/// Execution fill record generated by the matching engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fill {
    pub fill_id: FillId,
    pub order_id: OrderId,
    pub strategy_id: String,
    pub symbol: String,
    pub side: Side,
    pub offset: Offset,
    pub price: Decimal,
    pub quantity: Decimal,
    pub commission: Decimal,
    pub stamp_duty: Decimal,
    pub slippage: Decimal,
    /// Realized PnL attributable to this fill (non-zero on closing trades).
    pub realized_pnl: Decimal,
    pub timestamp: Timestamp,
}

/// Composite key isolating positions by `(strategy_id, symbol, side)`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PositionKey {
    pub strategy_id: String,
    pub symbol: String,
    pub side: Side,
}

impl PositionKey {
    pub fn new(
        strategy_id: impl Into<String>,
        symbol: impl Into<String>,
        side: Side,
    ) -> Self {
        Self {
            strategy_id: strategy_id.into(),
            symbol: symbol.into(),
            side,
        }
    }
}

/// Dual-track position supporting both Stock T+1 and Futures long/short margin accounting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub strategy_id: String,
    pub symbol: String,
    /// `Side::Buy` = Long position, `Side::Sell` = Short position.
    pub side: Side,
    /// Total held quantity (shares or contracts).
    pub quantity: Decimal,
    /// Quantity currently available to sell/close (respects T+1 freeze and pending close orders).
    pub available_quantity: Decimal,
    /// Quantity frozen by T+1 settlement or pending close orders.
    pub frozen_quantity: Decimal,
    /// Quantity opened in the current trading session (平今 / T+1 tracking).
    pub today_quantity: Decimal,
    /// Quantity carried over from prior trading sessions (平昨).
    pub yesterday_quantity: Decimal,
    /// Volume-weighted average entry cost (or prior settle price after futures MTM).
    pub avg_cost: Decimal,
    /// Latest marked price used to compute `market_value` and `unrealized_pnl`.
    pub last_price: Decimal,
    /// Notional market value (`quantity * last_price * multiplier`).
    pub market_value: Decimal,
    /// Margin currently locked (0 for stocks; `notional * margin_rate` for futures).
    pub margin_used: Decimal,
    /// Floating mark-to-market PnL.
    pub unrealized_pnl: Decimal,
    /// Cumulative realized PnL for this position slot.
    pub realized_pnl: Decimal,
}

impl Position {
    pub fn empty(strategy_id: impl Into<String>, symbol: impl Into<String>, side: Side) -> Self {
        Self {
            strategy_id: strategy_id.into(),
            symbol: symbol.into(),
            side,
            quantity: Decimal::ZERO,
            available_quantity: Decimal::ZERO,
            frozen_quantity: Decimal::ZERO,
            today_quantity: Decimal::ZERO,
            yesterday_quantity: Decimal::ZERO,
            avg_cost: Decimal::ZERO,
            last_price: Decimal::ZERO,
            market_value: Decimal::ZERO,
            margin_used: Decimal::ZERO,
            unrealized_pnl: Decimal::ZERO,
            realized_pnl: Decimal::ZERO,
        }
    }
}

/// Account-level financial snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub initial_capital: Decimal,
    /// Total cash balance (excluding locked futures margin and stock market value).
    pub cash: Decimal,
    /// Cash available for opening new positions.
    pub available_cash: Decimal,
    /// Cash temporarily frozen by active pending buy/open orders.
    pub frozen_cash: Decimal,
    /// Total margin currently locked across all open futures positions.
    pub margin_used: Decimal,
    /// Total net liquidation value (equity).
    pub total_equity: Decimal,
    /// Cumulative realized PnL (gross of fees or net as defined by broker accounting).
    pub realized_pnl: Decimal,
    /// Current total floating unrealized PnL across all open positions.
    pub unrealized_pnl: Decimal,
    /// Cumulative commissions paid.
    pub total_commission: Decimal,
    /// Cumulative stamp duty paid.
    pub total_stamp_duty: Decimal,
}

impl Account {
    pub fn new(initial_capital: Decimal) -> Self {
        Self {
            initial_capital,
            cash: initial_capital,
            available_cash: initial_capital,
            frozen_cash: Decimal::ZERO,
            margin_used: Decimal::ZERO,
            total_equity: initial_capital,
            realized_pnl: Decimal::ZERO,
            unrealized_pnl: Decimal::ZERO,
            total_commission: Decimal::ZERO,
            total_stamp_duty: Decimal::ZERO,
        }
    }
}
