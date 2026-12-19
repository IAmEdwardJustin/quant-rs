pub mod factors;
pub use factors::{evaluate_cross_sectional_factor, CrossSectionalFactorReport, DailyIcPoint, FactorObservation, QuintileBucketStats};

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use quant_core::{
    timestamp_to_date, Account, Fill, Order, Position, QuantError, QuantResult, Timestamp,
};
use rust_decimal::{Decimal, MathematicalOps};
use serde::{Deserialize, Serialize};

/// Single daily snapshot on the equity and underwater drawdown curve.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EquityPoint {
    pub timestamp: Timestamp,
    pub date: String,
    pub equity: Decimal,
    pub cash: Decimal,
    pub margin_used: Decimal,
    /// Underwater drawdown as a negative (or zero) ratio, e.g., `-0.085` for -8.5%.
    pub drawdown_pct: Decimal,
}

/// Monthly return aggregation entry (`YYYY-MM` -> return ratio).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonthlyReturn {
    pub year_month: String,
    pub return_pct: Decimal,
}

/// Per-strategy PnL and trade execution attribution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrategyAttribution {
    pub strategy_id: String,
    pub total_fills: usize,
    pub closing_trades: usize,
    pub win_rate: Decimal,
    pub realized_pnl: Decimal,
    pub total_commission: Decimal,
    pub total_stamp_duty: Decimal,
    pub net_pnl: Decimal,
}

/// Pairwise Pearson correlation matrix of per-strategy daily realized PnL.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CorrelationMatrix {
    pub strategy_ids: Vec<String>,
    pub matrix: Vec<Vec<Decimal>>,
}

/// Core backtest performance KPIs computed strictly with `Decimal`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerformanceMetrics {
    pub initial_capital: Decimal,
    pub final_equity: Decimal,
    pub total_return: Decimal,
    pub annualized_return: Decimal,
    pub sharpe_ratio: Decimal,
    pub calmar_ratio: Decimal,
    /// Maximum drawdown as a non-negative ratio (e.g., `0.1234` = 12.34%).
    pub max_drawdown: Decimal,
    pub win_rate: Decimal,
    pub profit_loss_ratio: Decimal,
    pub total_trades: usize,
    pub closing_trades: usize,
    pub total_commission: Decimal,
    pub total_stamp_duty: Decimal,
    #[serde(default)]
    pub benchmark_return: Option<Decimal>,
    #[serde(default)]
    pub excess_return: Option<Decimal>,
    #[serde(default)]
    pub alpha: Option<Decimal>,
    #[serde(default)]
    pub beta: Option<Decimal>,
    #[serde(default)]
    pub information_ratio: Option<Decimal>,
}

/// Full structured output of a completed backtest run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BacktestReport {
    pub metrics: PerformanceMetrics,
    pub equity_curve: Vec<EquityPoint>,
    pub orders: Vec<Order>,
    pub fills: Vec<Fill>,
    pub positions: Vec<Position>,
    pub account: Account,
    #[serde(default)]
    pub monthly_returns: Vec<MonthlyReturn>,
    #[serde(default)]
    pub strategy_attributions: Vec<StrategyAttribution>,
    #[serde(default)]
    pub correlation_matrix: CorrelationMatrix,
}

/// Compute `PerformanceMetrics` without a benchmark series.
pub fn calculate_metrics(
    initial_capital: Decimal,
    equity_curve: &mut [EquityPoint],
    fills: &[Fill],
    account: &Account,
) -> PerformanceMetrics {
    calculate_metrics_with_benchmark(initial_capital, equity_curve, fills, account, None)
}

