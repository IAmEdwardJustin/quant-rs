use crate::error::QuantResult;
use crate::events::{CorporateAction, DayClose, FuturesRollover, MarketEvent};
use crate::types::{
    Account, Bar, Fill, Instrument, Order, OrderId, OrderRequest, Position, Side, Tick, Timestamp,
};

/// Streaming market data source.
/// Must be `Send` to support parallel backtesting with `rayon`.
pub trait DataFeed: Send {
    /// Pull the next chronologically ordered `MarketEvent`.
    fn next_event(&mut self) -> Option<MarketEvent>;

    /// Peek at the timestamp of the next event without consuming it.
    fn peek_timestamp(&self) -> Option<Timestamp>;

    /// List all instruments covered by this feed.
    fn instruments(&self) -> &[Instrument];
}

/// Execution context exposed to strategies during callbacks.
/// Enforces logical-time isolation: strategies must only read time via `current_time()`.
pub trait StrategyContext: Send {
    /// Current logical simulation timestamp (Unix epoch ms).
    fn current_time(&self) -> Timestamp;

    /// Submit a new order request (will be routed through latency queue & broker risk checks).
    fn submit_order(&mut self, req: OrderRequest) -> QuantResult<OrderId>;

    /// Request cancellation of an active order.
    fn cancel_order(&mut self, order_id: OrderId) -> QuantResult<()>;

    /// Query a strategy-isolated position by `(strategy_id, symbol, side)`.
    fn get_position(&self, strategy_id: &str, symbol: &str, side: Side) -> Option<&Position>;

    /// Inspect current account equity, cash, and margin snapshot.
    fn get_account(&self) -> &Account;

    /// Look up instrument specification by symbol.
    fn get_instrument(&self, symbol: &str) -> Option<&Instrument>;

    /// Look up the most recent observed bar for a symbol (never future bars).
    fn latest_bar(&self, symbol: &str) -> Option<&Bar>;
}

/// Quantitative trading strategy interface (implemented by both Rust and PyO3 Python strategies).
pub trait Strategy: Send {
    /// Unique identifier for this strategy instance (used for position/order isolation).
    fn id(&self) -> &str;

    /// Called once before the event loop begins.
    fn on_init(&mut self, _ctx: &mut dyn StrategyContext) -> QuantResult<()> {
        Ok(())
    }

    /// Called on each incoming candlestick bar.
    fn on_bar(&mut self, bar: &Bar, ctx: &mut dyn StrategyContext) -> QuantResult<()>;

    /// Called on each incoming level-1 tick.
    fn on_tick(&mut self, _tick: &Tick, _ctx: &mut dyn StrategyContext) -> QuantResult<()> {
        Ok(())
    }

    /// Called whenever an order submitted by this strategy changes state.
    fn on_order(&mut self, _order: &Order, _ctx: &mut dyn StrategyContext) -> QuantResult<()> {
        Ok(())
    }

    /// Called whenever an order submitted by this strategy receives a fill.
    fn on_fill(&mut self, _fill: &Fill, _ctx: &mut dyn StrategyContext) -> QuantResult<()> {
        Ok(())
    }

    /// Called at end-of-day after settlement and T+1 unfreezing.
    fn on_day_close(
        &mut self,
        _day_close: &DayClose,
        _ctx: &mut dyn StrategyContext,
    ) -> QuantResult<()> {
        Ok(())
    }
}

/// Simulated broker combining risk checks, dual-track portfolio accounting, and matching engine.
pub trait Broker: Send {
    /// Register an instrument specification before trading.
    fn register_instrument(&mut self, instrument: Instrument);

    /// Retrieve a registered instrument specification.
    fn get_instrument(&self, symbol: &str) -> Option<&Instrument>;

    /// Validate and accept (or reject) a new order request at logical timestamp `now`.
    fn submit_order(&mut self, req: OrderRequest, now: Timestamp) -> QuantResult<Order>;

    /// Cancel an active pending or partially-filled order.
    fn cancel_order(&mut self, order_id: OrderId, now: Timestamp) -> QuantResult<Order>;

    /// Advance bar-level matching and mark-to-market valuation; returns newly generated fills.
    fn on_bar(&mut self, bar: &Bar) -> QuantResult<Vec<Fill>>;

    /// Advance tick-level matching and valuation; returns newly generated fills.
    fn on_tick(&mut self, tick: &Tick) -> QuantResult<Vec<Fill>>;

    /// Apply corporate action (dividends / bonus shares / splits) to stock holdings.
    fn on_corporate_action(&mut self, action: &CorporateAction) -> QuantResult<()>;

    /// Execute futures contract rollover across open positions.
    fn on_futures_rollover(&mut self, rollover: &FuturesRollover) -> QuantResult<Vec<Fill>>;

    /// Execute end-of-day settlement (stock T+1 unfreeze + futures MTM by `settle_price`).
    fn on_day_close(&mut self, day_close: &DayClose) -> QuantResult<()>;

    /// Current account snapshot.
    fn account(&self) -> &Account;

    /// All currently held positions.
    fn positions(&self) -> Vec<&Position>;

    /// Query a specific position slot.
    fn get_position(&self, strategy_id: &str, symbol: &str, side: Side) -> Option<&Position>;

    /// All historical and active orders.
    fn orders(&self) -> &[Order];

    /// All execution fills.
    fn fills(&self) -> &[Fill];
}
