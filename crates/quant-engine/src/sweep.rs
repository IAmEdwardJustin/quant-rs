use quant_analytics::BacktestReport;
use quant_core::{timestamp_to_date, QuantError, QuantResult};
use quant_data::parse_flexible_timestamp;
use rayon::prelude::*;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::engine::{run_backtest_from_config, BacktestConfig};
use crate::registry::StrategyRegistry;

/// 2D parameter grid sweep specification executed in parallel via `rayon`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridSweepRequest {
    pub base_config: BacktestConfig,
    /// Target strategy ID in `base_config.strategies` (if empty, targets the first enabled strategy).
    #[serde(default)]
    pub strategy_id: String,
    pub param_x_name: String,
    pub param_x_values: Vec<serde_json::Value>,
    pub param_y_name: String,
    pub param_y_values: Vec<serde_json::Value>,
    /// Optimization objective: `"sharpe"` (default), `"total_return"`, or `"calmar"`.
    #[serde(default = "default_objective")]
    pub objective: String,
}

fn default_objective() -> String {
    "sharpe".to_string()
}

/// Single evaluated cell in a 2D parameter sweep heatmap.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridSweepCell {
    pub x_value: serde_json::Value,
    pub y_value: serde_json::Value,
    pub total_return: Decimal,
    pub annualized_return: Decimal,
    pub sharpe_ratio: Decimal,
    pub calmar_ratio: Decimal,
    pub max_drawdown: Decimal,
    pub win_rate: Decimal,
    pub total_trades: usize,
    pub final_equity: Decimal,
}

/// Complete output of a 2D parallel parameter grid sweep.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridSweepResult {
    pub param_x_name: String,
    pub param_y_name: String,
    pub objective: String,
    pub total_runs: usize,
    pub cells: Vec<GridSweepCell>,
    pub best_cell: Option<GridSweepCell>,
}

/// Walk-forward (In-Sample / Out-of-Sample) validation report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalkForwardReport {
    pub split_date: String,
    pub in_sample: BacktestReport,
    pub out_of_sample: BacktestReport,
}

fn score_cell(cell: &GridSweepCell, objective: &str) -> Decimal {
    match objective.to_ascii_lowercase().as_str() {
        "total_return" | "return" => cell.total_return,
        "calmar" | "calmar_ratio" => cell.calmar_ratio,
        _ => cell.sharpe_ratio,
    }
}

/// Execute a 2D parameter grid sweep across CPU cores using `rayon::par_iter()`.
pub fn run_parameter_grid_sweep(
    req: &GridSweepRequest,
    registry: &StrategyRegistry,
) -> QuantResult<GridSweepResult> {
    if req.param_x_values.is_empty() || req.param_y_values.is_empty() {
        return Err(QuantError::ConfigError(
            "param_x_values and param_y_values must both be non-empty".to_string(),
        ));
    }
    if req.param_x_name.trim().is_empty() || req.param_y_name.trim().is_empty() {
        return Err(QuantError::ConfigError(
            "param_x_name and param_y_name must be non-empty".to_string(),
        ));
    }

    let target_idx = if req.strategy_id.trim().is_empty() {
        req.base_config
            .strategies
            .iter()
            .position(|s| s.enabled)
            .ok_or_else(|| QuantError::ConfigError("no enabled strategy in base_config".to_string()))?
    } else {
        req.base_config
            .strategies
            .iter()
            .position(|s| s.id == req.strategy_id)
            .ok_or_else(|| {
                QuantError::ConfigError(format!(
                    "strategy_id '{}' not found in base_config",
                    req.strategy_id
                ))
            })?
    };

    let mut grid_jobs: Vec<(serde_json::Value, serde_json::Value, BacktestConfig)> =
        Vec::with_capacity(req.param_x_values.len() * req.param_y_values.len());

    for x_val in &req.param_x_values {
        for y_val in &req.param_y_values {
            let mut cfg = req.base_config.clone();
            let entry = &mut cfg.strategies[target_idx];
            if !entry.params.is_object() {
                entry.params = serde_json::json!({});
            }
            if let Some(map) = entry.params.as_object_mut() {
                map.insert(req.param_x_name.clone(), x_val.clone());
                map.insert(req.param_y_name.clone(), y_val.clone());
            }
            grid_jobs.push((x_val.clone(), y_val.clone(), cfg));
        }
    }

    let results: Vec<QuantResult<GridSweepCell>> = grid_jobs
        .par_iter()
        .map(|(x_val, y_val, cfg)| {
            let report = run_backtest_from_config(cfg, registry)?;
            let m = report.metrics;
            Ok(GridSweepCell {
                x_value: x_val.clone(),
                y_value: y_val.clone(),
                total_return: m.total_return,
                annualized_return: m.annualized_return,
                sharpe_ratio: m.sharpe_ratio,
                calmar_ratio: m.calmar_ratio,
                max_drawdown: m.max_drawdown,
                win_rate: m.win_rate,
                total_trades: m.total_trades,
                final_equity: m.final_equity,
            })
        })
        .collect();

    let mut cells = Vec::with_capacity(results.len());
    for res in results {
        cells.push(res?);
    }

    let best_cell = cells
        .iter()
        .max_by(|a, b| score_cell(a, &req.objective).cmp(&score_cell(b, &req.objective)))
        .cloned();

    Ok(GridSweepResult {
        param_x_name: req.param_x_name.clone(),
        param_y_name: req.param_y_name.clone(),
        objective: req.objective.clone(),
        total_runs: cells.len(),
        cells,
        best_cell,
    })
}

/// Run an In-Sample / Out-of-Sample walk-forward split backtest strictly without overlap.
///
/// - In-Sample covers `[config.start_date, split_date]` (inclusive).
/// - Out-of-Sample covers `[split_date + 1 day, config.end_date]` (inclusive).
pub fn run_walk_forward(
    config: &BacktestConfig,
    split_date: &str,
    registry: &StrategyRegistry,
) -> QuantResult<WalkForwardReport> {
    let split_ts = parse_flexible_timestamp(split_date)?;
    let next_day_ts = split_ts + 86_400_000;
    let oos_start_str = timestamp_to_date(next_day_ts)
        .map(|d| d.format("%Y-%m-%d").to_string())
        .ok_or_else(|| QuantError::ConfigError(format!("invalid split_date '{split_date}'")))?;

    let mut is_cfg = config.clone();
    is_cfg.end_date = Some(split_date.to_string());

    let mut oos_cfg = config.clone();
    oos_cfg.start_date = Some(oos_start_str);

    // Execute both legs in parallel via rayon::join.
    let (is_res, oos_res) = rayon::join(
        || run_backtest_from_config(&is_cfg, registry),
        || run_backtest_from_config(&oos_cfg, registry),
    );

    Ok(WalkForwardReport {
        split_date: split_date.to_string(),
        in_sample: is_res?,
        out_of_sample: oos_res?,
    })
}
