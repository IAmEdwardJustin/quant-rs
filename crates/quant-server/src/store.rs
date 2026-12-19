use std::path::Path;
use std::sync::Mutex;

use chrono::Utc;
use quant_analytics::PerformanceMetrics;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

/// Persisted backtest experiment snapshot stored in SQLite (`data/experiments.db`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperimentRecord {
    pub id: i64,
    pub created_at: String,
    pub label: String,
    pub notes: String,
    pub symbols: Vec<String>,
    pub strategies: Vec<String>,
    pub total_return: String,
    pub annualized_return: String,
    pub sharpe_ratio: String,
    pub calmar_ratio: String,
    pub max_drawdown: String,
    pub win_rate: String,
    pub total_trades: usize,
    pub final_equity: String,
    pub config_json: String,
}

pub struct ExperimentStore {
    conn: Mutex<Connection>,
}

impl ExperimentStore {
    pub fn open(db_path: &Path) -> Result<Self, String> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create experiments db dir failed: {e}"))?;
        }
        let conn =
            Connection::open(db_path).map_err(|e| format!("open sqlite db failed: {e}"))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS experiments (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                label TEXT NOT NULL,
                notes TEXT NOT NULL,
                symbols_json TEXT NOT NULL,
                strategies_json TEXT NOT NULL,
                total_return TEXT NOT NULL,
                annualized_return TEXT NOT NULL,
                sharpe_ratio TEXT NOT NULL,
                calmar_ratio TEXT NOT NULL,
                max_drawdown TEXT NOT NULL,
                win_rate TEXT NOT NULL,
                total_trades INTEGER NOT NULL,
                final_equity TEXT NOT NULL,
                config_json TEXT NOT NULL
            );",
        )
        .map_err(|e| format!("init experiments table failed: {e}"))?;

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn save_run(
        &self,
        label: &str,
        notes: &str,
        symbols: &[String],
        strategies: &[String],
        metrics: &PerformanceMetrics,
        config_json: &str,
    ) -> Result<i64, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "experiments db lock poisoned".to_string())?;
        let now = Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let sym_json = serde_json::to_string(symbols).unwrap_or_else(|_| "[]".to_string());
        let strat_json = serde_json::to_string(strategies).unwrap_or_else(|_| "[]".to_string());

        conn.execute(
            "INSERT INTO experiments (
                created_at, label, notes, symbols_json, strategies_json,
                total_return, annualized_return, sharpe_ratio, calmar_ratio,
                max_drawdown, win_rate, total_trades, final_equity, config_json
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                now,
                label,
                notes,
                sym_json,
                strat_json,
                metrics.total_return.to_string(),
                metrics.annualized_return.to_string(),
                metrics.sharpe_ratio.to_string(),
                metrics.calmar_ratio.to_string(),
                metrics.max_drawdown.to_string(),
                metrics.win_rate.to_string(),
                metrics.total_trades as i64,
                metrics.final_equity.to_string(),
                config_json,
            ],
        )
        .map_err(|e| format!("insert experiment failed: {e}"))?;

        Ok(conn.last_insert_rowid())
    }

    pub fn list_recent(&self, limit: usize) -> Result<Vec<ExperimentRecord>, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "experiments db lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, created_at, label, notes, symbols_json, strategies_json,
                        total_return, annualized_return, sharpe_ratio, calmar_ratio,
                        max_drawdown, win_rate, total_trades, final_equity, config_json
                 FROM experiments
                 ORDER BY id DESC
                 LIMIT ?1",
            )
            .map_err(|e| format!("prepare list experiments failed: {e}"))?;

        let rows = stmt
            .query_map(params![limit as i64], |r| {
                let sym_raw: String = r.get(4)?;
                let strat_raw: String = r.get(5)?;
                Ok(ExperimentRecord {
                    id: r.get(0)?,
                    created_at: r.get(1)?,
                    label: r.get(2)?,
                    notes: r.get(3)?,
                    symbols: serde_json::from_str(&sym_raw).unwrap_or_default(),
                    strategies: serde_json::from_str(&strat_raw).unwrap_or_default(),
                    total_return: r.get(6)?,
                    annualized_return: r.get(7)?,
                    sharpe_ratio: r.get(8)?,
                    calmar_ratio: r.get(9)?,
                    max_drawdown: r.get(10)?,
                    win_rate: r.get(11)?,
                    total_trades: r.get::<_, i64>(12)?.max(0) as usize,
                    final_equity: r.get(13)?,
                    config_json: r.get(14)?,
                })
            })
            .map_err(|e| format!("query experiments failed: {e}"))?;

        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| format!("read experiment row failed: {e}"))?);
        }
        Ok(out)
    }

    pub fn delete(&self, id: i64) -> Result<bool, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "experiments db lock poisoned".to_string())?;
        let affected = conn
            .execute("DELETE FROM experiments WHERE id = ?1", params![id])
            .map_err(|e| format!("delete experiment failed: {e}"))?;
        Ok(affected > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;

    #[test]
    fn sqlite_experiment_store_save_list_delete() {
        let db = std::env::temp_dir().join("quant_rs_test_experiments.db");
        let _ = std::fs::remove_file(&db);
        let store = ExperimentStore::open(&db).unwrap();

        let metrics = PerformanceMetrics {
            initial_capital: Decimal::from(1_000_000),
            final_equity: Decimal::from(1_150_000),
            total_return: Decimal::new(15, 2),
            annualized_return: Decimal::new(14, 2),
            sharpe_ratio: Decimal::new(125, 2),
            calmar_ratio: Decimal::new(110, 2),
            max_drawdown: Decimal::new(8, 2),
            win_rate: Decimal::new(55, 2),
            profit_loss_ratio: Decimal::new(140, 2),
            total_trades: 24,
            closing_trades: 12,
            total_commission: Decimal::from(500),
            total_stamp_duty: Decimal::from(300),
            benchmark_return: None,
            excess_return: None,
            alpha: None,
            beta: None,
            information_ratio: None,
        };

        let id = store
            .save_run(
                "baseline-v1",
                "dual ma + breakout",
                &["600519.SH".to_string()],
                &["dual_ma_stock".to_string()],
                &metrics,
                "{}",
            )
            .unwrap();
        let list = store.list_recent(10).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, id);
        assert_eq!(list[0].label, "baseline-v1");
        assert!(store.delete(id).unwrap());
        assert!(store.list_recent(10).unwrap().is_empty());

        let _ = std::fs::remove_file(&db);
    }
}
