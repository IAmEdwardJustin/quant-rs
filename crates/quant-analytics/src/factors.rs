use std::collections::{BTreeMap, HashSet};

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Single cross-sectional factor observation for `(date, symbol)`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactorObservation {
    pub date: String,
    pub symbol: String,
    pub factor_value: Decimal,
    /// Realized next-period return (e.g., `0.015` = +1.5%).
    pub forward_return: Decimal,
}

/// Per-date cross-sectional IC / RankIC metrics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyIcPoint {
    pub date: String,
    pub sample_size: usize,
    pub ic: Decimal,
    pub rank_ic: Decimal,
}

/// Performance summary for one quantile bucket (e.g., Q1 = lowest factor, Q5 = highest factor).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuintileBucketStats {
    pub bucket: usize,
    pub label: String,
    pub mean_return: Decimal,
    pub cumulative_return: Decimal,
    pub avg_count: Decimal,
}

/// Complete cross-sectional factor validation report (IC, RankIC, ICIR, Quintile spread, Turnover).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrossSectionalFactorReport {
    pub factor_name: String,
    pub num_periods: usize,
    pub ic_mean: Decimal,
    pub ic_std: Decimal,
    pub ic_ir: Decimal,
    pub rank_ic_mean: Decimal,
    pub rank_ic_ir: Decimal,
    pub long_short_mean_return: Decimal,
    pub long_short_cumulative_return: Decimal,
    pub top_bucket_avg_turnover: Decimal,
    pub quintiles: Vec<QuintileBucketStats>,
    pub ic_series: Vec<DailyIcPoint>,
}

/// Evaluate a cross-sectional alpha factor strictly in `Decimal`.
pub fn evaluate_cross_sectional_factor(
    factor_name: &str,
    observations: &[FactorObservation],
    num_buckets: usize,
) -> CrossSectionalFactorReport {
    let k = num_buckets.clamp(2, 10);
    let mut by_date: BTreeMap<&str, Vec<&FactorObservation>> = BTreeMap::new();
    for obs in observations {
        by_date.entry(obs.date.as_str()).or_default().push(obs);
    }

    let mut ic_series = Vec::new();
    let mut bucket_returns: Vec<Vec<Decimal>> = vec![Vec::new(); k];
    let mut bucket_counts: Vec<usize> = vec![0; k];
    let mut prev_top_set: Option<HashSet<String>> = None;
    let mut turnover_samples: Vec<Decimal> = Vec::new();

    for (date, mut rows) in by_date {
        if rows.len() < k {
            continue;
        }
        let xs: Vec<Decimal> = rows.iter().map(|r| r.factor_value).collect();
        let ys: Vec<Decimal> = rows.iter().map(|r| r.forward_return).collect();
        let ic = pearson_corr(&xs, &ys);
        let rank_ic = pearson_corr(&average_ranks(&xs), &average_ranks(&ys));

        ic_series.push(DailyIcPoint {
            date: date.to_string(),
            sample_size: rows.len(),
            ic: ic.round_dp(6),
            rank_ic: rank_ic.round_dp(6),
        });

        // Sort ascending by factor_value to form Q1 (lowest) .. Qk (highest).
        rows.sort_by(|a, b| a.factor_value.cmp(&b.factor_value));
        let n = rows.len();
        let mut cur_top_set = HashSet::new();

        for b in 0..k {
            let start = b * n / k;
            let end = ((b + 1) * n / k).max(start + 1).min(n);
            let slice = &rows[start..end];
            if slice.is_empty() {
                continue;
            }
            let sum_ret: Decimal = slice.iter().map(|r| r.forward_return).sum();
            let mean_ret = sum_ret / Decimal::from(slice.len() as u64);
            bucket_returns[b].push(mean_ret);
            bucket_counts[b] += slice.len();
            if b + 1 == k {
                for r in slice {
                    cur_top_set.insert(r.symbol.clone());
                }
            }
        }

        if let Some(prev) = &prev_top_set {
            if !cur_top_set.is_empty() {
                let retained = cur_top_set.intersection(prev).count();
                let turnover = Decimal::ONE
                    - (Decimal::from(retained as u64) / Decimal::from(cur_top_set.len() as u64));
                turnover_samples.push(turnover);
            }
        }
        prev_top_set = Some(cur_top_set);
    }

    let num_periods = ic_series.len();
    let ics: Vec<Decimal> = ic_series.iter().map(|p| p.ic).collect();
    let rics: Vec<Decimal> = ic_series.iter().map(|p| p.rank_ic).collect();

    let ic_mean = mean_dec(&ics);
    let ic_std = std_dec(&ics, ic_mean);
    let ic_ir = if ic_std > Decimal::ZERO {
        ic_mean / ic_std
    } else {
        Decimal::ZERO
    };

    let rank_ic_mean = mean_dec(&rics);
    let rank_ic_std = std_dec(&rics, rank_ic_mean);
    let rank_ic_ir = if rank_ic_std > Decimal::ZERO {
        rank_ic_mean / rank_ic_std
    } else {
        Decimal::ZERO
    };

    let mut quintiles = Vec::with_capacity(k);
    for b in 0..k {
        let rets = &bucket_returns[b];
        let m_ret = mean_dec(rets);
        let mut cum = Decimal::ONE;
        for &r in rets {
            cum *= Decimal::ONE + r;
        }
        let avg_cnt = if num_periods > 0 {
            Decimal::from(bucket_counts[b] as u64) / Decimal::from(num_periods as u64)
        } else {
            Decimal::ZERO
        };
        quintiles.push(QuintileBucketStats {
            bucket: b + 1,
            label: format!("Q{}", b + 1),
            mean_return: m_ret.round_dp(6),
            cumulative_return: (cum - Decimal::ONE).round_dp(6),
            avg_count: avg_cnt.round_dp(2),
        });
    }

    // Long-Short: Qk (top) minus Q1 (bottom)
    let mut ls_cum = Decimal::ONE;
    let mut ls_rets = Vec::new();
    let periods_ls = bucket_returns[0].len().min(bucket_returns[k - 1].len());
    for i in 0..periods_ls {
        let r = bucket_returns[k - 1][i] - bucket_returns[0][i];
        ls_rets.push(r);
        ls_cum *= Decimal::ONE + r;
    }

    CrossSectionalFactorReport {
        factor_name: factor_name.to_string(),
        num_periods,
        ic_mean: ic_mean.round_dp(6),
        ic_std: ic_std.round_dp(6),
        ic_ir: ic_ir.round_dp(4),
        rank_ic_mean: rank_ic_mean.round_dp(6),
        rank_ic_ir: rank_ic_ir.round_dp(4),
        long_short_mean_return: mean_dec(&ls_rets).round_dp(6),
        long_short_cumulative_return: (ls_cum - Decimal::ONE).round_dp(6),
        top_bucket_avg_turnover: mean_dec(&turnover_samples).round_dp(4),
        quintiles,
        ic_series,
    }
}

