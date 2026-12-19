use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{Local, Utc};
use quant_data::{ensure_default_dataset, load_bars_from_csv};
use quant_engine::{
    compute_risk_parity_rebalance, PortfolioAssetRisk, PortfolioRiskLimits, StrategyRegistry,
};
use quant_live::{send_webhook_alert, WebhookAlertRequest, WebhookChannel};
use rusqlite::{params, Connection};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Configuration for the post-close automated signal & rebalance pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineConfig {
    pub enabled: bool,
    /// Local wall-clock trigger time in `HH:MM` format (e.g., `"15:30"` after A-share close).
    pub schedule_hhmm: String,
    pub symbols: Vec<String>,
    pub strategy_name: String,
    pub initial_capital: Decimal,
    pub max_symbol_weight: Decimal,
    pub max_sector_weight: Decimal,
    pub webhook_channel: WebhookChannel,
    pub webhook_url: String,
}

impl Default for PipelineConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            schedule_hhmm: "15:30".to_string(),
            symbols: vec!["600519.SH".to_string(), "000001.SZ".to_string()],
            strategy_name: "dual_ma_stock".to_string(),
            initial_capital: Decimal::from(1_000_000),
            max_symbol_weight: Decimal::new(40, 2),
            max_sector_weight: Decimal::new(55, 2),
            webhook_channel: WebhookChannel::Feishu,
            webhook_url: "dry-run://post-close".to_string(),
        }
    }
}

/// Persisted execution record for one post-close pipeline run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineRunRecord {
    pub id: i64,
    pub run_at: String,
    pub trigger_mode: String,
    pub status: String,
    pub symbols_count: usize,
    pub signals_generated: usize,
    pub webhook_delivered: bool,
    pub summary_text: String,
    pub orders_preview: serde_json::Value,
}

/// Manages post-close pipeline configuration, execution, SQLite history, and daily scheduling.
pub struct PipelineManager {
    config: Mutex<PipelineConfig>,
    conn: Mutex<Connection>,
    last_scheduled_date: Mutex<Option<String>>,
}

