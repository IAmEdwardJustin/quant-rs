use std::path::Path;

use quant_analytics::BacktestReport;
use quant_core::{timestamp_to_date, Fill, QuantError, QuantResult};
use quant_data::load_bars_from_csv;
use rayon::prelude::*;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::engine::{run_backtest_from_config, BacktestConfig};
use crate::registry::StrategyRegistry;

/// Single fold result inside a Rolling Walk-Forward validation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RollingFoldSummary {
    pub fold: usize,
    pub is_start: String,
    pub is_end: String,
    pub oos_start: String,
    pub oos_end: String,
    pub is_return: Decimal,
    pub oos_return: Decimal,
    pub is_sharpe: Decimal,
    pub oos_sharpe: Decimal,
    pub oos_max_drawdown: Decimal,
    pub oos_trades: usize,
}

/// Multi-fold Rolling Walk-Forward validation report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RollingWalkForwardReport {
    pub num_folds: usize,
    pub folds: Vec<RollingFoldSummary>,
    pub avg_is_return: Decimal,
    pub avg_oos_return: Decimal,
    pub avg_oos_sharpe: Decimal,
    pub worst_oos_drawdown: Decimal,
}

/// Monte Carlo trade-sequence resampling stress test result (strictly `Decimal`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonteCarloReport {
    pub iterations: usize,
    pub closing_trades: usize,
    pub p05_return: Decimal,
    pub p50_return: Decimal,
    pub p95_return: Decimal,
    pub p95_max_drawdown: Decimal,
    pub p99_max_drawdown: Decimal,
    pub prob_of_profit: Decimal,
}

/// Single point on a slippage stress sensitivity curve.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlippageStressPoint {
    pub multiplier: Decimal,
    pub slippage_bps: Decimal,
    pub total_return: Decimal,
    pub sharpe_ratio: Decimal,
    pub calmar_ratio: Decimal,
    pub max_drawdown: Decimal,
    pub total_trades: usize,
    pub final_equity: Decimal,
}

/// Slippage & execution friction sensitivity report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlippageSensitivityReport {
    pub base_slippage_bps: Decimal,
    pub points: Vec<SlippageStressPoint>,
}

/// Execute multi-fold Rolling Walk-Forward validation in parallel via `rayon`.
pub fn run_rolling_walk_forward(
    config: &BacktestConfig,
    num_folds: usize,
    registry: &StrategyRegistry,
) -> QuantResult<RollingWalkForwardReport> {
    let folds_n = num_folds.clamp(2, 6);
    let data_dir = Path::new(&config.data_dir);
    let ref_sym = config
        .symbols
        .first()
        .cloned()
        .unwrap_or_else(|| "600519.SH".to_string());
    let bars = load_bars_from_csv(&data_dir.join(format!("{ref_sym}.csv")))?;
    if bars.len() < folds_n * 20 {
        return Err(QuantError::ConfigError(format!(
            "insufficient bars ({}) for {} rolling folds",
            bars.len(),
            folds_n
        )));
    }

    let dates: Vec<String> = bars
        .iter()
        .filter_map(|b| timestamp_to_date(b.timestamp).map(|d| d.format("%Y-%m-%d").to_string()))
        .collect();

    // Divide timeline into (folds_n + 1) equal segments:
    // Fold k uses segments [k .. k+1] as IS (or expanding [0 .. k+1]) and [k+1 .. k+2] as OOS.
    let seg_len = dates.len() / (folds_n + 1);
    let mut specs = Vec::with_capacity(folds_n);
    for k in 0..folds_n {
        let is_start_idx = k * seg_len;
        let is_end_idx = ((k + 1) * seg_len).saturating_sub(1);
        let oos_start_idx = (k + 1) * seg_len;
        let oos_end_idx = if k + 1 == folds_n {
            dates.len() - 1
        } else {
            ((k + 2) * seg_len).saturating_sub(1)
        };

        specs.push((
            k + 1,
            dates[is_start_idx].clone(),
            dates[is_end_idx].clone(),
            dates[oos_start_idx].clone(),
            dates[oos_end_idx].clone(),
        ));
    }

    let fold_results: Vec<QuantResult<RollingFoldSummary>> = specs
        .par_iter()
        .map(|(fold, is_s, is_e, oos_s, oos_e)| {
            let mut is_cfg = config.clone();
            is_cfg.start_date = Some(is_s.clone());
            is_cfg.end_date = Some(is_e.clone());

            let mut oos_cfg = config.clone();
            oos_cfg.start_date = Some(oos_s.clone());
            oos_cfg.end_date = Some(oos_e.clone());

            let (is_rep, oos_rep) = rayon::join(
                || run_backtest_from_config(&is_cfg, registry),
                || run_backtest_from_config(&oos_cfg, registry),
            );
            let is_r = is_rep?;
            let oos_r = oos_rep?;

            Ok(RollingFoldSummary {
                fold: *fold,
                is_start: is_s.clone(),
                is_end: is_e.clone(),
                oos_start: oos_s.clone(),
                oos_end: oos_e.clone(),
                is_return: is_r.metrics.total_return,
                oos_return: oos_r.metrics.total_return,
                is_sharpe: is_r.metrics.sharpe_ratio,
                oos_sharpe: oos_r.metrics.sharpe_ratio,
                oos_max_drawdown: oos_r.metrics.max_drawdown,
                oos_trades: oos_r.metrics.total_trades,
            })
        })
        .collect();

    let mut folds = Vec::with_capacity(fold_results.len());
    for r in fold_results {
        folds.push(r?);
    }

    let n = Decimal::from(folds.len().max(1) as u64);
    let avg_is_return = (folds.iter().map(|f| f.is_return).sum::<Decimal>() / n).round_dp(6);
    let avg_oos_return = (folds.iter().map(|f| f.oos_return).sum::<Decimal>() / n).round_dp(6);
    let avg_oos_sharpe = (folds.iter().map(|f| f.oos_sharpe).sum::<Decimal>() / n).round_dp(4);
    let worst_oos_drawdown = folds
        .iter()
        .map(|f| f.oos_max_drawdown)
        .max()
        .unwrap_or(Decimal::ZERO)
        .round_dp(6);

    Ok(RollingWalkForwardReport {
        num_folds: folds.len(),
        folds,
        avg_is_return,
        avg_oos_return,
        avg_oos_sharpe,
        worst_oos_drawdown,
    })
}

