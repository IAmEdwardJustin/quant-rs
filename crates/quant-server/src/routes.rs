use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;

use axum::{
    extract::{Path as AxumPath, Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{delete, get, post},
    Json, Router,
};
use chrono::Utc;
use quant_analytics::{BacktestReport, CorrelationMatrix, MonthlyReturn, StrategyAttribution};
use quant_broker::BrokerConfig;
use quant_core::{
    timestamp_to_date, AssetClass, Bar, Instrument, Offset, OrderRequest, OrderType, Side, Strategy,
};
use quant_data::{
    ensure_default_dataset, import_custom_csv, load_bars_from_csv, load_merged_feed_range,
    parse_flexible_timestamp, resample_bars,
};
use quant_engine::{
    run_backtest_from_config, run_monte_carlo, run_parameter_grid_sweep, run_rolling_walk_forward,
    run_slippage_sensitivity, run_walk_forward, BacktestConfig, BacktestEngine, GridSweepRequest,
    PortfolioSizingMode, StrategyConfigEntry, StrategyRegistry,
};
use quant_live::{send_webhook_alert, LiveGateway, PaperTradingGateway, WebhookAlertRequest};
#[cfg(feature = "python-strategies")]
use quant_rs::{discover_python_strategies, PyStrategyAdapter};
#[cfg(not(feature = "python-strategies"))]
use crate::py_bridge::{
    discover_python_strategies_subprocess as discover_python_strategies,
    SubprocessPyStrategyAdapter,
};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::{Decimal, MathematicalOps};
use serde::{Deserialize, Serialize};
use tower_http::cors::CorsLayer;

use crate::advanced_routes::{
    compute_portfolio_rebalance_api, evaluate_factor_api, get_pipeline_config_api,
    list_live_adapters_api, list_pipeline_history_api, plan_execution_algo,
    reconcile_live_positions_api, trigger_pipeline_run_api, update_pipeline_config_api,
};
use crate::pipeline::PipelineManager;
use crate::store::ExperimentStore;

#[derive(Clone)]
pub struct AppState {
    pub data_dir: PathBuf,
    pub python_strategies_dir: PathBuf,
    pub registry: Arc<StrategyRegistry>,
    pub store: Arc<ExperimentStore>,
    pub paper_gateway: Arc<PaperTradingGateway>,
    pub pipeline: Arc<PipelineManager>,
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/instruments", get(list_instruments))
        .route("/api/strategies", get(list_strategies))
        .route("/api/strategies/upload", post(upload_python_strategy))
        .route("/api/market/bars", get(get_market_bars))
        .route("/api/market/upload", post(upload_market_csv))
        .route("/api/backtest/run", post(run_backtest))
        .route("/api/backtest/sweep", post(run_backtest_sweep))
        .route("/api/backtest/walk-forward", post(run_backtest_walk_forward))
        .route(
            "/api/backtest/rolling-walk-forward",
            post(run_backtest_rolling_wf),
        )
        .route("/api/backtest/stress-test", post(run_backtest_stress_test))
        .route("/api/experiments", get(list_experiments))
        .route("/api/experiments/{id}", delete(delete_experiment))
        .route("/api/paper/status", get(paper_status))
        .route("/api/paper/order", post(paper_submit_order))
        .route("/api/paper/quote", post(paper_inject_quote))
        .route("/api/paper/reset", post(paper_reset))
        .route("/api/alerts/test", post(test_webhook_alert))
        .route("/api/execution/plan", post(plan_execution_algo))
        .route("/api/analytics/factors", post(evaluate_factor_api))
        .route("/api/portfolio/rebalance", post(compute_portfolio_rebalance_api))
        .route("/api/live/adapters", get(list_live_adapters_api))
        .route("/api/live/reconcile", post(reconcile_live_positions_api))
        .route("/api/pipeline/config", get(get_pipeline_config_api).post(update_pipeline_config_api))
        .route("/api/pipeline/run", post(trigger_pipeline_run_api))
        .route("/api/pipeline/history", get(list_pipeline_history_api))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn health() -> impl IntoResponse {
    Json(serde_json::json!({ "status": "ok", "service": "quant-server" }))
}

async fn list_instruments(State(state): State<AppState>) -> impl IntoResponse {
    match ensure_default_dataset(&state.data_dir) {
        Ok(instruments) => (
            StatusCode::OK,
            Json(serde_json::json!({ "instruments": instruments })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        ),
    }
}

async fn list_strategies(State(state): State<AppState>) -> impl IntoResponse {
    let mut strategies = state.registry.list_metas().to_vec();
    let py_dir = state.python_strategies_dir.clone();
    let py_metas = tokio::task::spawn_blocking(move || discover_python_strategies(&py_dir))
        .await
        .unwrap_or_default();
    strategies.extend(py_metas);

    Json(serde_json::json!({ "strategies": strategies }))
}

#[derive(Debug, Deserialize)]
struct UploadStrategyPayload {
    filename: String,
    code: String,
}

async fn upload_python_strategy(
    State(state): State<AppState>,
    Json(payload): Json<UploadStrategyPayload>,
) -> impl IntoResponse {
    let clean_name = PathBuf::from(&payload.filename)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();

    if clean_name.is_empty() || !clean_name.ends_with(".py") || clean_name == "base.py" {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "filename must be a valid .py strategy file (not base.py)"
            })),
        );
    }

    if let Err(e) = std::fs::create_dir_all(&state.python_strategies_dir) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("mkdir failed: {e}") })),
        );
    }

    let target = state.python_strategies_dir.join(&clean_name);
    if let Err(e) = std::fs::write(&target, &payload.code) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("write strategy failed: {e}") })),
        );
    }

    let mut strategies = state.registry.list_metas().to_vec();
    let py_dir = state.python_strategies_dir.clone();
    let py_metas = tokio::task::spawn_blocking(move || discover_python_strategies(&py_dir))
        .await
        .unwrap_or_default();
    strategies.extend(py_metas);

    (
        StatusCode::OK,
        Json(serde_json::json!({ "saved": clean_name, "strategies": strategies })),
    )
}

