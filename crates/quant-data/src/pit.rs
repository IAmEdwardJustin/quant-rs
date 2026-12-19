use std::collections::{BTreeMap, HashMap};

use quant_core::{Bar, CorporateAction};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Dual-price bar view separating unadjusted execution prices from forward-adjusted signal prices.
///
/// - Broker matching and cash dividend accounting ALWAYS use `raw_bar` (unadjusted).
/// - Technical indicators and cross-sectional factors use `adj_close` / `adj_open` to avoid
///   artificial price jumps on ex-dividend / split dates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdjustedBarView {
    pub raw_bar: Bar,
    pub adj_factor: Decimal,
    pub adj_open: Decimal,
    pub adj_high: Decimal,
    pub adj_low: Decimal,
    pub adj_close: Decimal,
}

/// Apply corporate actions (cash dividends, stock dividends & splits) to produce forward-adjusted
/// signal bars while preserving original unadjusted `raw_bar` for broker execution.
pub fn build_adjusted_bar_series(
    raw_bars: &[Bar],
    actions: &[CorporateAction],
) -> Vec<AdjustedBarView> {
    if raw_bars.is_empty() {
        return Vec::new();
    }

    // Index corporate actions by ex-date timestamp (ascending).
    let mut action_map: BTreeMap<i64, Vec<&CorporateAction>> = BTreeMap::new();
    for act in actions {
        action_map.entry(act.timestamp).or_default().push(act);
    }

    // Compute cumulative backward-to-forward adjustment factors anchored at 1.0 on the latest bar.
    let n = raw_bars.len();
    let mut factors = vec![Decimal::ONE; n];
    let mut cumulative = Decimal::ONE;

    for i in (0..n).rev() {
        factors[i] = cumulative;
        // If bar[i] is an ex-date, bars strictly before bar[i] need scaling down.
        if let Some(day_actions) = action_map.get(&raw_bars[i].timestamp) {
            if i > 0 {
                let prev_close = raw_bars[i - 1].close;
                if prev_close > Decimal::ZERO {
                    for act in day_actions {
                        let split = if act.split_ratio > Decimal::ZERO {
                            act.split_ratio
                        } else {
                            Decimal::ONE
                        };
                        let total_share_mult =
                            (split + act.stock_dividend_ratio.max(Decimal::ZERO)).max(Decimal::ONE);
                        let ex_ref = (prev_close - act.cash_dividend_per_share)
                            .max(Decimal::new(1, 4))
                            / total_share_mult;
                        let step_factor = ex_ref / prev_close;
                        cumulative = (cumulative * step_factor).round_dp(8);
                    }
                }
            }
        }
    }

    raw_bars
        .iter()
        .zip(factors.into_iter())
        .map(|(b, f)| AdjustedBarView {
            raw_bar: b.clone(),
            adj_factor: f,
            adj_open: (b.open * f).round_dp(4),
            adj_high: (b.high * f).round_dp(4),
            adj_low: (b.low * f).round_dp(4),
            adj_close: (b.close * f).round_dp(4),
        })
        .collect()
}

/// Point-in-Time universe membership record (eliminating survivorship bias).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UniverseMember {
    pub symbol: String,
    pub sector: String,
    /// Listing / entry timestamp (UTC ms).
    pub list_ts: i64,
    /// Optional delisting / exit timestamp (UTC ms). `None` means still active.
    pub delist_ts: Option<i64>,
}

/// Point-in-Time (PIT) stock universe supporting historical membership queries.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PointInTimeUniverse {
    members: HashMap<String, UniverseMember>,
}

impl PointInTimeUniverse {
    pub fn new(items: Vec<UniverseMember>) -> Self {
        let mut members = HashMap::new();
        for item in items {
            members.insert(item.symbol.clone(), item);
        }
        Self { members }
    }

    pub fn add_member(&mut self, member: UniverseMember) {
        self.members.insert(member.symbol.clone(), member);
    }

    /// Return all symbols that were tradable (listed and not yet delisted) at `as_of_ts`.
    pub fn active_symbols_at(&self, as_of_ts: i64) -> Vec<String> {
        let mut out: Vec<String> = self
            .members
            .values()
            .filter(|m| m.list_ts <= as_of_ts && m.delist_ts.map(|d| as_of_ts < d).unwrap_or(true))
            .map(|m| m.symbol.clone())
            .collect();
        out.sort();
        out
    }

    pub fn sector_of(&self, symbol: &str) -> Option<&str> {
        self.members.get(symbol).map(|m| m.sector.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    

    fn bar_at(ts: i64, close: Decimal) -> Bar {
        Bar {
            symbol: "000001.SZ".to_string(),
            timestamp: ts,
            open: close,
            high: close,
            low: close,
            close,
            volume: Decimal::from(10000),
            turnover: close * Decimal::from(10000),
            settle_price: None,
            open_interest: None,
            limit_up: None,
            limit_down: None,
        }
    }

    #[test]
    fn adjusted_series_separates_raw_execution_and_signal_prices() {
        // Day 1: close 100; Day 2: 2-for-1 split -> raw close drops to 50.
        let bars = vec![bar_at(1000, Decimal::from(100)), bar_at(2000, Decimal::from(50))];
        let actions = vec![CorporateAction {
            symbol: "000001.SZ".to_string(),
            timestamp: 2000,
            cash_dividend_per_share: Decimal::from(0),
            stock_dividend_ratio: Decimal::from(0),
            split_ratio: Decimal::from(2),
        }];
        let views = build_adjusted_bar_series(&bars, &actions);
        assert_eq!(views.len(), 2);
        // Raw execution price remains untouched (100 and 50).
        assert_eq!(views[0].raw_bar.close, Decimal::from(100));
        assert_eq!(views[1].raw_bar.close, Decimal::from(50));
        // Adjusted signal price is smooth across the split (50 and 50).
        assert_eq!(views[0].adj_close, Decimal::from(50));
        assert_eq!(views[1].adj_close, Decimal::from(50));
    }

    #[test]
    fn pit_universe_filters_unlisted_and_delisted_symbols() {
        let u = PointInTimeUniverse::new(vec![
            UniverseMember {
                symbol: "A.SH".to_string(),
                sector: "Tech".to_string(),
                list_ts: 100,
                delist_ts: Some(500),
            },
            UniverseMember {
                symbol: "B.SH".to_string(),
                sector: "Finance".to_string(),
                list_ts: 300,
                delist_ts: None,
            },
        ]);
        assert_eq!(u.active_symbols_at(200), vec!["A.SH"]);
        assert_eq!(u.active_symbols_at(400), vec!["A.SH", "B.SH"]);
        assert_eq!(u.active_symbols_at(600), vec!["B.SH"]);
    }
}