/// Compute `PerformanceMetrics` (including Calmar, Benchmark Return, Excess Return, Alpha, Beta,
/// and Information Ratio when `benchmark_prices` is provided) and populate `drawdown_pct`.
pub fn calculate_metrics_with_benchmark(
    initial_capital: Decimal,
    equity_curve: &mut [EquityPoint],
    fills: &[Fill],
    account: &Account,
    benchmark_prices: Option<&BTreeMap<String, Decimal>>,
) -> PerformanceMetrics {
    let final_equity = equity_curve
        .last()
        .map(|p| p.equity)
        .unwrap_or(account.total_equity);

    let total_return = if initial_capital > Decimal::ZERO {
        ((final_equity - initial_capital) / initial_capital).round_dp(6)
    } else {
        Decimal::ZERO
    };

    // Peak tracking & underwater drawdown.
    let mut peak = initial_capital;
    let mut max_dd = Decimal::ZERO;
    for pt in equity_curve.iter_mut() {
        if pt.equity > peak {
            peak = pt.equity;
        }
        if peak > Decimal::ZERO {
            let dd = (pt.equity - peak) / peak; // <= 0
            pt.drawdown_pct = dd.round_dp(6);
            let mag = -dd;
            if mag > max_dd {
                max_dd = mag;
            }
        } else {
            pt.drawdown_pct = Decimal::ZERO;
        }
    }

    // Daily returns for Sharpe ratio, annualized return, and benchmark comparison.
    let mut daily_returns: Vec<Decimal> = Vec::new();
    let mut daily_dates: Vec<String> = Vec::new();
    let mut prev_eq = initial_capital;
    for pt in equity_curve.iter() {
        if prev_eq > Decimal::ZERO {
            daily_returns.push((pt.equity - prev_eq) / prev_eq);
            daily_dates.push(pt.date.clone());
        }
        prev_eq = pt.equity;
    }

    let trading_days = Decimal::from(daily_returns.len().max(1) as u64);
    let annual_factor = Decimal::from(252);

    let annualized_return = if initial_capital > Decimal::ZERO && final_equity > Decimal::ZERO {
        let ratio = final_equity / initial_capital;
        let exp = annual_factor / trading_days;
        ratio
            .checked_powd(exp)
            .map(|v| (v - Decimal::ONE).round_dp(6))
            .unwrap_or(total_return)
    } else {
        total_return
    };

    let sharpe_ratio = if daily_returns.len() >= 2 {
        let n = Decimal::from(daily_returns.len() as u64);
        let mean = daily_returns.iter().copied().sum::<Decimal>() / n;
        let variance = daily_returns
            .iter()
            .map(|r| {
                let diff = *r - mean;
                diff * diff
            })
            .sum::<Decimal>()
            / Decimal::from((daily_returns.len() - 1) as u64);

        match (variance.sqrt(), annual_factor.sqrt()) {
            (Some(std_dev), Some(sqrt_252)) if std_dev > Decimal::ZERO => {
                ((mean / std_dev) * sqrt_252).round_dp(4)
            }
            _ => Decimal::ZERO,
        }
    } else {
        Decimal::ZERO
    };

    let calmar_ratio = if max_dd > Decimal::ZERO {
        (annualized_return / max_dd).round_dp(4)
    } else {
        Decimal::ZERO
    };

    // Benchmark metrics: benchmark_return, excess_return, beta, alpha, information_ratio.
    let (benchmark_return, excess_return, alpha, beta, information_ratio) =
        if let Some(bm_map) = benchmark_prices {
            compute_benchmark_stats(
                total_return,
                &daily_dates,
                &daily_returns,
                bm_map,
                annual_factor,
            )
        } else {
            (None, None, None, None, None)
        };

    // Win rate and profit/loss ratio from closing fills (fills with realized_pnl != 0).
    let mut wins: usize = 0;
    let mut losses: usize = 0;
    let mut gross_win = Decimal::ZERO;
    let mut gross_loss = Decimal::ZERO;

    for f in fills {
        if f.realized_pnl > Decimal::ZERO {
            wins += 1;
            gross_win += f.realized_pnl;
        } else if f.realized_pnl < Decimal::ZERO {
            losses += 1;
            gross_loss += -f.realized_pnl;
        }
    }

    let closing_trades = wins + losses;
    let win_rate = if closing_trades > 0 {
        (Decimal::from(wins as u64) / Decimal::from(closing_trades as u64)).round_dp(4)
    } else {
        Decimal::ZERO
    };

    let profit_loss_ratio = if wins > 0 && losses > 0 && gross_loss > Decimal::ZERO {
        let avg_win = gross_win / Decimal::from(wins as u64);
        let avg_loss = gross_loss / Decimal::from(losses as u64);
        if avg_loss > Decimal::ZERO {
            (avg_win / avg_loss).round_dp(4)
        } else {
            Decimal::ZERO
        }
    } else {
        Decimal::ZERO
    };

    PerformanceMetrics {
        initial_capital,
        final_equity: final_equity.round_dp(2),
        total_return,
        annualized_return,
        sharpe_ratio,
        calmar_ratio,
        max_drawdown: max_dd.round_dp(6),
        win_rate,
        profit_loss_ratio,
        total_trades: fills.len(),
        closing_trades,
        total_commission: account.total_commission.round_dp(2),
        total_stamp_duty: account.total_stamp_duty.round_dp(2),
        benchmark_return,
        excess_return,
        alpha,
        beta,
        information_ratio,
    }
}

