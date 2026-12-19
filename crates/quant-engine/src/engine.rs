use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap, HashMap};
use std::fs;
use std::path::Path;

use quant_analytics::{
    calculate_metrics_with_benchmark, calculate_monthly_returns, calculate_strategy_attributions,
    calculate_strategy_correlation, BacktestReport, EquityPoint,
};
use quant_broker::{BrokerConfig, SimulatedBroker};
use quant_core::{
    timestamp_to_date, Account, Bar, Broker, DataFeed, Instrument, MarketEvent, OrderId,
    OrderRequest, Position, QuantError, QuantResult, Side, Strategy, StrategyContext, Timestamp,
};
use quant_data::{load_merged_feed_range, parse_flexible_timestamp};
use rayon::prelude::*;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::registry::StrategyRegistry;
use crate::sizing::{PortfolioAllocator, PortfolioSizingMode};

/// Strategy instance entry inside `BacktestConfig` / `config.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrategyConfigEntry {
    pub id: String,
    #[serde(default = "default_kind_rust")]
    pub kind: String,
    pub name: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub params: serde_json::Value,
}

fn default_kind_rust() -> String {
    "rust".to_string()
}
fn default_enabled() -> bool {
    true
}

/// Top-level backtest configuration loaded from `config.toml` or JSON API.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BacktestConfig {
    #[serde(default = "default_data_dir")]
    pub data_dir: String,
    #[serde(default)]
    pub symbols: Vec<String>,
    #[serde(default = "default_latency_ms")]
    pub latency_ms: i64,
    #[serde(default)]
    pub start_date: Option<String>,
    #[serde(default)]
    pub end_date: Option<String>,
    #[serde(default)]
    pub benchmark_symbol: Option<String>,
    #[serde(default)]
    pub sizing: PortfolioSizingMode,
    #[serde(default)]
    pub broker: BrokerConfig,
    #[serde(default)]
    pub strategies: Vec<StrategyConfigEntry>,
}

fn default_data_dir() -> String {
    "data".to_string()
}
fn default_latency_ms() -> i64 {
    50
}

impl BacktestConfig {
    pub fn from_toml_file(path: &Path) -> QuantResult<Self> {
        let raw = fs::read_to_string(path)
            .map_err(|e| QuantError::ConfigError(format!("read {:?} failed: {e}", path)))?;
        toml::from_str(&raw)
            .map_err(|e| QuantError::ConfigError(format!("parse toml failed: {e}")))
    }
}

/// Delayed command placed in the priority queue to simulate network/gateway latency.
#[derive(Debug, Clone)]
enum EngineCommand {
    SubmitOrder {
        req: OrderRequest,
        submit_bar_ts: Timestamp,
    },
    CancelOrder {
        order_id: OrderId,
    },
}

#[derive(Debug, Clone)]
struct DelayedCommand {
    deliver_at: Timestamp,
    seq: u64,
    cmd: EngineCommand,
}

impl PartialEq for DelayedCommand {
    fn eq(&self, other: &Self) -> bool {
        self.deliver_at == other.deliver_at && self.seq == other.seq
    }
}
impl Eq for DelayedCommand {}

impl PartialOrd for DelayedCommand {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for DelayedCommand {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .deliver_at
            .cmp(&self.deliver_at)
            .then_with(|| other.seq.cmp(&self.seq))
    }
}

/// Ephemeral context passed into strategy callbacks during a single event tick.
struct EngineContext<'a> {
    current_time: Timestamp,
    latency_ms: i64,
    broker: &'a SimulatedBroker,
    allocator: &'a PortfolioAllocator,
    latest_bars: &'a HashMap<String, Bar>,
    outbound_queue: &'a mut BinaryHeap<DelayedCommand>,
    next_cmd_seq: &'a mut u64,
    pending_order_counter: &'a mut OrderId,
}

impl<'a> StrategyContext for EngineContext<'a> {
    fn current_time(&self) -> Timestamp {
        self.current_time
    }