#[derive(Debug, Deserialize)]
struct UploadMarketPayload {
    symbol: String,
    name: String,
    #[serde(default = "default_exchange")]
    exchange: String,
    #[serde(default = "default_asset_type")]
    asset_type: String,
    t_plus_n: Option<u8>,
    lot_size: Option<String>,
    multiplier: Option<String>,
    margin_rate: Option<String>,
    expire_ts: Option<i64>,
    price_tick: Option<String>,
    price_limit_pct: Option<String>,
    csv_content: String,
}

fn default_exchange() -> String {
    "CUSTOM".to_string()
}
fn default_asset_type() -> String {
    "stock".to_string()
}

async fn upload_market_csv(
    State(state): State<AppState>,
    Json(payload): Json<UploadMarketPayload>,
) -> impl IntoResponse {
    let sym = payload.symbol.trim().to_string();
    if sym.is_empty() || sym.contains('/') || sym.contains('\\') || sym.contains("..") {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid symbol" })),
        );
    }

    let price_tick = match parse_opt_dec(&payload.price_tick, Decimal::from_str("0.01").unwrap()) {
        Ok(v) if v > Decimal::ZERO => v,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "invalid price_tick" })),
            );
        }
    };

    let price_limit_pct = match &payload.price_limit_pct {
        Some(s) if !s.trim().is_empty() => match Decimal::from_str(s.trim()) {
            Ok(v) if v > Decimal::ZERO => Some(v),
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "invalid price_limit_pct" })),
                );
            }
        },
        _ => None,
    };

    let asset_class = if payload.asset_type.eq_ignore_ascii_case("future") {
        let multiplier = match parse_opt_dec(&payload.multiplier, Decimal::from(10)) {
            Ok(v) if v > Decimal::ZERO => v,
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "invalid multiplier" })),
                );
            }
        };
        let margin_rate =
            match parse_opt_dec(&payload.margin_rate, Decimal::from_str("0.12").unwrap()) {
                Ok(v) if v > Decimal::ZERO => v,
                _ => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::json!({ "error": "invalid margin_rate" })),
                    );
                }
            };
        AssetClass::Future {
            multiplier,
            margin_rate,
            expire_ts: payload.expire_ts.unwrap_or(1_893_456_000_000),
        }
    } else {
        let lot_size = match parse_opt_dec(&payload.lot_size, Decimal::from(100)) {
            Ok(v) if v > Decimal::ZERO => v,
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "invalid lot_size" })),
                );
            }
        };
        AssetClass::Stock {
            t_plus_n: payload.t_plus_n.unwrap_or(1),
            lot_size,
        }
    };

    let instrument = Instrument {
        symbol: sym.clone(),
        name: if payload.name.trim().is_empty() {
            sym.clone()
        } else {
            payload.name.trim().to_string()
        },
        exchange: payload.exchange.trim().to_string(),
        asset_class,
        price_tick,
        price_limit_pct,
    };

    let _ = state.paper_gateway.register_instrument(instrument.clone());

    let data_dir = state.data_dir.clone();
    let csv_content = payload.csv_content;

    let res = tokio::task::spawn_blocking(move || {
        let count = import_custom_csv(&data_dir, instrument, &csv_content)?;
        let instruments = ensure_default_dataset(&data_dir)?;
        Ok::<(usize, Vec<Instrument>), quant_core::QuantError>((count, instruments))
    })
    .await;

    match res {
        Ok(Ok((bars_count, instruments))) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "imported_symbol": sym,
                "bars_count": bars_count,
                "instruments": instruments,
            })),
        ),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("upload task panicked: {e}") })),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct BarsQuery {
    symbol: String,
    timeframe: Option<String>,
}

