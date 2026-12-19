use std::collections::BTreeMap;
use std::str::FromStr;

use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use chrono::Utc;
use quant_analytics::{evaluate_cross_sectional_factor, FactorObservation};
use quant_broker::{ExecutionAlgoEngine, ExecutionAlgoType};
use quant_core::{timestamp_to_date, Offset, Side};
use quant_data::{ensure_default_dataset, load_bars_from_csv};
use quant_engine::{compute_risk_parity_rebalance, PortfolioAssetRisk, PortfolioRiskLimits};
use quant_live::{reconcile_positions, supported_broker_adapters, LiveGateway, RemotePosition};
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::pipeline::PipelineConfig;
use crate::routes::AppState;

// ---------------------------------------------------------------------------
// 1. Algorithmic Execution Planner (TWAP / VWAP / Liquidity Participation)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct ExecutionPlanRequest {
    pub symbol: String,
    pub algo: ExecutionAlgoType,
    pub side: Side,
    #[serde(default)]
    pub offset: Option<Offset>,
    pub total_quantity: String,
    #[serde(default)]
    pub num_slices: Option<usize>,
    #[serde(default)]
    pub max_volume_ratio: Option<String>,
    #[serde(default)]
    pub impact_coeff_bps: Option<String>,
}

pub async fn plan_execution_algo(
    State(state): State<AppState>,
    Json(req): Json<ExecutionPlanRequest>,
) -> impl IntoResponse {
    let instruments = match ensure_default_dataset(&state.data_dir) {
        Ok(list) => list,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            );
        }
    };
    let Some(inst) = instruments.iter().find(|i| i.symbol == req.symbol) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": format!("instrument {} not found", req.symbol) })),
        );
    };

    let qty = match Decimal::from_str(req.total_quantity.trim()) {
        Ok(v) if v > Decimal::ZERO => v,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "invalid total_quantity" })),
            );
        }
    };
    let max_vol_ratio = req
        .max_volume_ratio
        .as_deref()
        .and_then(|s| Decimal::from_str(s.trim()).ok())
        .unwrap_or_else(|| Decimal::new(10, 2));
    let impact_coeff = req
        .impact_coeff_bps
        .as_deref()
        .and_then(|s| Decimal::from_str(s.trim()).ok())
        .unwrap_or_else(|| Decimal::from(25));
    let n_slices = req.num_slices.unwrap_or(6).clamp(2, 24);

    // Derive realistic bar volume profile from recent CSV bars if available.
    let csv_path = state.data_dir.join(format!("{}.csv", req.symbol));
    let avg_vol = load_bars_from_csv(&csv_path)
        .ok()
        .filter(|b| !b.is_empty())
        .map(|bars| {
            let take_n = bars.len().min(20);
            let sum: Decimal = bars[bars.len() - take_n..].iter().map(|b| b.volume).sum();
            (sum / Decimal::from(take_n as u64)).max(Decimal::from(1000))
        })
        .unwrap_or_else(|| Decimal::from(50_000));

    // Build U-shaped intraday volume profile (heavier at open & close) strictly in Decimal.
    let mut bucket_vols = Vec::with_capacity(n_slices);
    let base_bucket = avg_vol / Decimal::from(n_slices as u64);
    for idx in 0..n_slices {
        let weight = if idx == 0 || idx + 1 == n_slices {
            Decimal::new(135, 2)
        } else {
            Decimal::new(85, 2)
        };
        bucket_vols.push((base_bucket * weight).round_dp(0).max(Decimal::from(100)));
    }

    let plan = ExecutionAlgoEngine::generate_plan(
        req.algo,
        inst,
        req.side,
        req.offset.unwrap_or(Offset::None),
        qty,
        Utc::now().timestamp_millis(),
        1_800_000, // 30-min intervals
        &bucket_vols,
        max_vol_ratio,
        impact_coeff,
    );

    (StatusCode::OK, Json(serde_json::json!(plan)))
}

// ---------------------------------------------------------------------------
// 2. Cross-Sectional Multi-Factor Evaluation (IC, RankIC, Quintiles, Turnover)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct FactorEvalRequest {
    #[serde(default)]
    pub factor_name: Option<String>,
    #[serde(default)]
    pub lookback_days: Option<usize>,
    #[serde(default)]
    pub forward_days: Option<usize>,
    #[serde(default)]
    pub num_buckets: Option<usize>,
    #[serde(default)]
    pub observations: Option<Vec<FactorObservation>>,
}