fn compute_benchmark_stats(
    total_return: Decimal,
    daily_dates: &[String],
    daily_returns: &[Decimal],
    bm_map: &BTreeMap<String, Decimal>,
    annual_factor: Decimal,
) -> (
    Option<Decimal>,
    Option<Decimal>,
    Option<Decimal>,
    Option<Decimal>,
    Option<Decimal>,
) {
    let mut aligned_strat: Vec<Decimal> = Vec::new();
    let mut aligned_bm: Vec<Decimal> = Vec::new();
    let mut first_bm: Option<Decimal> = None;
    let mut last_bm: Option<Decimal> = None;
    let mut prev_bm: Option<Decimal> = None;

    for (date, s_ret) in daily_dates.iter().zip(daily_returns.iter()) {
        if let Some(&px) = bm_map.get(date) {
            if px > Decimal::ZERO {
                if first_bm.is_none() {
                    first_bm = Some(px);
                }
                last_bm = Some(px);
                if let Some(p_prev) = prev_bm {
                    if p_prev > Decimal::ZERO {
                        aligned_strat.push(*s_ret);
                        aligned_bm.push((px - p_prev) / p_prev);
                    }
                }
                prev_bm = Some(px);
            }
        }
    }

    let (bm_ret, exc_ret) = match (first_bm, last_bm) {
        (Some(f), Some(l)) if f > Decimal::ZERO => {
            let br = ((l - f) / f).round_dp(6);
            (Some(br), Some((total_return - br).round_dp(6)))
        }
        _ => (None, None),
    };

    if aligned_strat.len() < 2 {
        return (bm_ret, exc_ret, None, None, None);
    }

    let n = Decimal::from(aligned_strat.len() as u64);
    let denom = Decimal::from((aligned_strat.len() - 1) as u64);
    let mean_s = aligned_strat.iter().copied().sum::<Decimal>() / n;
    let mean_b = aligned_bm.iter().copied().sum::<Decimal>() / n;

    let mut cov = Decimal::ZERO;
    let mut var_b = Decimal::ZERO;
    for (s, b) in aligned_strat.iter().zip(aligned_bm.iter()) {
        let ds = *s - mean_s;
        let db = *b - mean_b;
        cov += ds * db;
        var_b += db * db;
    }
    cov /= denom;
    var_b /= denom;

    let beta_val = if var_b > Decimal::ZERO {
        Some((cov / var_b).round_dp(4))
    } else {
        None
    };

    let alpha_val = beta_val.map(|b| ((mean_s - b * mean_b) * annual_factor).round_dp(6));

    // Information ratio = annualized mean(active_return) / std(active_return).
    let active: Vec<Decimal> = aligned_strat
        .iter()
        .zip(aligned_bm.iter())
        .map(|(s, b)| *s - *b)
        .collect();
    let mean_act = active.iter().copied().sum::<Decimal>() / n;
    let var_act = active
        .iter()
        .map(|a| {
            let d = *a - mean_act;
            d * d
        })
        .sum::<Decimal>()
        / denom;

    let ir_val = match (var_act.sqrt(), annual_factor.sqrt()) {
        (Some(std_act), Some(sqrt_252)) if std_act > Decimal::ZERO => {
            Some(((mean_act / std_act) * sqrt_252).round_dp(4))
        }
        _ => None,
    };

    (bm_ret, exc_ret, alpha_val, beta_val, ir_val)
}