#[derive(Debug, Serialize)]
struct ChartBarDto {
    time: String,
    timestamp: i64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    volume: f64,
    settle_price: Option<f64>,
    limit_up: Option<f64>,
    limit_down: Option<f64>,
    ma5: Option<f64>,
    ma20: Option<f64>,
    boll_upper: Option<f64>,
    boll_mid: Option<f64>,
    boll_lower: Option<f64>,
    rsi14: Option<f64>,
}

fn dec_f64(d: Decimal) -> f64 {
    d.to_f64().unwrap_or(0.0)
}

fn timeframe_to_bucket_ms(tf: Option<&str>) -> Option<i64> {
    match tf.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("5m") => Some(5 * 60_000),
        Some("15m") => Some(15 * 60_000),
        Some("30m") => Some(30 * 60_000),
        Some("1h") | Some("60m") => Some(60 * 60_000),
        Some("5d") => Some(5 * 86_400_000),
        Some("1w") | Some("weekly") => Some(7 * 86_400_000),
        _ => None,
    }
}

async fn get_market_bars(
    State(state): State<AppState>,
    Query(query): Query<BarsQuery>,
) -> impl IntoResponse {
    if let Err(e) = ensure_default_dataset(&state.data_dir) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        );
    }

    let csv_path = state.data_dir.join(format!("{}.csv", query.symbol));
    let raw_bars = match load_bars_from_csv(&csv_path) {
        Ok(b) => b,
        Err(e) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": e.to_string() })),
            );
        }
    };

    let bars = if let Some(bucket_ms) = timeframe_to_bucket_ms(query.timeframe.as_deref()) {
        resample_bars(&raw_bars, bucket_ms)
    } else {
        raw_bars
    };

    let mut out = Vec::with_capacity(bars.len());
    let two = Decimal::from(2);
    let hundred = Decimal::from(100);

    for (idx, bar) in bars.iter().enumerate() {
        let ma5 = if idx + 1 >= 5 {
            let sum: Decimal = bars[idx + 1 - 5..=idx].iter().map(|b| b.close).sum();
            Some(dec_f64((sum / Decimal::from(5)).round_dp(4)))
        } else {
            None
        };

        let (ma20, boll_upper, boll_mid, boll_lower) = if idx + 1 >= 20 {
            let slice = &bars[idx + 1 - 20..=idx];
            let n = Decimal::from(20);
            let mean = slice.iter().map(|b| b.close).sum::<Decimal>() / n;
            let var = slice
                .iter()
                .map(|b| {
                    let d = b.close - mean;
                    d * d
                })
                .sum::<Decimal>()
                / n;
            let std = var.sqrt().unwrap_or(Decimal::ZERO);
            let upper = (mean + two * std).round_dp(4);
            let lower = (mean - two * std).round_dp(4);
            let mid = mean.round_dp(4);
            (
                Some(dec_f64(mid)),
                Some(dec_f64(upper)),
                Some(dec_f64(mid)),
                Some(dec_f64(lower)),
            )
        } else {
            (None, None, None, None)
        };

        let rsi14 = if idx >= 14 {
            let mut gains = Decimal::ZERO;
            let mut losses = Decimal::ZERO;
            for k in (idx + 1 - 14)..=idx {
                let delta = bars[k].close - bars[k - 1].close;
                if delta > Decimal::ZERO {
                    gains += delta;
                } else if delta < Decimal::ZERO {
                    losses += -delta;
                }
            }
            let rsi_val = if losses == Decimal::ZERO {
                if gains == Decimal::ZERO {
                    Decimal::from(50)
                } else {
                    hundred
                }
            } else {
                let rs = gains / losses;
                hundred - (hundred / (Decimal::ONE + rs))
            };
            Some(dec_f64(rsi_val.round_dp(2)))
        } else {
            None
        };

        let date_str = timestamp_to_date(bar.timestamp)
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();

        out.push(ChartBarDto {
            time: date_str,
            timestamp: bar.timestamp,
            open: dec_f64(bar.open),
            high: dec_f64(bar.high),
            low: dec_f64(bar.low),
            close: dec_f64(bar.close),
            volume: dec_f64(bar.volume),
            settle_price: bar.settle_price.map(dec_f64),
            limit_up: bar.limit_up.map(dec_f64),
            limit_down: bar.limit_down.map(dec_f64),
            ma5,
            ma20,
            boll_upper,
            boll_mid,
            boll_lower,
            rsi14,
        });
    }

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "symbol": query.symbol,
            "timeframe": query.timeframe.unwrap_or_else(|| "1d".to_string()),
            "count": out.len(),
            "bars": out,
        })),
    )
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct RunStrategySpec {
    id: String,
    #[serde(default = "default_kind")]
    kind: String,
    name: String,
    source_path: Option<String>,
    #[serde(default)]
    params: serde_json::Value,
}

