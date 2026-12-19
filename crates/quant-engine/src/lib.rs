pub mod engine;
pub mod portfolio_risk;
pub mod registry;
pub mod sizing;
pub mod sweep;
pub mod validation;

pub use portfolio_risk::{compute_risk_parity_rebalance, PortfolioAssetRisk, PortfolioRebalancePlan, PortfolioRiskLimits, RebalanceFrequency, RebalanceTargetRow};

pub use engine::{
    run_backtest_from_config, run_parallel_backtests, BacktestConfig, BacktestEngine,
    StrategyConfigEntry,
};
pub use registry::StrategyRegistry;
pub use sizing::{PortfolioAllocator, PortfolioSizingMode};
pub use sweep::{
    run_parameter_grid_sweep, run_walk_forward, GridSweepCell, GridSweepRequest, GridSweepResult,
    WalkForwardReport,
};
pub use validation::{
    run_monte_carlo, run_rolling_walk_forward, run_slippage_sensitivity, MonteCarloReport,
    RollingFoldSummary, RollingWalkForwardReport, SlippageSensitivityReport, SlippageStressPoint,
};

#[cfg(test)]
mod tests {
    use std::path::Path;

    use rust_decimal::Decimal;

    use super::*;

    fn load_default_cfg() -> BacktestConfig {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let config_path = workspace_root.join("config.toml");
        let mut cfg = BacktestConfig::from_toml_file(&config_path).unwrap();
        cfg.data_dir = workspace_root.join("data").to_string_lossy().to_string();
        cfg
    }

    #[test]
    fn run_multi_strategy_backtest_from_default_config_and_parallel_sweep() {
        let mut cfg = load_default_cfg();
        cfg.benchmark_symbol = Some("600519.SH".to_string());

        let registry = StrategyRegistry::with_builtins();
        let report = run_backtest_from_config(&cfg, &registry).unwrap();

        assert!(!report.equity_curve.is_empty(), "equity curve should be populated");
        assert!(report.metrics.total_trades > 0, "multi-strategy backtest should generate trades");
        assert!(report.metrics.final_equity > Decimal::ZERO);
        assert!(report.metrics.benchmark_return.is_some());
        assert!(report.metrics.alpha.is_some());
        assert!(report.metrics.beta.is_some());
        assert!(!report.monthly_returns.is_empty());
        assert!(!report.strategy_attributions.is_empty());
        assert_eq!(
            report.correlation_matrix.strategy_ids.len(),
            report.strategy_attributions.len()
        );

        let mut cfg2 = cfg.clone();
        cfg2.latency_ms = 200;
        let results = run_parallel_backtests(&[cfg, cfg2], &registry);
        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|r| r.is_ok()));
    }

    #[test]
    fn rayon_2d_grid_sweep_and_walk_forward_validation() {
        let cfg = load_default_cfg();
        let registry = StrategyRegistry::with_builtins();

        let sweep_req = GridSweepRequest {
            base_config: cfg.clone(),
            strategy_id: "stock_ma_600519".to_string(),
            param_x_name: "fast_window".to_string(),
            param_x_values: vec![serde_json::json!(5), serde_json::json!(10)],
            param_y_name: "slow_window".to_string(),
            param_y_values: vec![serde_json::json!(20), serde_json::json!(30)],
            objective: "sharpe".to_string(),
        };
        let sweep_res = run_parameter_grid_sweep(&sweep_req, &registry).unwrap();
        assert_eq!(sweep_res.total_runs, 4);
        assert_eq!(sweep_res.cells.len(), 4);
        assert!(sweep_res.best_cell.is_some());

        let wf = run_walk_forward(&cfg, "2025-07-01", &registry).unwrap();
        assert!(!wf.in_sample.equity_curve.is_empty());
        assert!(!wf.out_of_sample.equity_curve.is_empty());
        assert!(wf.in_sample.equity_curve.last().unwrap().date.as_str() <= "2025-07-01");
        assert!(wf.out_of_sample.equity_curve.first().unwrap().date.as_str() > "2025-07-01");
    }

    #[test]
    fn rolling_wf_monte_carlo_and_slippage_stress_tests() {
        let cfg = load_default_cfg();
        let registry = StrategyRegistry::with_builtins();

        let rolling = run_rolling_walk_forward(&cfg, 3, &registry).unwrap();
        assert_eq!(rolling.num_folds, 3);
        assert_eq!(rolling.folds.len(), 3);

        let report = run_backtest_from_config(&cfg, &registry).unwrap();
        let mc = run_monte_carlo(cfg.broker.initial_capital, &report.fills, 200);
        assert_eq!(mc.iterations, 200);
        assert!(mc.closing_trades > 0);
        assert!(mc.p05_return <= mc.p50_return && mc.p50_return <= mc.p95_return);

        let stress = run_slippage_sensitivity(&cfg, &[], &registry).unwrap();
        assert_eq!(stress.points.len(), 5);
    }
}
