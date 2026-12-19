use std::collections::BTreeMap;

use quant_core::{AssetClass, Instrument, Offset, OrderRequest, OrderType, Side};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Input risk/sector descriptor for one asset in the portfolio.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortfolioAssetRisk {
    pub symbol: String,
    pub sector: String,
    /// Realized annualized or daily volatility (strictly positive Decimal, e.g. `0.22` = 22%).
    pub volatility: Decimal,
    /// Latest reference price.
    pub last_price: Decimal,
    /// Current net holding quantity (positive = long).
    pub current_qty: Decimal,
}

/// Constraints enforced by the portfolio-level exposure guard.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortfolioRiskLimits {
    /// Maximum weight for any single symbol (e.g., `0.35` = 35%).
    pub max_symbol_weight: Decimal,
    /// Maximum aggregate weight for any single sector (e.g., `0.50` = 50%).
    pub max_sector_weight: Decimal,
    /// Total target gross investment ratio (e.g., `0.95` = keep 5% cash buffer).
    pub target_gross_exposure: Decimal,
}

impl Default for PortfolioRiskLimits {
    fn default() -> Self {
        Self {
            max_symbol_weight: Decimal::new(35, 2),
            max_sector_weight: Decimal::new(50, 2),
            target_gross_exposure: Decimal::new(95, 2),
        }
    }
}

/// Rebalancing frequency schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RebalanceFrequency {
    Weekly,
    Monthly,
}

/// Per-symbol target allocation and rebalance instruction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RebalanceTargetRow {
    pub symbol: String,
    pub sector: String,
    pub raw_risk_parity_weight: Decimal,
    pub capped_target_weight: Decimal,
    pub current_weight: Decimal,
    pub target_qty: Decimal,
    pub current_qty: Decimal,
    pub delta_qty: Decimal,
    pub action: String,
}

/// Complete portfolio risk-parity and sector-capped rebalance plan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortfolioRebalancePlan {
    pub total_equity: Decimal,
    pub total_allocated_weight: Decimal,
    pub cash_buffer_weight: Decimal,
    pub sector_exposures: BTreeMap<String, Decimal>,
    pub clipped_warnings: Vec<String>,
    pub rows: Vec<RebalanceTargetRow>,
    pub orders: Vec<OrderRequest>,
}