fn default_kind() -> String {
    "rust".to_string()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct RunBacktestRequest {
    #[serde(default)]
    symbols: Vec<String>,
    #[serde(default = "default_capital")]
    initial_capital: String,
    #[serde(default = "default_slippage")]
    slippage_bps: String,
    stock_commission_rate: Option<String>,
    stock_stamp_duty_rate: Option<String>,
    future_commission_rate: Option<String>,
    future_close_today_rate: Option<String>,
    max_position_pct: Option<String>,
    max_drawdown_halt_pct: Option<String>,
    maintenance_margin_ratio: Option<String>,
    start_date: Option<String>,
    end_date: Option<String>,
    benchmark_symbol: Option<String>,
    /// `"disabled"` (default), `"fixed_equity_pct"`, or `"atr_volatility_target"`.
    sizing_mode: Option<String>,
    /// Numeric ratio for sizing_mode (e.g. `"0.20"` for 20% equity or `"0.01"` for 1% ATR risk).
    sizing_value: Option<String>,
    experiment_label: Option<String>,
    experiment_notes: Option<String>,
    #[serde(default = "default_latency")]
    latency_ms: i64,
    strategies: Vec<RunStrategySpec>,
}

fn default_capital() -> String {
    "1000000".to_string()
}
fn default_slippage() -> String {
    "2".to_string()
}
fn default_latency() -> i64 {
    50
}

#[derive(Debug, Deserialize)]
struct GridSweepApiRequest {
    #[serde(flatten)]
    base: RunBacktestRequest,
    #[serde(default)]
    strategy_id: String,
    param_x_name: String,
    param_x_values: Vec<serde_json::Value>,
    param_y_name: String,
    param_y_values: Vec<serde_json::Value>,
    #[serde(default = "default_sweep_objective")]
    objective: String,
}

fn default_sweep_objective() -> String {
    "sharpe".to_string()
}

#[derive(Debug, Deserialize)]
struct WalkForwardApiRequest {
    #[serde(flatten)]
    base: RunBacktestRequest,
    split_date: String,
}

#[derive(Debug, Deserialize)]
struct RollingWalkForwardApiRequest {
    #[serde(flatten)]
    base: RunBacktestRequest,
    #[serde(default = "default_folds")]
    num_folds: usize,
}

fn default_folds() -> usize {
    3
}

#[derive(Debug, Deserialize)]
struct StressTestApiRequest {
    #[serde(flatten)]
    base: RunBacktestRequest,
    #[serde(default = "default_mc_iters")]
    iterations: usize,
}

fn default_mc_iters() -> usize {
    1000
}

#[derive(Debug, Serialize)]
struct EquityChartPointDto {
    date: String,
    timestamp: i64,
    equity: f64,
    cash: f64,
    margin_used: f64,
    drawdown_pct: f64,
}

#[derive(Debug, Serialize)]
struct FillDto {
    fill_id: u64,
    order_id: u64,
    strategy_id: String,
    symbol: String,
    side: String,
    offset: String,
    price: String,
    price_num: f64,
    quantity: String,
    commission: String,
    stamp_duty: String,
    slippage: String,
    realized_pnl: String,
    realized_pnl_num: f64,
    timestamp: i64,
    date: String,
}

#[derive(Debug, Serialize)]
struct BacktestApiResponse {
    experiment_id: Option<i64>,
    metrics: quant_analytics::PerformanceMetrics,
    equity_curve: Vec<EquityChartPointDto>,
    orders: Vec<quant_core::Order>,
    fills: Vec<FillDto>,
    positions: Vec<quant_core::Position>,
    account: quant_core::Account,
    monthly_returns: Vec<MonthlyReturn>,
    strategy_attributions: Vec<StrategyAttribution>,
    correlation_matrix: CorrelationMatrix,
}

fn parse_opt_dec(v: &Option<String>, fallback: Decimal) -> Result<Decimal, String> {
    match v {
        Some(s) if !s.trim().is_empty() => {
            Decimal::from_str(s.trim()).map_err(|e| format!("invalid decimal '{s}': {e}"))
        }
        _ => Ok(fallback),
    }
}

fn parse_optional_bound_dec(v: &Option<String>) -> Result<Option<Decimal>, String> {
    match v {
        Some(s) if !s.trim().is_empty() => {
            let d =
                Decimal::from_str(s.trim()).map_err(|e| format!("invalid decimal '{s}': {e}"))?;
            if d <= Decimal::ZERO {
                return Err(format!("expected positive decimal, got '{s}'"));
            }
            Ok(Some(d))
        }
        _ => Ok(None),
    }
}

fn parse_sizing_mode(req: &RunBacktestRequest) -> Result<PortfolioSizingMode, String> {
    match req
        .sizing_mode
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("fixed_equity_pct") => {
            let val = parse_opt_dec(&req.sizing_value, Decimal::from_str("0.20").unwrap())?;
            Ok(PortfolioSizingMode::FixedEquityPct { equity_pct: val })
        }
        Some("atr_volatility_target") => {
            let val = parse_opt_dec(&req.sizing_value, Decimal::from_str("0.01").unwrap())?;
            Ok(PortfolioSizingMode::AtrVolatilityTarget {
                target_risk_pct: val,
                atr_window: 14,
            })
        }
        _ => Ok(PortfolioSizingMode::Disabled),
    }
}

