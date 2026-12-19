use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::str::FromStr;

/// Configuration for simulated broker fees, slippage, liquidity, and portfolio risk controls.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrokerConfig {
    pub initial_capital: Decimal,
    /// Slippage in basis points (e.g., `2` = 0.02% = 0.0002).
    pub slippage_bps: Decimal,
    /// Maximum fraction of a bar's volume that orders can consume (e.g., `0.10` = 10%).
    pub max_volume_ratio: Decimal,
    /// Stock commission rate (both buy and sell, e.g., `0.0003`).
    pub stock_commission_rate: Decimal,
    /// Minimum stock commission per fill (e.g., `5.0`).
    pub stock_min_commission: Decimal,
    /// Stock stamp duty rate (sell-side only, e.g., `0.0005`).
    pub stock_stamp_duty_rate: Decimal,
    /// Futures open / close-yesterday commission rate (e.g., `0.000023`).
    pub future_commission_rate: Decimal,
    /// Futures close-today commission rate (平今手续费, e.g., `0.00023`).
    pub future_close_today_rate: Decimal,
    /// Optional single-order notional cap as a fraction of total equity (None = disabled).
    #[serde(default)]
    pub max_position_pct: Option<Decimal>,
    /// Optional portfolio drawdown circuit breaker (e.g., `0.20` = halt new opens at 20% drawdown).
    #[serde(default)]
    pub max_drawdown_halt_pct: Option<Decimal>,
    /// Futures maintenance margin ratio triggering forced liquidation when `total_equity < margin_used * ratio`.
    #[serde(default = "default_maintenance_margin_ratio")]
    pub maintenance_margin_ratio: Decimal,
}

fn default_maintenance_margin_ratio() -> Decimal {
    Decimal::from_str("0.75").unwrap()
}

impl Default for BrokerConfig {
    fn default() -> Self {
        Self {
            initial_capital: Decimal::from(1_000_000),
            slippage_bps: Decimal::from(2),
            max_volume_ratio: Decimal::from_str("0.10").unwrap(),
            stock_commission_rate: Decimal::from_str("0.0003").unwrap(),
            stock_min_commission: Decimal::from(5),
            stock_stamp_duty_rate: Decimal::from_str("0.0005").unwrap(),
            future_commission_rate: Decimal::from_str("0.000023").unwrap(),
            future_close_today_rate: Decimal::from_str("0.00023").unwrap(),
            max_position_pct: None,
            max_drawdown_halt_pct: None,
            maintenance_margin_ratio: default_maintenance_margin_ratio(),
        }
    }
}

impl BrokerConfig {
    /// Slippage multiplier (e.g., 2 bps -> `0.0002`).
    pub fn slippage_rate(&self) -> Decimal {
        self.slippage_bps / Decimal::from(10_000)
    }
}