/// Compute inverse-volatility Risk-Parity weights, enforce single-symbol & sector exposure caps,
/// and generate lot-rounded rebalancing orders strictly in `Decimal`.
pub fn compute_risk_parity_rebalance(
    total_equity: Decimal,
    assets: &[PortfolioAssetRisk],
    limits: &PortfolioRiskLimits,
    instruments: &BTreeMap<String, Instrument>,
) -> PortfolioRebalancePlan {
    if total_equity <= Decimal::ZERO || assets.is_empty() {
        return PortfolioRebalancePlan {
            total_equity: total_equity.max(Decimal::ZERO),
            total_allocated_weight: Decimal::ZERO,
            cash_buffer_weight: Decimal::ONE,
            sector_exposures: BTreeMap::new(),
            clipped_warnings: Vec::new(),
            rows: Vec::new(),
            orders: Vec::new(),
        };
    }

    // 1. Inverse-volatility raw risk parity weights.
    let mut inv_vols = Vec::with_capacity(assets.len());
    let mut inv_sum = Decimal::ZERO;
    for a in assets {
        let vol = a.volatility.max(Decimal::new(1, 4));
        let iv = Decimal::ONE / vol;
        inv_vols.push(iv);
        inv_sum += iv;
    }

    let target_gross = limits.target_gross_exposure.clamp(Decimal::ZERO, Decimal::ONE);
    let raw_weights: Vec<Decimal> = inv_vols
        .iter()
        .map(|&iv| {
            if inv_sum > Decimal::ZERO {
                (iv / inv_sum) * target_gross
            } else {
                Decimal::ZERO
            }
        })
        .collect();

    // 2. Enforce single-symbol cap.
    let mut clipped_warnings = Vec::new();
    let mut capped_weights = raw_weights.clone();
    for (i, w) in capped_weights.iter_mut().enumerate() {
        if *w > limits.max_symbol_weight {
            clipped_warnings.push(format!(
                "{} 风险平价权重 {:.1}% 超过单标的上限 {:.1}%，已自动截断",
                assets[i].symbol,
                (*w * Decimal::from(100)).round_dp(1),
                (limits.max_symbol_weight * Decimal::from(100)).round_dp(1)
            ));
            *w = limits.max_symbol_weight;
        }
    }

    // 3. Enforce sector exposure cap proportionally across symbols in each breached sector.
    let mut sector_totals: BTreeMap<String, Decimal> = BTreeMap::new();
    for (a, &w) in assets.iter().zip(capped_weights.iter()) {
        *sector_totals.entry(a.sector.clone()).or_insert(Decimal::ZERO) += w;
    }

    for (sector, total_w) in &sector_totals {
        if *total_w > limits.max_sector_weight && *total_w > Decimal::ZERO {
            let scale = limits.max_sector_weight / *total_w;
            clipped_warnings.push(format!(
                "行业 [{}] 敞口 {:.1}% 超过行业上限 {:.1}%，按比例降权至上限",
                sector,
                (*total_w * Decimal::from(100)).round_dp(1),
                (limits.max_sector_weight * Decimal::from(100)).round_dp(1)
            ));
            for (i, a) in assets.iter().enumerate() {
                if &a.sector == sector {
                    capped_weights[i] *= scale;
                }
            }
        }
    }

    // 4. Compute final sector exposures, target quantities, and rebalance OrderRequests.
    let mut final_sector_exposures: BTreeMap<String, Decimal> = BTreeMap::new();
    let mut rows = Vec::with_capacity(assets.len());
    let mut orders = Vec::new();
    let mut total_allocated = Decimal::ZERO;

    for (i, a) in assets.iter().enumerate() {
        let w = capped_weights[i].round_dp(6);
        total_allocated += w;
        *final_sector_exposures
            .entry(a.sector.clone())
            .or_insert(Decimal::ZERO) += w;

        let inst = instruments.get(&a.symbol);
        let (lot_step, multiplier) = match inst.map(|x| &x.asset_class) {
            Some(AssetClass::Stock { lot_size, .. }) if *lot_size > Decimal::ZERO => {
                (*lot_size, Decimal::ONE)
            }
            Some(AssetClass::Future { multiplier, .. }) if *multiplier > Decimal::ZERO => {
                (Decimal::ONE, *multiplier)
            }
            _ => (Decimal::from(100), Decimal::ONE),
        };

        let unit_notional = a.last_price * multiplier;
        let current_weight = if unit_notional > Decimal::ZERO {
            ((a.current_qty * unit_notional) / total_equity).round_dp(6)
        } else {
            Decimal::ZERO
        };

        let target_qty = if unit_notional > Decimal::ZERO {
            let raw_qty = (total_equity * w) / unit_notional;
            ((raw_qty / lot_step).trunc() * lot_step).max(Decimal::ZERO)
        } else {
            Decimal::ZERO
        };

        let delta_qty = target_qty - a.current_qty;
        let action = if delta_qty > Decimal::ZERO {
            "BUY".to_string()
        } else if delta_qty < Decimal::ZERO {
            "SELL".to_string()
        } else {
            "HOLD".to_string()
        };

        if !delta_qty.is_zero() {
            let side = if delta_qty > Decimal::ZERO {
                Side::Buy
            } else {
                Side::Sell
            };
            let offset = match inst.map(|x| &x.asset_class) {
                Some(AssetClass::Future { .. }) => {
                    if delta_qty > Decimal::ZERO {
                        Offset::Open
                    } else {
                        Offset::Close
                    }
                }
                _ => Offset::None,
            };
            orders.push(OrderRequest {
                strategy_id: "portfolio_rebalancer".to_string(),
                symbol: a.symbol.clone(),
                side,
                offset,
                order_type: OrderType::Market,
                price: None,
                quantity: delta_qty.abs(),
                client_order_id: Some(format!("rebal-{}", a.symbol)),
            });
        }

        rows.push(RebalanceTargetRow {
            symbol: a.symbol.clone(),
            sector: a.sector.clone(),
            raw_risk_parity_weight: raw_weights[i].round_dp(6),
            capped_target_weight: w,
            current_weight,
            target_qty,
            current_qty: a.current_qty,
            delta_qty,
            action,
        });
    }

    for v in final_sector_exposures.values_mut() {
        *v = v.round_dp(6);
    }

    PortfolioRebalancePlan {
        total_equity,
        total_allocated_weight: total_allocated.round_dp(6),
        cash_buffer_weight: (Decimal::ONE - total_allocated).max(Decimal::ZERO).round_dp(6),
        sector_exposures: final_sector_exposures,
        clipped_warnings,
        rows,
        orders,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;
    fn d(s: &str) -> Decimal { Decimal::from_str(s).unwrap() }

    #[test]
    fn risk_parity_enforces_sector_cap_and_generates_lot_orders() {
        let mut insts = BTreeMap::new();
        for sym in ["A.SH", "B.SH", "C.SH"] {
            insts.insert(
                sym.to_string(),
                Instrument {
                    symbol: sym.to_string(),
                    name: sym.to_string(),
                    exchange: "SSE".to_string(),
                    asset_class: AssetClass::Stock {
                        t_plus_n: 1,
                        lot_size: d("100"),
                    },
                    price_tick: d("0.01"),
                    price_limit_pct: Some(d("0.10")),
                },
            );
        }

        let assets = vec![
            PortfolioAssetRisk {
                symbol: "A.SH".to_string(),
                sector: "Consumer".to_string(),
                volatility: d("0.15"),
                last_price: d("100"),
                current_qty: d("0"),
            },
            PortfolioAssetRisk {
                symbol: "B.SH".to_string(),
                sector: "Consumer".to_string(),
                volatility: d("0.15"),
                last_price: d("50"),
                current_qty: d("0"),
            },
            PortfolioAssetRisk {
                symbol: "C.SH".to_string(),
                sector: "Tech".to_string(),
                volatility: d("0.30"),
                last_price: d("200"),
                current_qty: d("0"),
            },
        ];

        let limits = PortfolioRiskLimits {
            max_symbol_weight: d("0.40"),
            max_sector_weight: d("0.50"),
            target_gross_exposure: d("0.95"),
        };

        let plan = compute_risk_parity_rebalance(d("1000000"), &assets, &limits, &insts);
        assert!(*plan.sector_exposures.get("Consumer").unwrap() <= d("0.500001"));
        assert!(!plan.clipped_warnings.is_empty());
        assert_eq!(plan.orders.len(), 3);
        for o in &plan.orders {
            assert_eq!(o.quantity % d("100"), d("0"));
        }
    }
}