fn build_broker_config(req: &RunBacktestRequest) -> Result<BrokerConfig, String> {
    let mut broker_cfg = BrokerConfig::default();
    let clean_cap = req.initial_capital.replace([',', ' ', '_'], "");
    match Decimal::from_str(clean_cap.trim()) {
        Ok(v) if v > Decimal::ZERO => broker_cfg.initial_capital = v,
        _ => return Err("invalid initial_capital".to_string()),
    }
    let clean_slip = req.slippage_bps.replace([',', ' ', '_'], "");
    match Decimal::from_str(clean_slip.trim()) {
        Ok(v) if v >= Decimal::ZERO => broker_cfg.slippage_bps = v,
        _ => return Err("invalid slippage_bps".to_string()),
    }

    broker_cfg.stock_commission_rate =
        parse_opt_dec(&req.stock_commission_rate, broker_cfg.stock_commission_rate)?;
    broker_cfg.stock_stamp_duty_rate =
        parse_opt_dec(&req.stock_stamp_duty_rate, broker_cfg.stock_stamp_duty_rate)?;
    broker_cfg.future_commission_rate =
        parse_opt_dec(&req.future_commission_rate, broker_cfg.future_commission_rate)?;
    broker_cfg.future_close_today_rate =
        parse_opt_dec(&req.future_close_today_rate, broker_cfg.future_close_today_rate)?;
    broker_cfg.max_position_pct = parse_optional_bound_dec(&req.max_position_pct)?;
    broker_cfg.max_drawdown_halt_pct = parse_optional_bound_dec(&req.max_drawdown_halt_pct)?;
    broker_cfg.maintenance_margin_ratio = parse_opt_dec(
        &req.maintenance_margin_ratio,
        broker_cfg.maintenance_margin_ratio,
    )?;

    Ok(broker_cfg)
}

fn to_api_response(report: BacktestReport, experiment_id: Option<i64>) -> BacktestApiResponse {
    let equity_curve = report
        .equity_curve
        .iter()
        .map(|p| EquityChartPointDto {
            date: p.date.clone(),
            timestamp: p.timestamp,
            equity: dec_f64(p.equity.round_dp(2)),
            cash: dec_f64(p.cash.round_dp(2)),
            margin_used: dec_f64(p.margin_used.round_dp(2)),
            drawdown_pct: dec_f64((p.drawdown_pct * Decimal::from(100)).round_dp(4)),
        })
        .collect();

    let fills = report
        .fills
        .iter()
        .map(|f| FillDto {
            fill_id: f.fill_id,
            order_id: f.order_id,
            strategy_id: f.strategy_id.clone(),
            symbol: f.symbol.clone(),
            side: f.side.to_string(),
            offset: format!("{:?}", f.offset),
            price: f.price.round_dp(4).to_string(),
            price_num: dec_f64(f.price),
            quantity: f.quantity.to_string(),
            commission: f.commission.round_dp(2).to_string(),
            stamp_duty: f.stamp_duty.round_dp(2).to_string(),
            slippage: f.slippage.round_dp(4).to_string(),
            realized_pnl: f.realized_pnl.round_dp(2).to_string(),
            realized_pnl_num: dec_f64(f.realized_pnl),
            timestamp: f.timestamp,
            date: timestamp_to_date(f.timestamp)
                .map(|d| d.format("%Y-%m-%d").to_string())
                .unwrap_or_default(),
        })
        .collect();

    BacktestApiResponse {
        experiment_id,
        metrics: report.metrics,
        equity_curve,
        orders: report.orders,
        fills,
        positions: report.positions,
        account: report.account,
        monthly_returns: report.monthly_returns,
        strategy_attributions: report.strategy_attributions,
        correlation_matrix: report.correlation_matrix,
    }
}

fn to_engine_config(
    req: &RunBacktestRequest,
    data_dir: &PathBuf,
    broker: BrokerConfig,
    sizing: PortfolioSizingMode,
) -> BacktestConfig {
    BacktestConfig {
        data_dir: data_dir.to_string_lossy().to_string(),
        symbols: req.symbols.clone(),
        latency_ms: req.latency_ms,
        start_date: req.start_date.clone(),
        end_date: req.end_date.clone(),
        benchmark_symbol: req.benchmark_symbol.clone(),
        sizing,
        broker,
        strategies: req
            .strategies
            .iter()
            .map(|s| StrategyConfigEntry {
                id: s.id.clone(),
                kind: s.kind.clone(),
                name: s.name.clone(),
                enabled: true,
                params: s.params.clone(),
            })
            .collect(),
    }
}