impl PipelineManager {
    pub fn open<P: AsRef<Path>>(db_path: P) -> Result<Self, String> {
        let conn = Connection::open(db_path).map_err(|e| format!("open pipeline db failed: {e}"))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS pipeline_runs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                run_at TEXT NOT NULL,
                trigger_mode TEXT NOT NULL,
                status TEXT NOT NULL,
                symbols_count INTEGER NOT NULL,
                signals_generated INTEGER NOT NULL,
                webhook_delivered INTEGER NOT NULL,
                summary_text TEXT NOT NULL,
                orders_json TEXT NOT NULL
            );",
        )
        .map_err(|e| format!("init pipeline table failed: {e}"))?;

        Ok(Self {
            config: Mutex::new(PipelineConfig::default()),
            conn: Mutex::new(conn),
            last_scheduled_date: Mutex::new(None),
        })
    }

    pub fn get_config(&self) -> PipelineConfig {
        self.config.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn update_config(&self, cfg: PipelineConfig) -> PipelineConfig {
        if let Ok(mut g) = self.config.lock() {
            *g = cfg.clone();
        }
        cfg
    }

    /// Execute one full post-close pipeline pass:
    /// 1. Load latest local market bars for configured symbols.
    /// 2. Compute 20-bar realized volatility & inverse-vol Risk-Parity target rebalance orders.
    /// 3. Format next-day trading checklist & dispatch via Webhook (or dry-run preview).
    /// 4. Persist execution log into SQLite.
    pub fn run_once(
        &self,
        data_dir: &Path,
        _registry: &StrategyRegistry,
        trigger_mode: &str,
    ) -> Result<PipelineRunRecord, String> {
        let cfg = self.get_config();
        let instruments = ensure_default_dataset(data_dir).map_err(|e| e.to_string())?;
        let inst_map: BTreeMap<_, _> = instruments
            .iter()
            .map(|i| (i.symbol.clone(), i.clone()))
            .collect();

        let target_symbols = if cfg.symbols.is_empty() {
            instruments.iter().take(4).map(|i| i.symbol.clone()).collect()
        } else {
            cfg.symbols.clone()
        };

        let mut assets = Vec::new();
        for sym in &target_symbols {
            let csv_path = data_dir.join(format!("{sym}.csv"));
            if !csv_path.exists() {
                continue;
            }
            if let Ok(bars) = load_bars_from_csv(&csv_path) {
                if let Some(last) = bars.last() {
                    let vol = estimate_recent_volatility(&bars, 20);
                    let sector = infer_sector(sym);
                    assets.push(PortfolioAssetRisk {
                        symbol: sym.clone(),
                        sector,
                        volatility: vol,
                        last_price: last.close,
                        current_qty: Decimal::ZERO,
                    });
                }
            }
        }

        let limits = PortfolioRiskLimits {
            max_symbol_weight: cfg.max_symbol_weight,
            max_sector_weight: cfg.max_sector_weight,
            target_gross_exposure: Decimal::new(95, 2),
        };
        let plan = compute_risk_parity_rebalance(cfg.initial_capital, &assets, &limits, &inst_map);

        let mut lines = vec![format!(
            "策略: {} | 标的数: {} | 拟生成调仓单: {} 笔",
            cfg.strategy_name,
            assets.len(),
            plan.orders.len()
        )];
        for row in &plan.rows {
            lines.push(format!(
                "- {} [{}] 目标权重 {:.1}% | 建议 {} {} 股/手",
                row.symbol,
                row.sector,
                (row.capped_target_weight * Decimal::from(100)).round_dp(1),
                row.action,
                row.delta_qty.abs()
            ));
        }
        if !plan.clipped_warnings.is_empty() {
            lines.push(format!("风控提示: {}", plan.clipped_warnings.join("; ")));
        }
        let summary_text = lines.join("\n");

        let alert_resp = send_webhook_alert(&WebhookAlertRequest {
            channel: cfg.webhook_channel.clone(),
            webhook_url: cfg.webhook_url.clone(),
            title: format!("收盘后自动调仓信号 ({})", Local::now().format("%Y-%m-%d")),
            message: summary_text.clone(),
        });

        let orders_json = serde_json::to_string(&plan.orders).unwrap_or_else(|_| "[]".to_string());
        let orders_preview = serde_json::to_value(&plan.orders).unwrap_or(serde_json::json!([]));
        let run_at = Utc::now().to_rfc3339();
        let status = if assets.is_empty() {
            "no_market_data".to_string()
        } else {
            "completed".to_string()
        };

        let id = {
            let conn = self
                .conn
                .lock()
                .map_err(|_| "pipeline db lock poisoned".to_string())?;
            conn.execute(
                "INSERT INTO pipeline_runs
                 (run_at, trigger_mode, status, symbols_count, signals_generated, webhook_delivered, summary_text, orders_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    run_at,
                    trigger_mode,
                    status,
                    assets.len() as i64,
                    plan.orders.len() as i64,
                    if alert_resp.delivered { 1i64 } else { 0i64 },
                    summary_text,
                    orders_json
                ],
            )
            .map_err(|e| format!("insert pipeline run failed: {e}"))?;
            conn.last_insert_rowid()
        };

        Ok(PipelineRunRecord {
            id,
            run_at,
            trigger_mode: trigger_mode.to_string(),
            status,
            symbols_count: assets.len(),
            signals_generated: plan.orders.len(),
            webhook_delivered: alert_resp.delivered,
            summary_text,
            orders_preview,
        })
    }

    pub fn list_history(&self, limit: usize) -> Result<Vec<PipelineRunRecord>, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "pipeline db lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, run_at, trigger_mode, status, symbols_count, signals_generated,
                        webhook_delivered, summary_text, orders_json
                 FROM pipeline_runs ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| format!("prepare pipeline history failed: {e}"))?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                let orders_raw: String = r.get(8)?;
                let orders_preview =
                    serde_json::from_str(&orders_raw).unwrap_or(serde_json::json!([]));
                Ok(PipelineRunRecord {
                    id: r.get(0)?,
                    run_at: r.get(1)?,
                    trigger_mode: r.get(2)?,
                    status: r.get(3)?,
                    symbols_count: r.get::<_, i64>(4)? as usize,
                    signals_generated: r.get::<_, i64>(5)? as usize,
                    webhook_delivered: r.get::<_, i64>(6)? != 0,
                    summary_text: r.get(7)?,
                    orders_preview,
                })
            })
            .map_err(|e| format!("query pipeline history failed: {e}"))?;

        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| format!("row parse error: {e}"))?);
        }
        Ok(out)
    }

    /// Background Tokio scheduler that triggers `run_once` once per day at `schedule_hhmm` when enabled.
    pub fn spawn_scheduler(
        self: Arc<Self>,
        data_dir: PathBuf,
        registry: Arc<StrategyRegistry>,
    ) {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(std::time::Duration::from_secs(30));
            loop {
                ticker.tick().await;
                let cfg = self.get_config();
                if !cfg.enabled {
                    continue;
                }
                let now = Local::now();
                let today = now.format("%Y-%m-%d").to_string();
                let hhmm = now.format("%H:%M").to_string();
                if hhmm == cfg.schedule_hhmm {
                    let should_run = {
                        let mut guard = self.last_scheduled_date.lock().unwrap();
                        if guard.as_deref() != Some(today.as_str()) {
                            *guard = Some(today);
                            true
                        } else {
                            false
                        }
                    };
                    if should_run {
                        let mgr = self.clone();
                        let dir = data_dir.clone();
                        let reg = registry.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            if let Err(e) = mgr.run_once(&dir, &reg, "scheduled") {
                                tracing::warn!("scheduled pipeline run failed: {e}");
                            }
                        })
                        .await;
                    }
                }
            }
        });
    }
}

fn estimate_recent_volatility(bars: &[quant_core::Bar], window: usize) -> Decimal {
    if bars.len() < 3 {
        return Decimal::new(20, 2);
    }
    let start = bars.len().saturating_sub(window + 1);
    let slice = &bars[start..];
    let mut abs_rets = Vec::new();
    for w in slice.windows(2) {
        if w[0].close > Decimal::ZERO {
            abs_rets.push(((w[1].close - w[0].close) / w[0].close).abs());
        }
    }
    if abs_rets.is_empty() {
        return Decimal::new(20, 2);
    }
    let mean_abs: Decimal =
        abs_rets.iter().copied().sum::<Decimal>() / Decimal::from(abs_rets.len() as u64);
    // Annualize approximate daily MAD volatility (~ sqrt(252) * 1.2533 ≈ 19.9) strictly in Decimal.
    (mean_abs * Decimal::new(199, 1)).max(Decimal::new(5, 2)).round_dp(4)
}

fn infer_sector(symbol: &str) -> String {
    if symbol.starts_with("600519") {
        "Consumer".to_string()
    } else if symbol.starts_with("000001") || symbol.starts_with("600036") {
        "Finance".to_string()
    } else if symbol.contains("CFFEX") {
        "IndexFuture".to_string()
    } else if symbol.contains("SHFE") || symbol.contains("DCE") {
        "CommodityFuture".to_string()
    } else {
        "General".to_string()
    }
}
