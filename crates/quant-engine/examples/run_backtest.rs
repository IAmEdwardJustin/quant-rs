use std::path::Path;

use quant_engine::{run_backtest_from_config, BacktestConfig, StrategyRegistry};

fn main() {
    let config_path = Path::new("config.toml");
    let cfg = BacktestConfig::from_toml_file(config_path)
        .expect("failed to load config.toml from workspace root");
    let registry = StrategyRegistry::with_builtins();

    let report = run_backtest_from_config(&cfg, &registry).expect("backtest failed");
    let m = &report.metrics;

    println!("=== quant-rs Multi-Strategy Backtest Summary ===");
    println!("Initial Capital : {}", m.initial_capital);
    println!("Final Equity    : {}", m.final_equity);
    println!("Total Return    : {:.2}%", m.total_return * rust_decimal::Decimal::from(100));
    println!("Annual Return   : {:.2}%", m.annualized_return * rust_decimal::Decimal::from(100));
    println!("Sharpe Ratio    : {}", m.sharpe_ratio);
    println!("Max Drawdown    : {:.2}%", m.max_drawdown * rust_decimal::Decimal::from(100));
    println!("Win Rate        : {:.2}%", m.win_rate * rust_decimal::Decimal::from(100));
    println!("Profit/Loss Rat : {}", m.profit_loss_ratio);
    println!("Total Fills     : {} (Closing: {})", m.total_trades, m.closing_trades);
    println!("Commission/Tax  : {} / {}", m.total_commission, m.total_stamp_duty);
    println!("Trading Days    : {}", report.equity_curve.len());
}