async fn run_backtest(
    State(state): State<AppState>,
    Json(req): Json<RunBacktestRequest>,
) -> impl IntoResponse {
    if req.strategies.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "please select at least one strategy" })),
        );
    }

    let broker_cfg = match build_broker_config(&req) {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            );
        }
    };
    let sizing_mode = match parse_sizing_mode(&req) {
        Ok(m) => m,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            );
        }
    };

    let config_json = serde_json::to_string(&req).unwrap_or_else(|_| "{}".to_string());
    let strat_names: Vec<String> = req.strategies.iter().map(|s| s.name.clone()).collect();
    let exp_label = req
        .experiment_label
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| strat_names.join(" + "));
    let exp_notes = req.experiment_notes.clone().unwrap_or_default();
    let exp_symbols = req.symbols.clone();

    let data_dir = state.data_dir.clone();
    let py_dir = state.python_strategies_dir.clone();
    let registry = state.registry.clone();
    let mut symbols = req.symbols.clone();
    let latency_ms = req.latency_ms;
    let start_date = req.start_date.clone();
    let end_date = req.end_date.clone();
    let benchmark_symbol = req.benchmark_symbol.clone();
    let strat_specs = req.strategies;

    let task_res = tokio::task::spawn_blocking(move || -> Result<BacktestReport, String> {
        let start_ts = match &start_date {
            Some(s) if !s.trim().is_empty() => {
                Some(parse_flexible_timestamp(s).map_err(|e| e.to_string())?)
            }
            _ => None,
        };
        let end_ts = match &end_date {
            Some(s) if !s.trim().is_empty() => {
                Some(parse_flexible_timestamp(s).map_err(|e| e.to_string())?)
            }
            _ => None,
        };

        if !symbols.is_empty() {
            if let Some(bm) = &benchmark_symbol {
                if !bm.trim().is_empty() && !symbols.iter().any(|s| s == bm) {
                    symbols.push(bm.clone());
                }
            }
        }

        let mut strategies: Vec<Box<dyn Strategy>> = Vec::with_capacity(strat_specs.len());
        for spec in strat_specs {
            if spec.kind.eq_ignore_ascii_case("python") {
                let path = match spec.source_path {
                    Some(p) if !p.trim().is_empty() => PathBuf::from(p),
                    _ => py_dir.join(format!("{}.py", spec.name)),
                };
                #[cfg(feature = "python-strategies")]
                {
                    let adapter =
                        PyStrategyAdapter::from_python_file(spec.id, &path, None, &spec.params)
                            .map_err(|e| e.to_string())?;
                    strategies.push(Box::new(adapter));
                }
                #[cfg(not(feature = "python-strategies"))]
                {
                    let adapter = SubprocessPyStrategyAdapter::from_python_file(
                        spec.id,
                        &path,
                        &spec.params,
                    )?;
                    strategies.push(Box::new(adapter));
                }
            } else {
                let strat = registry
                    .create(&spec.name, spec.id, spec.params)
                    .map_err(|e| e.to_string())?;
                strategies.push(strat);
            }
        }

        let mut feed = load_merged_feed_range(&data_dir, &symbols, start_ts, end_ts)
            .map_err(|e| e.to_string())?;
        let mut engine = BacktestEngine::new(broker_cfg, strategies, latency_ms)
            .with_benchmark(benchmark_symbol)
            .with_sizing(sizing_mode);
        engine.run(&mut feed).map_err(|e| e.to_string())
    })
    .await;

    let report = match task_res {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            );
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": format!("backtest task panicked: {e}") })),
            );
        }
    };

    let exp_id = state
        .store
        .save_run(
            &exp_label,
            &exp_notes,
            &exp_symbols,
            &strat_names,
            &report.metrics,
            &config_json,
        )
        .ok();

    let resp = to_api_response(report, exp_id);
    (StatusCode::OK, Json(serde_json::to_value(resp).unwrap()))
}

async fn run_backtest_sweep(
    State(state): State<AppState>,
    Json(req): Json<GridSweepApiRequest>,
) -> impl IntoResponse {
    if req.base.strategies.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "please provide at least one strategy" })),
        );
    }

    let broker_cfg = match build_broker_config(&req.base) {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            );
        }
    };
    let sizing_mode = match parse_sizing_mode(&req.base) {
        Ok(m) => m,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            );
        }
    };

    let base_config = to_engine_config(&req.base, &state.data_dir, broker_cfg, sizing_mode);
    let sweep_req = GridSweepRequest {
        base_config,
        strategy_id: req.strategy_id,
        param_x_name: req.param_x_name,
        param_x_values: req.param_x_values,
        param_y_name: req.param_y_name,
        param_y_values: req.param_y_values,
        objective: req.objective,
    };

    let registry = state.registry.clone();
    let task_res = tokio::task::spawn_blocking(move || {
        run_parameter_grid_sweep(&sweep_req, &registry).map_err(|e| e.to_string())
    })
    .await;

    match task_res {
        Ok(Ok(result)) => (StatusCode::OK, Json(serde_json::to_value(result).unwrap())),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("sweep task panicked: {e}") })),
        ),
    }
}

