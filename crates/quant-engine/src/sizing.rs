use std::collections::{HashMap, VecDeque};

use quant_core::{Account, AssetClass, Bar, Instrument, OrderRequest, Side};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Portfolio-level position sizing mode applied strictly in `Decimal` before broker submission.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum PortfolioSizingMode {
    /// Keep each strategy's raw order quantity unchanged.
    #[default]
    Disabled,
    /// Allocate a fixed fraction of total account equity per opening order (e.g., `0.15` = 15%).
    FixedEquityPct {
        equity_pct: Decimal,
    },
    /// Inverse-volatility ATR targeting: `qty = (equity * target_risk_pct) / (ATR * multiplier)`.
    AtrVolatilityTarget {
        target_risk_pct: Decimal,
        #[serde(default = "default_atr_window")]
        atr_window: usize,
    },
}

fn default_atr_window() -> usize {
    14
}

/// Tracks per-symbol rolling True Range / ATR and dynamically sizes opening orders.
#[derive(Debug, Clone)]
pub struct PortfolioAllocator {
    mode: PortfolioSizingMode,
    prev_close: HashMap<String, Decimal>,
    true_ranges: HashMap<String, VecDeque<Decimal>>,
}

impl PortfolioAllocator {
    pub fn new(mode: PortfolioSizingMode) -> Self {
        Self {
            mode,
            prev_close: HashMap::new(),
            true_ranges: HashMap::new(),
        }
    }

    /// Update rolling True Range state on each incoming bar.
    pub fn on_bar(&mut self, bar: &Bar) {
        let window = match &self.mode {
            PortfolioSizingMode::AtrVolatilityTarget { atr_window, .. } => (*atr_window).max(2),
            _ => 14,
        };
        let hl = bar.high - bar.low;
        let tr = if let Some(&pc) = self.prev_close.get(&bar.symbol) {
            let hc = (bar.high - pc).abs();
            let lc = (bar.low - pc).abs();
            hl.max(hc).max(lc)
        } else {
            hl
        };
        self.prev_close.insert(bar.symbol.clone(), bar.close);

        let q = self.true_ranges.entry(bar.symbol.clone()).or_default();
        q.push_back(tr);
        while q.len() > window {
            q.pop_front();
        }
    }

    /// Current simple ATR for `symbol` (strictly `Decimal`).
    pub fn current_atr(&self, symbol: &str) -> Option<Decimal> {
        let q = self.true_ranges.get(symbol)?;
        if q.is_empty() {
            return None;
        }
        let sum: Decimal = q.iter().copied().sum();
        Some(sum / Decimal::from(q.len() as u64))
    }

    /// Adjust an opening order's quantity according to the configured portfolio sizing rule.
    /// Closing orders are never modified so risk exits always execute in full.
    pub fn adjust_order(
        &self,
        mut req: OrderRequest,
        instrument: Option<&Instrument>,
        latest_bar: Option<&Bar>,
        account: &Account,
    ) -> OrderRequest {
        if matches!(self.mode, PortfolioSizingMode::Disabled) {
            return req;
        }
        let Some(inst) = instrument else {
            return req;
        };

        // Only resize opening orders; leave closing orders untouched.
        let is_open = match inst.asset_class {
            AssetClass::Stock { .. } => req.side == Side::Buy,
            AssetClass::Future { .. } => !req.offset.is_close(),
        };
        if !is_open {
            return req;
        }

        let ref_px = req
            .price
            .or_else(|| latest_bar.map(|b| b.close))
            .unwrap_or(Decimal::ZERO);
        if ref_px <= Decimal::ZERO || account.total_equity <= Decimal::ZERO {
            return req;
        }

        let multiplier = match inst.asset_class {
            AssetClass::Stock { .. } => Decimal::ONE,
            AssetClass::Future { multiplier, .. } => multiplier,
        };

        let raw_qty = match &self.mode {
            PortfolioSizingMode::Disabled => return req,
            PortfolioSizingMode::FixedEquityPct { equity_pct } => {
                if *equity_pct <= Decimal::ZERO {
                    return req;
                }
                let budget = account.total_equity * *equity_pct;
                budget / (ref_px * multiplier)
            }
            PortfolioSizingMode::AtrVolatilityTarget {
                target_risk_pct, ..
            } => {
                if *target_risk_pct <= Decimal::ZERO {
                    return req;
                }
                let Some(atr) = self.current_atr(&req.symbol) else {
                    return req;
                };
                if atr <= Decimal::ZERO {
                    return req;
                }
                let risk_budget = account.total_equity * *target_risk_pct;
                risk_budget / (atr * multiplier)
            }
        };

        let sized_qty = match inst.asset_class {
            AssetClass::Stock { lot_size, .. } => {
                if lot_size > Decimal::ZERO {
                    let lots = (raw_qty / lot_size).floor();
                    if lots >= Decimal::ONE {
                        lots * lot_size
                    } else {
                        lot_size
                    }
                } else {
                    raw_qty.floor().max(Decimal::ONE)
                }
            }
            AssetClass::Future { .. } => raw_qty.floor().max(Decimal::ONE),
        };

        req.quantity = sized_qty;
        req
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quant_core::{Offset, OrderType};
    use std::str::FromStr;

    #[test]
    fn atr_volatility_targeting_sizes_stock_in_valid_lots() {
        let mut alloc = PortfolioAllocator::new(PortfolioSizingMode::AtrVolatilityTarget {
            target_risk_pct: Decimal::from_str("0.02").unwrap(), // 2% of 1,000,000 = 20,000 risk
            atr_window: 3,
        });
        let inst = Instrument {
            symbol: "600519.SH".to_string(),
            name: "贵州茅台".to_string(),
            exchange: "SSE".to_string(),
            asset_class: AssetClass::Stock {
                t_plus_n: 1,
                lot_size: Decimal::from(100),
            },
            price_tick: Decimal::from_str("0.01").unwrap(),
            price_limit_pct: Some(Decimal::from_str("0.10").unwrap()),
        };

        // Feed bars with high-low range = 50 -> ATR = 50.
        // Risk budget 20,000 / 50 = 400 shares (4 lots).
        for i in 0..3 {
            alloc.on_bar(&Bar {
                symbol: "600519.SH".to_string(),
                timestamp: 1000 + i * 1000,
                open: Decimal::from(1500),
                high: Decimal::from(1525),
                low: Decimal::from(1475),
                close: Decimal::from(1500),
                volume: Decimal::from(10_000),
                turnover: Decimal::from(15_000_000),
                settle_price: None,
                open_interest: None,
                limit_up: None,
                limit_down: None,
            });
        }

        let acct = Account::new(Decimal::from(1_000_000));
        let req = OrderRequest {
            strategy_id: "s1".to_string(),
            symbol: "600519.SH".to_string(),
            side: Side::Buy,
            offset: Offset::None,
            order_type: OrderType::Limit,
            price: Some(Decimal::from(1500)),
            quantity: Decimal::from(100),
            client_order_id: None,
        };
        let sized = alloc.adjust_order(req, Some(&inst), None, &acct);
        assert_eq!(sized.quantity, Decimal::from(400));
    }
}