/// Aggregate monthly returns (`YYYY-MM`) strictly in `Decimal`.
pub fn calculate_monthly_returns(
    initial_capital: Decimal,
    equity_curve: &[EquityPoint],
) -> Vec<MonthlyReturn> {
    if equity_curve.is_empty() || initial_capital <= Decimal::ZERO {
        return Vec::new();
    }

    let mut month_end_equity: BTreeMap<String, Decimal> = BTreeMap::new();
    for pt in equity_curve {
        if pt.date.len() >= 7 {
            let ym = pt.date[..7].to_string();
            month_end_equity.insert(ym, pt.equity);
        }
    }

    let mut out = Vec::with_capacity(month_end_equity.len());
    let mut prev_eq = initial_capital;
    for (ym, end_eq) in month_end_equity {
        let ret = if prev_eq > Decimal::ZERO {
            ((end_eq - prev_eq) / prev_eq).round_dp(6)
        } else {
            Decimal::ZERO
        };
        out.push(MonthlyReturn {
            year_month: ym,
            return_pct: ret,
        });
        prev_eq = end_eq;
    }
    out
}

/// Compute per-strategy attribution metrics from fills.
pub fn calculate_strategy_attributions(fills: &[Fill]) -> Vec<StrategyAttribution> {
    struct Acc {
        total_fills: usize,
        wins: usize,
        losses: usize,
        realized_pnl: Decimal,
        total_commission: Decimal,
        total_stamp_duty: Decimal,
    }

    let mut by_strat: BTreeMap<String, Acc> = BTreeMap::new();
    for f in fills {
        let entry = by_strat.entry(f.strategy_id.clone()).or_insert(Acc {
            total_fills: 0,
            wins: 0,
            losses: 0,
            realized_pnl: Decimal::ZERO,
            total_commission: Decimal::ZERO,
            total_stamp_duty: Decimal::ZERO,
        });
        entry.total_fills += 1;
        if f.realized_pnl > Decimal::ZERO {
            entry.wins += 1;
        } else if f.realized_pnl < Decimal::ZERO {
            entry.losses += 1;
        }
        entry.realized_pnl += f.realized_pnl;
        entry.total_commission += f.commission;
        entry.total_stamp_duty += f.stamp_duty;
    }

    by_strat
        .into_iter()
        .map(|(strategy_id, acc)| {
            let closing_trades = acc.wins + acc.losses;
            let win_rate = if closing_trades > 0 {
                (Decimal::from(acc.wins as u64) / Decimal::from(closing_trades as u64)).round_dp(4)
            } else {
                Decimal::ZERO
            };
            let net_pnl = acc.realized_pnl - acc.total_commission - acc.total_stamp_duty;
            StrategyAttribution {
                strategy_id,
                total_fills: acc.total_fills,
                closing_trades,
                win_rate,
                realized_pnl: acc.realized_pnl.round_dp(2),
                total_commission: acc.total_commission.round_dp(2),
                total_stamp_duty: acc.total_stamp_duty.round_dp(2),
                net_pnl: net_pnl.round_dp(2),
            }
        })
        .collect()
}