async fn run_backtest_walk_forward(
    State(state): State<AppState>,
    Json(req): Json<WalkForwardApiRequest>,
) -> impl IntoResponse {
    if req.base.strategies.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "please provide at least one strategy" })),
        );
    }

    let broker_cfg = match build_broker_config(&req.base) {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            );
        }
    };
    let sizing_mode = match parse_sizing_mode(&req.base) {
        Ok(m) => m,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            );
        }
    };

    let base_config = to_engine_config(&req.base, &state.data_dir, broker_cfg, sizing_mode);
    let split_date = req.split_date;
    let registry = state.registry.clone();

    let task_res = tokio::task::spawn_blocking(move || {
        run_walk_forward(&base_config, &split_date, &registry).map_err(|e| e.to_string())
    })
    .await;

    match task_res {
        Ok(Ok(wf)) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "split_date": wf.split_date,
                "in_sample": to_api_response(wf.in_sample, None),
                "out_of_sample": to_api_response(wf.out_of_sample, None),
            })),
        ),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("walk-forward task panicked: {e}") })),
        ),
    }
}

async fn run_backtest_rolling_wf(
    State(state): State<AppState>,
    Json(req): Json<RollingWalkForwardApiRequest>,
) -> impl IntoResponse {
    if req.base.strategies.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "please provide at least one strategy" })),
        );
    }

    let broker_cfg = match build_broker_config(&req.base) {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            );
        }
    };
    let sizing_mode = match parse_sizing_mode(&req.base) {
        Ok(m) => m,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            );
        }
    };

    let base_config = to_engine_config(&req.base, &state.data_dir, broker_cfg, sizing_mode);
    let num_folds = req.num_folds;
    let registry = state.registry.clone();

    let task_res = tokio::task::spawn_blocking(move || {
        run_rolling_walk_forward(&base_config, num_folds, &registry).map_err(|e| e.to_string())
    })
    .await;

    match task_res {
        Ok(Ok(report)) => (StatusCode::OK, Json(serde_json::to_value(report).unwrap())),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("rolling wf panicked: {e}") })),
        ),
    }
}

async fn run_backtest_stress_test(
    State(state): State<AppState>,
    Json(req): Json<StressTestApiRequest>,
) -> impl IntoResponse {
    if req.base.strategies.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "please provide at least one strategy" })),
        );
    }

    let broker_cfg = match build_broker_config(&req.base) {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            );
        }
    };
    let sizing_mode = match parse_sizing_mode(&req.base) {
        Ok(m) => m,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            );
        }
    };

    let base_config = to_engine_config(&req.base, &state.data_dir, broker_cfg, sizing_mode);
    let iterations = req.iterations;
    let registry = state.registry.clone();

    let task_res = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let base_report =
            run_backtest_from_config(&base_config, &registry).map_err(|e| e.to_string())?;
        let mc = run_monte_carlo(
            base_config.broker.initial_capital,
            &base_report.fills,
            iterations,
        );
        let stress =
            run_slippage_sensitivity(&base_config, &[], &registry).map_err(|e| e.to_string())?;
        Ok(serde_json::json!({
            "monte_carlo": mc,
            "slippage_sensitivity": stress,
        }))
    })
    .await;

    match task_res {
        Ok(Ok(val)) => (StatusCode::OK, Json(val)),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("stress test panicked: {e}") })),
        ),
    }
}