    fn submit_order(&mut self, req: OrderRequest) -> QuantResult<OrderId> {
        let inst = self.broker.get_instrument(&req.symbol);
        let bar = self.latest_bars.get(&req.symbol);
        let adjusted = self
            .allocator
            .adjust_order(req, inst, bar, self.broker.account());

        let seq = *self.next_cmd_seq;
        *self.next_cmd_seq += 1;
        let placeholder_id = *self.pending_order_counter;
        *self.pending_order_counter += 1;

        self.outbound_queue.push(DelayedCommand {
            deliver_at: self.current_time + self.latency_ms,
            seq,
            cmd: EngineCommand::SubmitOrder {
                req: adjusted,
                submit_bar_ts: self.current_time,
            },
        });
        Ok(placeholder_id)
    }

    fn cancel_order(&mut self, order_id: OrderId) -> QuantResult<()> {
        let seq = *self.next_cmd_seq;
        *self.next_cmd_seq += 1;
        self.outbound_queue.push(DelayedCommand {
            deliver_at: self.current_time + self.latency_ms,
            seq,
            cmd: EngineCommand::CancelOrder { order_id },
        });
        Ok(())
    }

    fn get_position(&self, strategy_id: &str, symbol: &str, side: Side) -> Option<&Position> {
        self.broker.get_position(strategy_id, symbol, side)
    }

    fn get_account(&self) -> &Account {
        self.broker.account()
    }

    fn get_instrument(&self, symbol: &str) -> Option<&Instrument> {
        self.broker.get_instrument(symbol)
    }

    fn latest_bar(&self, symbol: &str) -> Option<&Bar> {
        self.latest_bars.get(symbol)
    }
}

/// Core event-driven backtesting engine with priority-queue latency simulation and portfolio sizing.
pub struct BacktestEngine {
    broker: SimulatedBroker,
    allocator: PortfolioAllocator,
    strategies: Vec<Box<dyn Strategy>>,
    latency_ms: i64,
    latest_bars: HashMap<String, Bar>,
    command_queue: BinaryHeap<DelayedCommand>,
    next_cmd_seq: u64,
    pending_order_counter: OrderId,
    equity_curve: Vec<EquityPoint>,
    current_time: Timestamp,
    benchmark_symbol: Option<String>,
    benchmark_prices: BTreeMap<String, Decimal>,
}

impl BacktestEngine {
    pub fn new(
        broker_config: BrokerConfig,
        strategies: Vec<Box<dyn Strategy>>,
        latency_ms: i64,
    ) -> Self {
        Self {
            broker: SimulatedBroker::new(broker_config),
            allocator: PortfolioAllocator::new(PortfolioSizingMode::Disabled),
            strategies,
            latency_ms: latency_ms.max(0),
            latest_bars: HashMap::new(),
            command_queue: BinaryHeap::new(),
            next_cmd_seq: 1,
            pending_order_counter: 1,
            equity_curve: Vec::new(),
            current_time: 0,
            benchmark_symbol: None,
            benchmark_prices: BTreeMap::new(),
        }
    }

    /// Attach a benchmark symbol whose daily close series is used to compute Alpha/Beta/IR.
    pub fn with_benchmark(mut self, symbol: Option<String>) -> Self {
        self.benchmark_symbol = symbol.filter(|s| !s.trim().is_empty());
        self
    }

    /// Configure portfolio-level position sizing (e.g. FixedEquityPct or AtrVolatilityTarget).
    pub fn with_sizing(mut self, mode: PortfolioSizingMode) -> Self {
        self.allocator = PortfolioAllocator::new(mode);
        self
    }