pub async fn evaluate_factor_api(
    State(state): State<AppState>,
    Json(req): Json<FactorEvalRequest>,
) -> impl IntoResponse {
    let factor_name = req
        .factor_name
        .unwrap_or_else(|| "momentum_10d_cross_section".to_string());
    let num_buckets = req.num_buckets.unwrap_or(5).clamp(2, 5);

    let obs = if let Some(custom) = req.observations {
        custom
    } else {
        // Automatically build cross-sectional factor observations from all local CSV symbols.
        let lookback = req.lookback_days.unwrap_or(10).clamp(2, 60);
        let forward = req.forward_days.unwrap_or(5).clamp(1, 20);
        let instruments = match ensure_default_dataset(&state.data_dir) {
            Ok(list) => list,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e.to_string() })),
                );
            }
        };
        let mut generated = Vec::new();
        for inst in &instruments {
            let csv_path = state.data_dir.join(format!("{}.csv", inst.symbol));
            if let Ok(bars) = load_bars_from_csv(&csv_path) {
                if bars.len() > lookback + forward {
                    for i in lookback..(bars.len() - forward) {
                        let base = bars[i - lookback].close;
                        let cur = bars[i].close;
                        let fut = bars[i + forward].close;
                        if base > Decimal::ZERO && cur > Decimal::ZERO {
                            generated.push(FactorObservation {
                                date: timestamp_to_date(bars[i].timestamp).map(|d| d.to_string()).unwrap_or_default(),
                                symbol: inst.symbol.clone(),
                                factor_value: ((cur - base) / base).round_dp(6),
                                forward_return: ((fut - cur) / cur).round_dp(6),
                            });
                        }
                    }
                }
            }
        }
        generated
    };

    let effective_buckets = num_buckets.min(4).max(2);
    let report = evaluate_cross_sectional_factor(&factor_name, &obs, effective_buckets);
    (StatusCode::OK, Json(serde_json::json!(report)))
}

// ---------------------------------------------------------------------------
// 3. Portfolio Risk Parity & Sector Exposure Guard Rebalancer
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct RebalanceRequest {
    pub total_equity: String,
    #[serde(default)]
    pub symbols: Option<Vec<String>>,
    #[serde(default)]
    pub max_symbol_weight: Option<String>,
    #[serde(default)]
    pub max_sector_weight: Option<String>,
    #[serde(default)]
    pub target_gross_exposure: Option<String>,
}