async fn list_experiments(State(state): State<AppState>) -> impl IntoResponse {
    match state.store.list_recent(50) {
        Ok(items) => (
            StatusCode::OK,
            Json(serde_json::json!({ "experiments": items })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        ),
    }
}

async fn delete_experiment(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<i64>,
) -> impl IntoResponse {
    match state.store.delete(id) {
        Ok(deleted) => (
            StatusCode::OK,
            Json(serde_json::json!({ "deleted": deleted, "id": id })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        ),
    }
}

async fn paper_status(State(state): State<AppState>) -> impl IntoResponse {
    match state.paper_gateway.snapshot() {
        Ok(snap) => (StatusCode::OK, Json(serde_json::to_value(snap).unwrap())),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct PaperOrderPayload {
    #[serde(default = "default_paper_strat")]
    strategy_id: String,
    symbol: String,
    side: String,
    #[serde(default)]
    offset: String,
    #[serde(default = "default_limit_type")]
    order_type: String,
    price: Option<String>,
    quantity: String,
}

fn default_paper_strat() -> String {
    "paper_manual".to_string()
}
fn default_limit_type() -> String {
    "limit".to_string()
}

async fn paper_submit_order(
    State(state): State<AppState>,
    Json(payload): Json<PaperOrderPayload>,
) -> impl IntoResponse {
    let side = if payload.side.eq_ignore_ascii_case("sell") {
        Side::Sell
    } else {
        Side::Buy
    };
    let offset = match payload.offset.trim().to_ascii_lowercase().as_str() {
        "open" => Offset::Open,
        "close" => Offset::Close,
        "close_today" => Offset::CloseToday,
        "close_yesterday" => Offset::CloseYesterday,
        _ => Offset::None,
    };
    let order_type = if payload.order_type.eq_ignore_ascii_case("market") {
        OrderType::Market
    } else {
        OrderType::Limit
    };
    let price = match &payload.price {
        Some(s) if !s.trim().is_empty() => match Decimal::from_str(s.trim()) {
            Ok(v) if v > Decimal::ZERO => Some(v),
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "invalid price" })),
                );
            }
        },
        _ => None,
    };
    let quantity = match Decimal::from_str(payload.quantity.trim()) {
        Ok(v) if v > Decimal::ZERO => v,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "invalid quantity" })),
            );
        }
    };

    let req = OrderRequest {
        strategy_id: payload.strategy_id,
        symbol: payload.symbol,
        side,
        offset,
        order_type,
        price,
        quantity,
        client_order_id: None,
    };

    match state.paper_gateway.submit_order(req) {
        Ok(order) => {
            let snap = state.paper_gateway.snapshot().ok();
            (
                StatusCode::OK,
                Json(serde_json::json!({ "order": order, "snapshot": snap })),
            )
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct PaperQuotePayload {
    symbol: String,
    open: String,
    high: String,
    low: String,
    close: String,
    #[serde(default = "default_vol")]
    volume: String,
}

fn default_vol() -> String {
    "50000".to_string()
}

async fn paper_inject_quote(
    State(state): State<AppState>,
    Json(payload): Json<PaperQuotePayload>,
) -> impl IntoResponse {
    let parse_d = |s: &str, name: &str| {
        Decimal::from_str(s.trim()).map_err(|_| format!("invalid decimal for {name}"))
    };
    let (open, high, low, close, volume) = match (
        parse_d(&payload.open, "open"),
        parse_d(&payload.high, "high"),
        parse_d(&payload.low, "low"),
        parse_d(&payload.close, "close"),
        parse_d(&payload.volume, "volume"),
    ) {
        (Ok(o), Ok(h), Ok(l), Ok(c), Ok(v)) => (o, h, l, c, v),
        (Err(e), _, _, _, _)
        | (_, Err(e), _, _, _)
        | (_, _, Err(e), _, _)
        | (_, _, _, Err(e), _)
        | (_, _, _, _, Err(e)) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            );
        }
    };

    let bar = Bar {
        symbol: payload.symbol,
        timestamp: Utc::now().timestamp_millis() + 1000,
        open,
        high,
        low,
        close,
        volume,
        turnover: close * volume,
        settle_price: None,
        open_interest: None,
        limit_up: None,
        limit_down: None,
    };

    match state.paper_gateway.on_live_bar(&bar) {
        Ok(fills) => {
            let snap = state.paper_gateway.snapshot().ok();
            (
                StatusCode::OK,
                Json(serde_json::json!({ "fills": fills, "snapshot": snap })),
            )
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct PaperResetPayload {
    initial_capital: Option<String>,
}

async fn paper_reset(
    State(state): State<AppState>,
    Json(payload): Json<PaperResetPayload>,
) -> impl IntoResponse {
    let mut cfg = BrokerConfig::default();
    if let Ok(cap) = parse_opt_dec(&payload.initial_capital, cfg.initial_capital) {
        if cap > Decimal::ZERO {
            cfg.initial_capital = cap;
        }
    }
    let instruments = ensure_default_dataset(&state.data_dir).unwrap_or_default();
    match state.paper_gateway.reset(cfg, instruments) {
        Ok(()) => {
            let snap = state.paper_gateway.snapshot().ok();
            (StatusCode::OK, Json(serde_json::json!({ "snapshot": snap })))
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        ),
    }
}

async fn test_webhook_alert(Json(payload): Json<WebhookAlertRequest>) -> impl IntoResponse {
    let resp = tokio::task::spawn_blocking(move || send_webhook_alert(&payload))
        .await
        .unwrap_or_else(|e| quant_live::WebhookAlertResponse {
            delivered: false,
            channel: quant_live::WebhookChannel::Custom,
            status_detail: format!("webhook task panicked: {e}"),
            payload_preview: serde_json::json!({}),
        });
    (StatusCode::OK, Json(serde_json::to_value(resp).unwrap()))
}