/// Deterministic XorShift64 PRNG for reproducible Monte Carlo permutations.
#[inline]
fn xorshift64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

/// Run Monte Carlo trade-sequence resampling (Bootstrap / Shuffle) strictly in `Decimal` via `rayon`.
pub fn run_monte_carlo(
    initial_capital: Decimal,
    fills: &[Fill],
    iterations: usize,
) -> MonteCarloReport {
    let trade_pnls: Vec<Decimal> = fills
        .iter()
        .filter(|f| f.realized_pnl != Decimal::ZERO)
        .map(|f| f.realized_pnl - f.commission - f.stamp_duty)
        .collect();

    let n_trades = trade_pnls.len();
    let iters = iterations.clamp(50, 5000);

    if n_trades == 0 || initial_capital <= Decimal::ZERO {
        return MonteCarloReport {
            iterations: iters,
            closing_trades: 0,
            p05_return: Decimal::ZERO,
            p50_return: Decimal::ZERO,
            p95_return: Decimal::ZERO,
            p95_max_drawdown: Decimal::ZERO,
            p99_max_drawdown: Decimal::ZERO,
            prob_of_profit: Decimal::ZERO,
        };
    }

    let outcomes: Vec<(Decimal, Decimal)> = (0..iters)
        .into_par_iter()
        .map(|seed_idx| {
            let mut rng = 0x9E37_79B9_7F4A_7C15u64 ^ ((seed_idx as u64 + 1).wrapping_mul(0xBF58_476D_1CE4_E5B9));
            let mut eq = initial_capital;
            let mut peak = initial_capital;
            let mut max_dd = Decimal::ZERO;

            // Bootstrap resampling with replacement so return distribution reflects variance.
            for _ in 0..n_trades {
                let pick = (xorshift64(&mut rng) as usize) % n_trades;
                eq += trade_pnls[pick];
                if eq > peak {
                    peak = eq;
                }
                if peak > Decimal::ZERO {
                    let dd = (peak - eq) / peak;
                    if dd > max_dd {
                        max_dd = dd;
                    }
                }
            }

            let ret = (eq - initial_capital) / initial_capital;
            (ret, max_dd)
        })
        .collect();

    let mut rets: Vec<Decimal> = outcomes.iter().map(|o| o.0).collect();
    let mut dds: Vec<Decimal> = outcomes.iter().map(|o| o.1).collect();
    rets.sort();
    dds.sort();

    let pct = |sorted: &[Decimal], p: usize| -> Decimal {
        let idx = ((sorted.len() - 1) * p) / 100;
        sorted[idx].round_dp(6)
    };

    let profitable = rets.iter().filter(|r| **r > Decimal::ZERO).count();
    let prob_of_profit = (Decimal::from(profitable as u64) / Decimal::from(iters as u64)).round_dp(4);

    MonteCarloReport {
        iterations: iters,
        closing_trades: n_trades,
        p05_return: pct(&rets, 5),
        p50_return: pct(&rets, 50),
        p95_return: pct(&rets, 95),
        p95_max_drawdown: pct(&dds, 95),
        p99_max_drawdown: pct(&dds, 99),
        prob_of_profit,
    }
}

/// Run slippage sensitivity stress test across multipliers `[0, 1, 2, 3, 5]` in parallel via `rayon`.
pub fn run_slippage_sensitivity(
    config: &BacktestConfig,
    multipliers: &[Decimal],
    registry: &StrategyRegistry,
) -> QuantResult<SlippageSensitivityReport> {
    let base_bps = config.broker.slippage_bps;
    let mults: Vec<Decimal> = if multipliers.is_empty() {
        vec![
            Decimal::from(0),
            Decimal::from(1),
            Decimal::from(2),
            Decimal::from(3),
            Decimal::from(5),
        ]
    } else {
        multipliers.to_vec()
    };

    let results: Vec<QuantResult<SlippageStressPoint>> = mults
        .par_iter()
        .map(|&m| {
            let mut cfg = config.clone();
            let bps = (base_bps * m).round_dp(4);
            cfg.broker.slippage_bps = bps;
            let rep: BacktestReport = run_backtest_from_config(&cfg, registry)?;
            Ok(SlippageStressPoint {
                multiplier: m,
                slippage_bps: bps,
                total_return: rep.metrics.total_return,
                sharpe_ratio: rep.metrics.sharpe_ratio,
                calmar_ratio: rep.metrics.calmar_ratio,
                max_drawdown: rep.metrics.max_drawdown,
                total_trades: rep.metrics.total_trades,
                final_equity: rep.metrics.final_equity,
            })
        })
        .collect();

    let mut points = Vec::with_capacity(results.len());
    for r in results {
        points.push(r?);
    }

    Ok(SlippageSensitivityReport {
        base_slippage_bps: base_bps,
        points,
    })
}