fn mean_dec(vals: &[Decimal]) -> Decimal {
    if vals.is_empty() {
        return Decimal::ZERO;
    }
    let sum: Decimal = vals.iter().copied().sum();
    sum / Decimal::from(vals.len() as u64)
}

fn std_dec(vals: &[Decimal], mean: Decimal) -> Decimal {
    if vals.len() < 2 {
        return Decimal::ZERO;
    }
    let var_sum: Decimal = vals.iter().map(|&v| (v - mean) * (v - mean)).sum();
    let var = var_sum / Decimal::from((vals.len() - 1) as u64);
    decimal_sqrt(var)
}

fn pearson_corr(xs: &[Decimal], ys: &[Decimal]) -> Decimal {
    let n = xs.len().min(ys.len());
    if n < 2 {
        return Decimal::ZERO;
    }
    let mx = mean_dec(&xs[..n]);
    let my = mean_dec(&ys[..n]);
    let mut cov = Decimal::ZERO;
    let mut vx = Decimal::ZERO;
    let mut vy = Decimal::ZERO;
    for i in 0..n {
        let dx = xs[i] - mx;
        let dy = ys[i] - my;
        cov += dx * dy;
        vx += dx * dx;
        vy += dy * dy;
    }
    let denom = decimal_sqrt(vx * vy);
    if denom <= Decimal::ZERO {
        Decimal::ZERO
    } else {
        cov / denom
    }
}

fn average_ranks(vals: &[Decimal]) -> Vec<Decimal> {
    let n = vals.len();
    let mut indexed: Vec<(usize, Decimal)> = vals.iter().copied().enumerate().collect();
    indexed.sort_by(|a, b| a.1.cmp(&b.1));
    let mut ranks = vec![Decimal::ZERO; n];
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n && indexed[j].1 == indexed[i].1 {
            j += 1;
        }
        // Average 1-based rank for ties in [i..j).
        let avg_rank =
            Decimal::from((i + 1 + j) as u64) / Decimal::from(2);
        for k in i..j {
            ranks[indexed[k].0] = avg_rank;
        }
        i = j;
    }
    ranks
}

fn decimal_sqrt(x: Decimal) -> Decimal {
    if x <= Decimal::ZERO {
        return Decimal::ZERO;
    }
    let two = Decimal::from(2);
    let mut guess = if x >= Decimal::ONE { x / two } else { Decimal::ONE };
    for _ in 0..24 {
        if guess.is_zero() {
            return Decimal::ZERO;
        }
        let next = (guess + x / guess) / two;
        if (next - guess).abs() < Decimal::new(1, 10) {
            return next;
        }
        guess = next;
    }
    guess
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;
    fn d(s: &str) -> Decimal { Decimal::from_str(s).unwrap() }

    #[test]
    fn monotonic_factor_produces_positive_ic_and_quintile_spread() {
        let mut obs = Vec::new();
        for dt in ["2025-01-02", "2025-01-03", "2025-01-06"] {
            for i in 1..=10 {
                let fv = Decimal::from(i);
                let ret = Decimal::from(i) * d("0.002") - d("0.008");
                obs.push(FactorObservation {
                    date: dt.to_string(),
                    symbol: format!("S{:02}.SH", i),
                    factor_value: fv,
                    forward_return: ret,
                });
            }
        }
        let rep = evaluate_cross_sectional_factor("momentum_20d", &obs, 5);
        assert_eq!(rep.num_periods, 3);
        assert!(rep.ic_mean > d("0.99"));
        assert!(rep.rank_ic_mean > d("0.99"));
        assert_eq!(rep.quintiles.len(), 5);
        assert!(rep.quintiles[4].mean_return > rep.quintiles[0].mean_return);
        assert!(rep.long_short_cumulative_return > Decimal::ZERO);
    }
}
