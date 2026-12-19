use std::collections::VecDeque;

use quant_core::{
    Bar, Offset, OrderRequest, OrderType, QuantError, QuantResult, Side, Strategy, StrategyContext,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Parameters for the built-in Stock Dual Moving Average crossover strategy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DualMaStockParams {
    pub symbol: String,
    #[serde(default = "default_short_window")]
    pub short_window: usize,
    #[serde(default = "default_long_window")]
    pub long_window: usize,
    #[serde(default = "default_stock_qty")]
    pub order_quantity: Decimal,
}

fn default_short_window() -> usize {
    5
}
fn default_long_window() -> usize {
    20
}
fn default_stock_qty() -> Decimal {
    Decimal::from(100)
}

pub struct DualMaStockStrategy {
    id: String,
    params: DualMaStockParams,
    closes: VecDeque<Decimal>,
    prev_short_above: Option<bool>,
}

impl DualMaStockStrategy {
    pub fn new(id: String, params: DualMaStockParams) -> QuantResult<Self> {
        if params.short_window == 0 || params.long_window <= params.short_window {
            return Err(QuantError::ConfigError(
                "DualMaStock requires 0 < short_window < long_window".to_string(),
            ));
        }
        let cap = params.long_window + 1;
        Ok(Self {
            id,
            params,
            closes: VecDeque::with_capacity(cap),
            prev_short_above: None,
        })
    }

    fn sma(&self, window: usize) -> Option<Decimal> {
        if self.closes.len() < window {
            return None;
        }
        let sum: Decimal = self.closes.iter().rev().take(window).copied().sum();
        Some(sum / Decimal::from(window as u64))
    }
}

impl Strategy for DualMaStockStrategy {
    fn id(&self) -> &str {
        &self.id
    }

    fn on_bar(&mut self, bar: &Bar, ctx: &mut dyn StrategyContext) -> QuantResult<()> {
        if bar.symbol != self.params.symbol {
            return Ok(());
        }

        self.closes.push_back(bar.close);
        if self.closes.len() > self.params.long_window {
            self.closes.pop_front();
        }

        let (Some(short_ma), Some(long_ma)) = (
            self.sma(self.params.short_window),
            self.sma(self.params.long_window),
        ) else {
            return Ok(());
        };

        let short_above = short_ma > long_ma;
        let prev = self.prev_short_above;
        self.prev_short_above = Some(short_above);

        let pos = ctx.get_position(&self.id, &self.params.symbol, Side::Buy);
        let held_qty = pos.map(|p| p.quantity).unwrap_or(Decimal::ZERO);
        let avail_qty = pos.map(|p| p.available_quantity).unwrap_or(Decimal::ZERO);

        if prev == Some(false) && short_above && held_qty == Decimal::ZERO {
            // Golden cross: buy on next bar open via Market order.
            let _ = ctx.submit_order(OrderRequest {
                strategy_id: self.id.clone(),
                symbol: self.params.symbol.clone(),
                side: Side::Buy,
                offset: Offset::None,
                order_type: OrderType::Market,
                price: None,
                quantity: self.params.order_quantity,
                client_order_id: Some("ma_golden_cross".to_string()),
            });
        } else if prev == Some(true) && !short_above && avail_qty > Decimal::ZERO {
            // Death cross: sell available (T+1 unfrozen) position.
            let _ = ctx.submit_order(OrderRequest {
                strategy_id: self.id.clone(),
                symbol: self.params.symbol.clone(),
                side: Side::Sell,
                offset: Offset::None,
                order_type: OrderType::Market,
                price: None,
                quantity: avail_qty,
                client_order_id: Some("ma_death_cross".to_string()),
            });
        }

        Ok(())
    }
}

/// Parameters for the built-in Futures Donchian Trend Breakout strategy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FuturesBreakoutParams {
    pub symbol: String,
    #[serde(default = "default_entry_window")]
    pub entry_window: usize,
    #[serde(default = "default_exit_window")]
    pub exit_window: usize,
    #[serde(default = "default_future_qty")]
    pub order_quantity: Decimal,
}

fn default_entry_window() -> usize {
    20
}
fn default_exit_window() -> usize {
    10
}
fn default_future_qty() -> Decimal {
    Decimal::ONE
}

pub struct FuturesTrendBreakoutStrategy {
    id: String,
    params: FuturesBreakoutParams,
    highs: VecDeque<Decimal>,
    lows: VecDeque<Decimal>,
}

impl FuturesTrendBreakoutStrategy {
    pub fn new(id: String, params: FuturesBreakoutParams) -> QuantResult<Self> {
        if params.entry_window < 2 || params.exit_window == 0 {
            return Err(QuantError::ConfigError(
                "FuturesTrendBreakout requires entry_window >= 2 and exit_window >= 1".to_string(),
            ));
        }
        let cap = params.entry_window + 1;
        Ok(Self {
            id,
            params,
            highs: VecDeque::with_capacity(cap),
            lows: VecDeque::with_capacity(cap),
        })
    }
}

impl Strategy for FuturesTrendBreakoutStrategy {
    fn id(&self) -> &str {
        &self.id
    }