pub async fn compute_portfolio_rebalance_api(
    State(state): State<AppState>,
    Json(req): Json<RebalanceRequest>,
) -> impl IntoResponse {
    let total_equity = match Decimal::from_str(req.total_equity.trim()) {
        Ok(v) if v > Decimal::ZERO => v,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "invalid total_equity" })),
            );
        }
    };

    let instruments = match ensure_default_dataset(&state.data_dir) {
        Ok(list) => list,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            );
        }
    };
    let inst_map: BTreeMap<_, _> = instruments
        .iter()
        .map(|i| (i.symbol.clone(), i.clone()))
        .collect();

    let target_syms = req.symbols.filter(|v| !v.is_empty()).unwrap_or_else(|| {
        instruments.iter().map(|i| i.symbol.clone()).collect()
    });

    // Pull current paper positions to compute accurate delta rebalance orders.
    let paper_positions = state
        .paper_gateway
        .snapshot()
        .map(|s| s.positions)
        .unwrap_or_default();

    let mut assets = Vec::new();
    for sym in &target_syms {
        let csv_path = state.data_dir.join(format!("{}.csv", sym));
        if let Ok(bars) = load_bars_from_csv(&csv_path) {
            if let Some(last) = bars.last() {
                // Estimate recent 20-bar volatility strictly in Decimal.
                let start = bars.len().saturating_sub(21);
                let mut abs_rets = Vec::new();
                for w in bars[start..].windows(2) {
                    if w[0].close > Decimal::ZERO {
                        abs_rets.push(((w[1].close - w[0].close) / w[0].close).abs());
                    }
                }
                let vol = if abs_rets.is_empty() {
                    Decimal::new(20, 2)
                } else {
                    let mean_abs = abs_rets.iter().copied().sum::<Decimal>()
                        / Decimal::from(abs_rets.len() as u64);
                    (mean_abs * Decimal::new(199, 1))
                        .max(Decimal::new(5, 2))
                        .round_dp(4)
                };

                let cur_qty: Decimal = paper_positions
                    .iter()
                    .filter(|p| p.symbol == *sym)
                    .map(|p| p.quantity)
                    .sum();

                let sector = if sym.starts_with("600519") {
                    "Consumer"
                } else if sym.starts_with("000001") {
                    "Finance"
                } else if sym.contains("CFFEX") {
                    "IndexFuture"
                } else {
                    "CommodityFuture"
                };

                assets.push(PortfolioAssetRisk {
                    symbol: sym.clone(),
                    sector: sector.to_string(),
                    volatility: vol,
                    last_price: last.close,
                    current_qty: cur_qty,
                });
            }
        }
    }

    let limits = PortfolioRiskLimits {
        max_symbol_weight: req
            .max_symbol_weight
            .as_deref()
            .and_then(|s| Decimal::from_str(s.trim()).ok())
            .unwrap_or_else(|| Decimal::new(35, 2)),
        max_sector_weight: req
            .max_sector_weight
            .as_deref()
            .and_then(|s| Decimal::from_str(s.trim()).ok())
            .unwrap_or_else(|| Decimal::new(50, 2)),
        target_gross_exposure: req
            .target_gross_exposure
            .as_deref()
            .and_then(|s| Decimal::from_str(s.trim()).ok())
            .unwrap_or_else(|| Decimal::new(95, 2)),
    };

    let plan = compute_risk_parity_rebalance(total_equity, &assets, &limits, &inst_map);
    (StatusCode::OK, Json(serde_json::json!(plan)))
}

// ---------------------------------------------------------------------------
// 4. Live Broker Adapters & Crash-Recovery Position Reconciliation
// ---------------------------------------------------------------------------

pub async fn list_live_adapters_api() -> impl IntoResponse {
    let adapters = supported_broker_adapters();
    (
        StatusCode::OK,
        Json(serde_json::json!({ "adapters": adapters })),
    )
}

#[derive(Debug, Deserialize)]
pub struct ReconcileRequest {
    pub remote_positions: Vec<RemotePosition>,
}

pub async fn reconcile_live_positions_api(
    State(state): State<AppState>,
    Json(req): Json<ReconcileRequest>,
) -> impl IntoResponse {
    match state.paper_gateway.snapshot() {
        Ok(snap) => {
            let report = reconcile_positions(&snap.positions, &req.remote_positions);
            (StatusCode::OK, Json(serde_json::json!(report)))
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        ),
    }
}

// ---------------------------------------------------------------------------
// 5. Post-Close Automated Signal Pipeline Endpoints
// ---------------------------------------------------------------------------

pub async fn get_pipeline_config_api(State(state): State<AppState>) -> impl IntoResponse {
    (StatusCode::OK, Json(state.pipeline.get_config()))
}

pub async fn update_pipeline_config_api(
    State(state): State<AppState>,
    Json(cfg): Json<PipelineConfig>,
) -> impl IntoResponse {
    let updated = state.pipeline.update_config(cfg);
    (StatusCode::OK, Json(updated))
}

pub async fn trigger_pipeline_run_api(State(state): State<AppState>) -> impl IntoResponse {
    let mgr = state.pipeline.clone();
    let dir = state.data_dir.clone();
    let reg = state.registry.clone();
    match tokio::task::spawn_blocking(move || mgr.run_once(&dir, &reg, "manual")).await {
        Ok(Ok(rec)) => (StatusCode::OK, Json(serde_json::json!(rec))),
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("join error: {e}") })),
        ),
    }
}

pub async fn list_pipeline_history_api(State(state): State<AppState>) -> impl IntoResponse {
    match state.pipeline.list_history(20) {
        Ok(runs) => (StatusCode::OK, Json(serde_json::json!({ "runs": runs }))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        ),
    }
}