/// Compute Pearson correlation matrix of per-strategy daily realized PnL.
pub fn calculate_strategy_correlation(
    fills: &[Fill],
    equity_curve: &[EquityPoint],
) -> CorrelationMatrix {
    let mut strat_set: BTreeSet<String> = BTreeSet::new();
    let mut daily_pnl: BTreeMap<(String, String), Decimal> = BTreeMap::new();

    for f in fills {
        strat_set.insert(f.strategy_id.clone());
        let date = timestamp_to_date(f.timestamp)
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        if !date.is_empty() {
            *daily_pnl
                .entry((f.strategy_id.clone(), date))
                .or_insert(Decimal::ZERO) += f.realized_pnl - f.commission - f.stamp_duty;
        }
    }

    let strategy_ids: Vec<String> = strat_set.into_iter().collect();
    let n_strats = strategy_ids.len();
    if n_strats == 0 {
        return CorrelationMatrix::default();
    }

    let dates: Vec<String> = equity_curve.iter().map(|p| p.date.clone()).collect();
    let series: Vec<Vec<Decimal>> = strategy_ids
        .iter()
        .map(|sid| {
            dates
                .iter()
                .map(|d| {
                    daily_pnl
                        .get(&(sid.clone(), d.clone()))
                        .copied()
                        .unwrap_or(Decimal::ZERO)
                })
                .collect()
        })
        .collect();

    let mut matrix = vec![vec![Decimal::ZERO; n_strats]; n_strats];
    for i in 0..n_strats {
        for j in 0..n_strats {
            if i == j {
                matrix[i][j] = Decimal::ONE;
            } else {
                matrix[i][j] = pearson_corr(&series[i], &series[j]);
            }
        }
    }

    CorrelationMatrix {
        strategy_ids,
        matrix,
    }
}

fn pearson_corr(xs: &[Decimal], ys: &[Decimal]) -> Decimal {
    let len = xs.len().min(ys.len());
    if len < 2 {
        return Decimal::ZERO;
    }
    let n = Decimal::from(len as u64);
    let mean_x = xs.iter().take(len).copied().sum::<Decimal>() / n;
    let mean_y = ys.iter().take(len).copied().sum::<Decimal>() / n;

    let mut num = Decimal::ZERO;
    let mut sum_x2 = Decimal::ZERO;
    let mut sum_y2 = Decimal::ZERO;
    for (x, y) in xs.iter().zip(ys.iter()).take(len) {
        let dx = *x - mean_x;
        let dy = *y - mean_y;
        num += dx * dy;
        sum_x2 += dx * dx;
        sum_y2 += dy * dy;
    }

    match (sum_x2.sqrt(), sum_y2.sqrt()) {
        (Some(sx), Some(sy)) if sx > Decimal::ZERO && sy > Decimal::ZERO => {
            (num / (sx * sy)).round_dp(4)
        }
        _ => Decimal::ZERO,
    }
}

/// Export fills blotter to CSV.
pub fn export_fills_csv(path: &Path, fills: &[Fill]) -> QuantResult<()> {
    let mut wtr = csv::Writer::from_path(path)
        .map_err(|e| QuantError::DataError(format!("open fills csv failed: {e}")))?;
    for fill in fills {
        wtr.serialize(fill)
            .map_err(|e| QuantError::DataError(format!("serialize fill failed: {e}")))?;
    }
    wtr.flush()
        .map_err(|e| QuantError::DataError(format!("flush fills csv failed: {e}")))?;
    Ok(())
}