    fn on_bar(&mut self, bar: &Bar, ctx: &mut dyn StrategyContext) -> QuantResult<()> {
        if bar.symbol != self.params.symbol {
            return Ok(());
        }

        // Compute Donchian channels strictly from PRIOR bars (before pushing current bar).
        if self.highs.len() >= self.params.entry_window {
            let entry_high = self
                .highs
                .iter()
                .rev()
                .take(self.params.entry_window)
                .copied()
                .max()
                .unwrap();
            let entry_low = self
                .lows
                .iter()
                .rev()
                .take(self.params.entry_window)
                .copied()
                .min()
                .unwrap();
            let exit_high = self
                .highs
                .iter()
                .rev()
                .take(self.params.exit_window)
                .copied()
                .max()
                .unwrap();
            let exit_low = self
                .lows
                .iter()
                .rev()
                .take(self.params.exit_window)
                .copied()
                .min()
                .unwrap();

            let long_qty = ctx
                .get_position(&self.id, &self.params.symbol, Side::Buy)
                .map(|p| p.available_quantity)
                .unwrap_or(Decimal::ZERO);
            let short_qty = ctx
                .get_position(&self.id, &self.params.symbol, Side::Sell)
                .map(|p| p.available_quantity)
                .unwrap_or(Decimal::ZERO);

            if bar.close > entry_high {
                if short_qty > Decimal::ZERO {
                    let _ = ctx.submit_order(OrderRequest {
                        strategy_id: self.id.clone(),
                        symbol: self.params.symbol.clone(),
                        side: Side::Buy,
                        offset: Offset::Close,
                        order_type: OrderType::Market,
                        price: None,
                        quantity: short_qty,
                        client_order_id: Some("breakout_close_short".to_string()),
                    });
                }
                if long_qty == Decimal::ZERO {
                    let _ = ctx.submit_order(OrderRequest {
                        strategy_id: self.id.clone(),
                        symbol: self.params.symbol.clone(),
                        side: Side::Buy,
                        offset: Offset::Open,
                        order_type: OrderType::Market,
                        price: None,
                        quantity: self.params.order_quantity,
                        client_order_id: Some("breakout_open_long".to_string()),
                    });
                }
            } else if bar.close < entry_low {
                if long_qty > Decimal::ZERO {
                    let _ = ctx.submit_order(OrderRequest {
                        strategy_id: self.id.clone(),
                        symbol: self.params.symbol.clone(),
                        side: Side::Sell,
                        offset: Offset::Close,
                        order_type: OrderType::Market,
                        price: None,
                        quantity: long_qty,
                        client_order_id: Some("breakout_close_long".to_string()),
                    });
                }
                if short_qty == Decimal::ZERO {
                    let _ = ctx.submit_order(OrderRequest {
                        strategy_id: self.id.clone(),
                        symbol: self.params.symbol.clone(),
                        side: Side::Sell,
                        offset: Offset::Open,
                        order_type: OrderType::Market,
                        price: None,
                        quantity: self.params.order_quantity,
                        client_order_id: Some("breakout_open_short".to_string()),
                    });
                }
            } else if long_qty > Decimal::ZERO && bar.close < exit_low {
                let _ = ctx.submit_order(OrderRequest {
                    strategy_id: self.id.clone(),
                    symbol: self.params.symbol.clone(),
                    side: Side::Sell,
                    offset: Offset::Close,
                    order_type: OrderType::Market,
                    price: None,
                    quantity: long_qty,
                    client_order_id: Some("breakout_exit_long".to_string()),
                });
            } else if short_qty > Decimal::ZERO && bar.close > exit_high {
                let _ = ctx.submit_order(OrderRequest {
                    strategy_id: self.id.clone(),
                    symbol: self.params.symbol.clone(),
                    side: Side::Buy,
                    offset: Offset::Close,
                    order_type: OrderType::Market,
                    price: None,
                    quantity: short_qty,
                    client_order_id: Some("breakout_exit_short".to_string()),
                });
            }
        }

        self.highs.push_back(bar.high);
        self.lows.push_back(bar.low);
        if self.highs.len() > self.params.entry_window {
            self.highs.pop_front();
            self.lows.pop_front();
        }

        Ok(())
    }
}

/// Strategy metadata exposed to the Web UI and StrategyRegistry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrategyMeta {
    pub name: String,
    pub display_name: String,
    pub kind: String,
    pub description: String,
    pub default_params: serde_json::Value,
    pub source_path: Option<String>,
}

pub fn builtin_strategy_metas() -> Vec<StrategyMeta> {
    vec![
        StrategyMeta {
            name: "dual_ma_stock".to_string(),
            display_name: "股票双均线交叉 (Rust)".to_string(),
            kind: "rust".to_string(),
            description: "基于短/长期简单移动平均线金叉买入、死叉卖出，支持 A 股 T+1 持仓校验。".to_string(),
            default_params: serde_json::json!({
                "symbol": "600519.SH",
                "short_window": 5,
                "long_window": 20,
                "order_quantity": "100"
            }),
            source_path: None,
        },
        StrategyMeta {
            name: "futures_trend_breakout".to_string(),
            display_name: "期货唐奇安趋势突破 (Rust)".to_string(),
            kind: "rust".to_string(),
            description: "双向海龟/唐奇安通道突破策略，突破 N 日高低点顺势开多/开空，跌破出场通道平仓。".to_string(),
            default_params: serde_json::json!({
                "symbol": "IF2506.CFFEX",
                "entry_window": 20,
                "exit_window": 10,
                "order_quantity": "1"
            }),
            source_path: None,
        },
    ]
}