    fn flush_commands(&mut self, up_to_ts: Timestamp) -> QuantResult<()> {
        while let Some(top) = self.command_queue.peek() {
            if top.deliver_at > up_to_ts {
                break;
            }
            let delayed = self.command_queue.pop().unwrap();
            match delayed.cmd {
                EngineCommand::SubmitOrder { req, submit_bar_ts } => {
                    let strat_id = req.strategy_id.clone();
                    match self.broker.submit_order(req, submit_bar_ts) {
                        Ok(order) => {
                            self.notify_order(&strat_id, &order)?;
                        }
                        Err(_) => {
                            if let Some(rej) = self.broker.orders().last().cloned() {
                                self.notify_order(&strat_id, &rej)?;
                            }
                        }
                    }
                }
                EngineCommand::CancelOrder { order_id } => {
                    if let Ok(order) = self.broker.cancel_order(order_id, delayed.deliver_at) {
                        let strat_id = order.strategy_id.clone();
                        self.notify_order(&strat_id, &order)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn notify_order(&mut self, strategy_id: &str, order: &quant_core::Order) -> QuantResult<()> {
        for idx in 0..self.strategies.len() {
            if self.strategies[idx].id() == strategy_id {
                let mut ctx = EngineContext {
                    current_time: self.current_time,
                    latency_ms: self.latency_ms,
                    broker: &self.broker,
                    allocator: &self.allocator,
                    latest_bars: &self.latest_bars,
                    outbound_queue: &mut self.command_queue,
                    next_cmd_seq: &mut self.next_cmd_seq,
                    pending_order_counter: &mut self.pending_order_counter,
                };
                self.strategies[idx].on_order(order, &mut ctx)?;
            }
        }
        Ok(())
    }

    fn notify_fills(&mut self, fills: &[quant_core::Fill]) -> QuantResult<()> {
        for fill in fills {
            for idx in 0..self.strategies.len() {
                if self.strategies[idx].id() == fill.strategy_id {
                    let mut ctx = EngineContext {
                        current_time: self.current_time,
                        latency_ms: self.latency_ms,
                        broker: &self.broker,
                        allocator: &self.allocator,
                        latest_bars: &self.latest_bars,
                        outbound_queue: &mut self.command_queue,
                        next_cmd_seq: &mut self.next_cmd_seq,
                        pending_order_counter: &mut self.pending_order_counter,
                    };
                    self.strategies[idx].on_fill(fill, &mut ctx)?;
                }
            }
        }
        Ok(())
    }

    /// Execute the full event-driven backtest loop over `feed` and return a `BacktestReport`.
    pub fn run(&mut self, feed: &mut dyn DataFeed) -> QuantResult<BacktestReport> {
        for inst in feed.instruments() {
            self.broker.register_instrument(inst.clone());
        }

        if let Some(first_ts) = feed.peek_timestamp() {
            self.current_time = first_ts;
        }
        for idx in 0..self.strategies.len() {
            let mut ctx = EngineContext {
                current_time: self.current_time,
                latency_ms: self.latency_ms,
                broker: &self.broker,
                allocator: &self.allocator,
                latest_bars: &self.latest_bars,
                outbound_queue: &mut self.command_queue,
                next_cmd_seq: &mut self.next_cmd_seq,
                pending_order_counter: &mut self.pending_order_counter,
            };
            self.strategies[idx].on_init(&mut ctx)?;
        }

        while let Some(event) = feed.next_event() {
            let ev_ts = event.timestamp();
            self.flush_commands(ev_ts)?;
            self.current_time = ev_ts;

            match event {
                MarketEvent::Bar(bar) => {
                    if let Some(bm_sym) = &self.benchmark_symbol {
                        if &bar.symbol == bm_sym {
                            if let Some(d) = timestamp_to_date(bar.timestamp) {
                                self.benchmark_prices
                                    .insert(d.format("%Y-%m-%d").to_string(), bar.close);
                            }
                        }
                    }

                    self.allocator.on_bar(&bar);
                    let fills = self.broker.on_bar(&bar)?;
                    self.latest_bars.insert(bar.symbol.clone(), bar.clone());
                    self.notify_fills(&fills)?;

                    for idx in 0..self.strategies.len() {
                        let mut ctx = EngineContext {
                            current_time: self.current_time,
                            latency_ms: self.latency_ms,
                            broker: &self.broker,
                            allocator: &self.allocator,
                            latest_bars: &self.latest_bars,
                            outbound_queue: &mut self.command_queue,
                            next_cmd_seq: &mut self.next_cmd_seq,
                            pending_order_counter: &mut self.pending_order_counter,
                        };
                        self.strategies[idx].on_bar(&bar, &mut ctx)?;
                    }
                }
                MarketEvent::Tick(tick) => {
                    let fills = self.broker.on_tick(&tick)?;
                    self.notify_fills(&fills)?;

                    for idx in 0..self.strategies.len() {
                        let mut ctx = EngineContext {
                            current_time: self.current_time,
                            latency_ms: self.latency_ms,
                            broker: &self.broker,
                            allocator: &self.allocator,
                            latest_bars: &self.latest_bars,
                            outbound_queue: &mut self.command_queue,
                            next_cmd_seq: &mut self.next_cmd_seq,
                            pending_order_counter: &mut self.pending_order_counter,
                        };
                        self.strategies[idx].on_tick(&tick, &mut ctx)?;
                    }
                }
                MarketEvent::CorporateAction(action) => {
                    self.broker.on_corporate_action(&action)?;
                }
                MarketEvent::FuturesRollover(rollover) => {
                    let fills = self.broker.on_futures_rollover(&rollover)?;
                    self.notify_fills(&fills)?;
                }
                MarketEvent::DayClose(dc) => {
                    self.broker.on_day_close(&dc)?;

                    let acct = self.broker.account();
                    self.equity_curve.push(EquityPoint {
                        timestamp: dc.timestamp,
                        date: dc.trading_date.clone(),
                        equity: acct.total_equity,
                        cash: acct.cash,
                        margin_used: acct.margin_used,
                        drawdown_pct: Decimal::ZERO,
                    });

                    for idx in 0..self.strategies.len() {
                        let mut ctx = EngineContext {
                            current_time: self.current_time,
                            latency_ms: self.latency_ms,
                            broker: &self.broker,
                            allocator: &self.allocator,
                            latest_bars: &self.latest_bars,
                            outbound_queue: &mut self.command_queue,
                            next_cmd_seq: &mut self.next_cmd_seq,
                            pending_order_counter: &mut self.pending_order_counter,
                        };
                        self.strategies[idx].on_day_close(&dc, &mut ctx)?;
                    }
                }
            }
        }

        self.flush_commands(i64::MAX)?;

        let account = self.broker.account().clone();
        let orders = self.broker.orders().to_vec();
        let fills = self.broker.fills().to_vec();
        let positions = self.broker.positions().into_iter().cloned().collect();
        let initial_capital = self.broker.config().initial_capital;

        let bm_ref = if self.benchmark_prices.is_empty() {
            None
        } else {
            Some(&self.benchmark_prices)
        };

        let metrics = calculate_metrics_with_benchmark(
            initial_capital,
            &mut self.equity_curve,
            &fills,
            &account,
            bm_ref,
        );
        let monthly_returns = calculate_monthly_returns(initial_capital, &self.equity_curve);
        let strategy_attributions = calculate_strategy_attributions(&fills);
        let correlation_matrix = calculate_strategy_correlation(&fills, &self.equity_curve);

        Ok(BacktestReport {
            metrics,
            equity_curve: self.equity_curve.clone(),
            orders,
            fills,
            positions,
            account,
            monthly_returns,
            strategy_attributions,
            correlation_matrix,
        })
    }
}

/// Run a single `BacktestConfig` using the provided `StrategyRegistry`.
pub fn run_backtest_from_config(
    config: &BacktestConfig,
    registry: &StrategyRegistry,
) -> QuantResult<BacktestReport> {
    let start_ts = match &config.start_date {
        Some(s) if !s.trim().is_empty() => Some(parse_flexible_timestamp(s)?),
        _ => None,
    };
    let end_ts = match &config.end_date {
        Some(s) if !s.trim().is_empty() => Some(parse_flexible_timestamp(s)?),
        _ => None,
    };

    let mut load_symbols = config.symbols.clone();
    if !load_symbols.is_empty() {
        if let Some(bm) = &config.benchmark_symbol {
            if !bm.trim().is_empty() && !load_symbols.iter().any(|s| s == bm) {
                load_symbols.push(bm.clone());
            }
        }
    }

    let mut feed =
        load_merged_feed_range(Path::new(&config.data_dir), &load_symbols, start_ts, end_ts)?;
    let mut strategies: Vec<Box<dyn Strategy>> = Vec::new();
    for entry in &config.strategies {
        if !entry.enabled {
            continue;
        }
        let strat = registry.create(&entry.name, entry.id.clone(), entry.params.clone())?;
        strategies.push(strat);
    }

    let mut engine = BacktestEngine::new(config.broker.clone(), strategies, config.latency_ms)
        .with_benchmark(config.benchmark_symbol.clone())
        .with_sizing(config.sizing.clone());
    engine.run(&mut feed)
}

/// Run multiple independent backtest configurations in parallel across CPU cores via `rayon`.
pub fn run_parallel_backtests(
    configs: &[BacktestConfig],
    registry: &StrategyRegistry,
) -> Vec<QuantResult<BacktestReport>> {
    configs
        .par_iter()
        .map(|cfg| run_backtest_from_config(cfg, registry))
        .collect()
}