/// Export equity curve to CSV.
pub fn export_equity_csv(path: &Path, curve: &[EquityPoint]) -> QuantResult<()> {
    let mut wtr = csv::Writer::from_path(path)
        .map_err(|e| QuantError::DataError(format!("open equity csv failed: {e}")))?;
    for pt in curve {
        wtr.serialize(pt)
            .map_err(|e| QuantError::DataError(format!("serialize equity point failed: {e}")))?;
    }
    wtr.flush()
        .map_err(|e| QuantError::DataError(format!("flush equity csv failed: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;
    use quant_core::{Offset, Side};

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn sample_equity_curve() -> Vec<EquityPoint> {
        // 2025-01-02, 2025-01-03, 2025-02-03, 2025-02-04 (UTC midnight ms)
        vec![
            EquityPoint {
                timestamp: 1_735_776_000_000,
                date: "2025-01-02".to_string(),
                equity: d("102000"),
                cash: d("102000"),
                margin_used: d("0"),
                drawdown_pct: d("0"),
            },
            EquityPoint {
                timestamp: 1_735_862_400_000,
                date: "2025-01-03".to_string(),
                equity: d("100000"),
                cash: d("100000"),
                margin_used: d("0"),
                drawdown_pct: d("0"),
            },
            EquityPoint {
                timestamp: 1_738_540_800_000,
                date: "2025-02-03".to_string(),
                equity: d("106000"),
                cash: d("106000"),
                margin_used: d("0"),
                drawdown_pct: d("0"),
            },
            EquityPoint {
                timestamp: 1_738_627_200_000,
                date: "2025-02-04".to_string(),
                equity: d("110000"),
                cash: d("110000"),
                margin_used: d("0"),
                drawdown_pct: d("0"),
            },
        ]
    }

    #[test]
    fn benchmark_alpha_beta_calmar_monthly_and_attribution() {
        let mut curve = sample_equity_curve();
        let mut bm = BTreeMap::new();
        bm.insert("2025-01-02".to_string(), d("100"));
        bm.insert("2025-01-03".to_string(), d("99"));
        bm.insert("2025-02-03".to_string(), d("102"));
        bm.insert("2025-02-04".to_string(), d("104"));

        let fills = vec![
            Fill {
                fill_id: 1,
                order_id: 1,
                strategy_id: "strat_a".to_string(),
                symbol: "600519.SH".to_string(),
                side: Side::Sell,
                offset: Offset::None,
                price: d("100"),
                quantity: d("100"),
                commission: d("10"),
                stamp_duty: d("5"),
                slippage: d("0"),
                realized_pnl: d("6000"),
                timestamp: 1_735_776_000_000,
            },
            Fill {
                fill_id: 2,
                order_id: 2,
                strategy_id: "strat_b".to_string(),
                symbol: "IF2506.CFFEX".to_string(),
                side: Side::Sell,
                offset: Offset::Close,
                price: d("4000"),
                quantity: d("1"),
                commission: d("20"),
                stamp_duty: d("0"),
                slippage: d("0"),
                realized_pnl: d("-2000"),
                timestamp: 1_735_862_400_000,
            },
            Fill {
                fill_id: 3,
                order_id: 3,
                strategy_id: "strat_a".to_string(),
                symbol: "600519.SH".to_string(),
                side: Side::Sell,
                offset: Offset::None,
                price: d("110"),
                quantity: d("100"),
                commission: d("10"),
                stamp_duty: d("5"),
                slippage: d("0"),
                realized_pnl: d("6000"),
                timestamp: 1_738_627_200_000,
            },
        ];

        let account = Account::new(d("100000"));
        let metrics = calculate_metrics_with_benchmark(
            d("100000"),
            &mut curve,
            &fills,
            &account,
            Some(&bm),
        );

        assert_eq!(metrics.total_return, d("0.1"));
        assert!(metrics.calmar_ratio > d("0"));
        assert_eq!(metrics.benchmark_return, Some(d("0.04")));
        assert_eq!(metrics.excess_return, Some(d("0.06")));
        assert!(metrics.beta.is_some());
        assert!(metrics.alpha.is_some());
        assert!(metrics.information_ratio.is_some());

        let monthly = calculate_monthly_returns(d("100000"), &curve);
        assert_eq!(monthly.len(), 2);
        assert_eq!(monthly[0].year_month, "2025-01");
        assert_eq!(monthly[0].return_pct, d("0"));
        assert_eq!(monthly[1].year_month, "2025-02");
        assert_eq!(monthly[1].return_pct, d("0.1"));

        let attrs = calculate_strategy_attributions(&fills);
        assert_eq!(attrs.len(), 2);
        assert_eq!(attrs[0].strategy_id, "strat_a");
        assert_eq!(attrs[0].realized_pnl, d("12000"));
        assert_eq!(attrs[0].win_rate, d("1"));
        assert_eq!(attrs[1].strategy_id, "strat_b");
        assert_eq!(attrs[1].realized_pnl, d("-2000"));

        let corr = calculate_strategy_correlation(&fills, &curve);
        assert_eq!(corr.strategy_ids, vec!["strat_a", "strat_b"]);
        assert_eq!(corr.matrix[0][0], d("1"));
        assert_eq!(corr.matrix[1][1], d("1"));
    }
}
