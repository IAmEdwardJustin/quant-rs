use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use quant_core::{Fill, Order, Position, QuantError, QuantResult, Side};
use rusqlite::{params, Connection};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// External / remote broker position reported during startup or reconnect reconciliation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemotePosition {
    pub symbol: String,
    pub direction: String,
    pub quantity: Decimal,
    pub avg_price: Decimal,
}

/// Discrepancy detected between local persisted state and remote broker account.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PositionDiscrepancy {
    pub symbol: String,
    pub direction: String,
    pub local_qty: Decimal,
    pub remote_qty: Decimal,
    pub delta_qty: Decimal,
    pub status: String,
}

/// Complete crash-recovery reconciliation report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconciliationReport {
    pub matched_count: usize,
    pub mismatch_count: usize,
    pub is_clean: bool,
    pub discrepancies: Vec<PositionDiscrepancy>,
}

fn side_to_direction(side: Side) -> &'static str {
    match side {
        Side::Buy => "long",
        Side::Sell => "short",
    }
}

/// Compare local persisted positions against remote broker positions to detect drift after crashes or disconnects.
pub fn reconcile_positions(
    local_positions: &[Position],
    remote_positions: &[RemotePosition],
) -> ReconciliationReport {
    let mut local_map: BTreeMap<(String, String), Decimal> = BTreeMap::new();
    for p in local_positions {
        if !p.quantity.is_zero() {
            let dir = side_to_direction(p.side).to_string();
            *local_map.entry((p.symbol.clone(), dir)).or_insert(Decimal::ZERO) += p.quantity;
        }
    }

    let mut remote_map: BTreeMap<(String, String), Decimal> = BTreeMap::new();
    for rp in remote_positions {
        if !rp.quantity.is_zero() {
            let dir = match rp.direction.trim().to_lowercase().as_str() {
                "buy" | "long" => "long".to_string(),
                "sell" | "short" => "short".to_string(),
                other => other.to_string(),
            };
            *remote_map.entry((rp.symbol.clone(), dir)).or_insert(Decimal::ZERO) += rp.quantity;
        }
    }

    let mut all_keys = std::collections::BTreeSet::new();
    for k in local_map.keys() {
        all_keys.insert(k.clone());
    }
    for k in remote_map.keys() {
        all_keys.insert(k.clone());
    }

    let mut matched_count = 0usize;
    let mut discrepancies = Vec::new();

    for (symbol, direction) in all_keys {
        let local_qty = *local_map
            .get(&(symbol.clone(), direction.clone()))
            .unwrap_or(&Decimal::ZERO);
        let remote_qty = *remote_map
            .get(&(symbol.clone(), direction.clone()))
            .unwrap_or(&Decimal::ZERO);
        let delta_qty = remote_qty - local_qty;

        if delta_qty.is_zero() {
            matched_count += 1;
        } else {
            let status = if local_qty.is_zero() {
                "unexpected_remote_position"
            } else if remote_qty.is_zero() {
                "missing_on_broker"
            } else {
                "quantity_mismatch"
            };
            discrepancies.push(PositionDiscrepancy {
                symbol,
                direction,
                local_qty,
                remote_qty,
                delta_qty,
                status: status.to_string(),
            });
        }
    }

    ReconciliationReport {
        matched_count,
        mismatch_count: discrepancies.len(),
        is_clean: discrepancies.is_empty(),
        discrepancies,
    }
}

/// SQLite-backed persistent journal for live/paper orders, fills, and positions (crash recovery).
pub struct LiveStateStore {
    conn: Mutex<Connection>,
}

impl LiveStateStore {
    pub fn open<P: AsRef<Path>>(path: P) -> QuantResult<Self> {
        if let Some(parent) = path.as_ref().parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)
            .map_err(|e| QuantError::DataError(format!("failed to open live state db: {e}")))?;
        Self::init_schema(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn open_in_memory() -> QuantResult<Self> {
        let conn = Connection::open_in_memory()
            .map_err(|e| QuantError::DataError(format!("failed to open in-memory live db: {e}")))?;
        Self::init_schema(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn init_schema(conn: &Connection) -> QuantResult<()> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS live_orders (
                order_id INTEGER PRIMARY KEY,
                gateway TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS live_fills (
                fill_id INTEGER PRIMARY KEY AUTOINCREMENT,
                gateway TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS live_positions (
                pos_key TEXT PRIMARY KEY,
                gateway TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );",
        )
        .map_err(|e| QuantError::DataError(format!("failed to init live state schema: {e}")))?;
        Ok(())
    }

    pub fn upsert_order(&self, gateway: &str, order: &Order) -> QuantResult<()> {
        let json = serde_json::to_string(order)
            .map_err(|e| QuantError::DataError(format!("serialize order failed: {e}")))?;
        let conn = self
            .conn
            .lock()
            .map_err(|_| QuantError::DataError("live state db lock poisoned".to_string()))?;
        conn.execute(
            "INSERT INTO live_orders (order_id, gateway, payload_json, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(order_id) DO UPDATE SET
                gateway = excluded.gateway,
                payload_json = excluded.payload_json,
                updated_at = excluded.updated_at",
            params![order.order_id as i64, gateway, json, order.updated_at],
        )
        .map_err(|e| QuantError::DataError(format!("upsert live order failed: {e}")))?;
        Ok(())
    }

    pub fn append_fill(&self, gateway: &str, fill: &Fill) -> QuantResult<()> {
        let json = serde_json::to_string(fill)
            .map_err(|e| QuantError::DataError(format!("serialize fill failed: {e}")))?;
        let conn = self
            .conn
            .lock()
            .map_err(|_| QuantError::DataError("live state db lock poisoned".to_string()))?;
        conn.execute(
            "INSERT INTO live_fills (gateway, payload_json, created_at) VALUES (?1, ?2, ?3)",
            params![gateway, json, fill.timestamp],
        )
        .map_err(|e| QuantError::DataError(format!("append live fill failed: {e}")))?;
        Ok(())
    }

    pub fn save_positions(&self, gateway: &str, positions: &[Position], ts: i64) -> QuantResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| QuantError::DataError("live state db lock poisoned".to_string()))?;
        conn.execute("DELETE FROM live_positions WHERE gateway = ?1", params![gateway])
            .map_err(|e| QuantError::DataError(format!("clear live positions failed: {e}")))?;
        for pos in positions {
            let key = format!(
                "{}:{}:{}:{}",
                gateway,
                pos.strategy_id,
                pos.symbol,
                side_to_direction(pos.side)
            );
            let json = serde_json::to_string(pos)
                .map_err(|e| QuantError::DataError(format!("serialize position failed: {e}")))?;
            conn.execute(
                "INSERT INTO live_positions (pos_key, gateway, payload_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![key, gateway, json, ts],
            )
            .map_err(|e| QuantError::DataError(format!("insert live position failed: {e}")))?;
        }
        Ok(())
    }

    pub fn load_orders(&self, gateway: &str) -> QuantResult<Vec<Order>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| QuantError::DataError("live state db lock poisoned".to_string()))?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM live_orders WHERE gateway = ?1 ORDER BY order_id ASC")
            .map_err(|e| QuantError::DataError(format!("prepare load_orders failed: {e}")))?;
        let rows = stmt
            .query_map(params![gateway], |r| r.get::<_, String>(0))
            .map_err(|e| QuantError::DataError(format!("query load_orders failed: {e}")))?;
        let mut out = Vec::new();
        for row in rows {
            let s = row.map_err(|e| QuantError::DataError(format!("row error: {e}")))?;
            let order: Order = serde_json::from_str(&s)
                .map_err(|e| QuantError::DataError(format!("deserialize order failed: {e}")))?;
            out.push(order);
        }
        Ok(out)
    }

    pub fn load_positions(&self, gateway: &str) -> QuantResult<Vec<Position>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| QuantError::DataError("live state db lock poisoned".to_string()))?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM live_positions WHERE gateway = ?1")
            .map_err(|e| QuantError::DataError(format!("prepare load_positions failed: {e}")))?;
        let rows = stmt
            .query_map(params![gateway], |r| r.get::<_, String>(0))
            .map_err(|e| QuantError::DataError(format!("query load_positions failed: {e}")))?;
        let mut out = Vec::new();
        for row in rows {
            let s = row.map_err(|e| QuantError::DataError(format!("row error: {e}")))?;
            let pos: Position = serde_json::from_str(&s)
                .map_err(|e| QuantError::DataError(format!("deserialize position failed: {e}")))?;
            out.push(pos);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quant_core::{Offset, OrderStatus, OrderType};
    use std::str::FromStr;

    #[test]
    fn live_state_store_persists_orders_positions_and_reconciles_diffs() {
        let store = LiveStateStore::open_in_memory().unwrap();
        let order = Order {
            order_id: 1,
            client_order_id: Some("c1".to_string()),
            strategy_id: "s1".to_string(),
            symbol: "600519.SH".to_string(),
            side: Side::Buy,
            offset: Offset::None,
            order_type: OrderType::Limit,
            price: Some(Decimal::from(1500)),
            quantity: Decimal::from(200),
            filled_quantity: Decimal::from(200),
            avg_fill_price: Decimal::from(1500),
            status: OrderStatus::Filled,
            created_at: 1000,
            updated_at: 2000,
            submit_bar_ts: 1000,
            reject_reason: None,
        };
        store.upsert_order("qmt-bridge", &order).unwrap();
        assert_eq!(store.load_orders("qmt-bridge").unwrap().len(), 1);

        let mut pos = Position::empty("s1", "600519.SH", Side::Buy);
        pos.quantity = Decimal::from(200);
        pos.available_quantity = Decimal::from(200);
        pos.yesterday_quantity = Decimal::from(200);
        pos.avg_cost = Decimal::from(1500);
        pos.last_price = Decimal::from(1500);
        pos.market_value = Decimal::from(300_000);

        store.save_positions("qmt-bridge", &[pos], 2000).unwrap();
        let reloaded = store.load_positions("qmt-bridge").unwrap();
        assert_eq!(reloaded.len(), 1);

        let remote = vec![
            RemotePosition {
                symbol: "600519.SH".to_string(),
                direction: "long".to_string(),
                quantity: Decimal::from_str("300").unwrap(),
                avg_price: Decimal::from(1510),
            },
            RemotePosition {
                symbol: "IF2506.CFFEX".to_string(),
                direction: "short".to_string(),
                quantity: Decimal::from(1),
                avg_price: Decimal::from(3900),
            },
        ];

        let report = reconcile_positions(&reloaded, &remote);
        assert!(!report.is_clean);
        assert_eq!(report.mismatch_count, 2);
        assert_eq!(report.discrepancies[0].status, "quantity_mismatch");
        assert_eq!(report.discrepancies[1].status, "unexpected_remote_position");
    }
}
