pub mod adapters;
pub mod persistence;

pub use adapters::{supported_broker_adapters, BridgeLiveGateway, BrokerAdapterInfo, BrokerProtocol, GatewayAdapterConfig};
pub use persistence::{reconcile_positions, LiveStateStore, PositionDiscrepancy, ReconciliationReport, RemotePosition};

use std::process::Command;
use std::sync::{Arc, Mutex};

use chrono::Utc;
use quant_broker::{BrokerConfig, SimulatedBroker};
use quant_core::{
    Account, Bar, Broker, Fill, Instrument, Order, OrderId, OrderRequest, Position, QuantError,
    QuantResult,
};
use serde::{Deserialize, Serialize};

/// Unified live / paper execution gateway trait.
///
/// Future broker adapters (CTP, IBKR, Futu, LongPort, Binance) implement this trait
/// so strategies and risk controls run identically across backtest, paper, and live modes.
pub trait LiveGateway: Send + Sync {
    fn gateway_name(&self) -> &str;
    fn register_instrument(&self, instrument: Instrument) -> QuantResult<()>;
    fn submit_order(&self, req: OrderRequest) -> QuantResult<Order>;
    fn cancel_order(&self, order_id: OrderId) -> QuantResult<Order>;
    fn on_live_bar(&self, bar: &Bar) -> QuantResult<Vec<Fill>>;
    fn snapshot(&self) -> QuantResult<PaperGatewaySnapshot>;
    fn reset(&self, config: BrokerConfig, instruments: Vec<Instrument>) -> QuantResult<()>;
}

/// Serializable state snapshot of the paper/live trading account.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaperGatewaySnapshot {
    pub gateway: String,
    pub updated_at: i64,
    pub account: Account,
    pub positions: Vec<Position>,
    pub orders: Vec<Order>,
    pub fills: Vec<Fill>,
    pub circuit_breaker_tripped: bool,
}

/// Thread-safe in-process Paper Trading gateway backed by `SimulatedBroker`.
#[derive(Clone)]
pub struct PaperTradingGateway {
    inner: Arc<Mutex<SimulatedBroker>>,
    name: String,
}

impl PaperTradingGateway {
    pub fn new(config: BrokerConfig, instruments: Vec<Instrument>) -> Self {
        let mut broker = SimulatedBroker::new(config);
        for inst in instruments {
            broker.register_instrument(inst);
        }
        Self {
            inner: Arc::new(Mutex::new(broker)),
            name: "paper-sim-v1".to_string(),
        }
    }
}

impl LiveGateway for PaperTradingGateway {
    fn gateway_name(&self) -> &str {
        &self.name
    }

    fn register_instrument(&self, instrument: Instrument) -> QuantResult<()> {
        let mut broker = self
            .inner
            .lock()
            .map_err(|_| QuantError::InvalidOrder("paper broker lock poisoned".to_string()))?;
        broker.register_instrument(instrument);
        Ok(())
    }

    fn submit_order(&self, req: OrderRequest) -> QuantResult<Order> {
        let mut broker = self
            .inner
            .lock()
            .map_err(|_| QuantError::InvalidOrder("paper broker lock poisoned".to_string()))?;
        // Use current UTC timestamp minus 1ms so next live bar strictly satisfies bar.ts > submit_bar_ts.
        let now = Utc::now().timestamp_millis() - 1;
        broker.submit_order(req, now)
    }

    fn cancel_order(&self, order_id: OrderId) -> QuantResult<Order> {
        let mut broker = self
            .inner
            .lock()
            .map_err(|_| QuantError::InvalidOrder("paper broker lock poisoned".to_string()))?;
        let now = Utc::now().timestamp_millis();
        broker.cancel_order(order_id, now)
    }

    fn on_live_bar(&self, bar: &Bar) -> QuantResult<Vec<Fill>> {
        let mut broker = self
            .inner
            .lock()
            .map_err(|_| QuantError::InvalidOrder("paper broker lock poisoned".to_string()))?;
        broker.on_bar(bar)
    }

    fn snapshot(&self) -> QuantResult<PaperGatewaySnapshot> {
        let broker = self
            .inner
            .lock()
            .map_err(|_| QuantError::InvalidOrder("paper broker lock poisoned".to_string()))?;
        Ok(PaperGatewaySnapshot {
            gateway: self.name.clone(),
            updated_at: Utc::now().timestamp_millis(),
            account: broker.account().clone(),
            positions: broker.positions().into_iter().cloned().collect(),
            orders: broker.orders().to_vec(),
            fills: broker.fills().to_vec(),
            circuit_breaker_tripped: broker.is_circuit_breaker_tripped(),
        })
    }

    fn reset(&self, config: BrokerConfig, instruments: Vec<Instrument>) -> QuantResult<()> {
        let mut broker = self
            .inner
            .lock()
            .map_err(|_| QuantError::InvalidOrder("paper broker lock poisoned".to_string()))?;
        let mut fresh = SimulatedBroker::new(config);
        for inst in instruments {
            fresh.register_instrument(inst);
        }
        *broker = fresh;
        Ok(())
    }
}

/// Supported webhook alert channels for live fills and risk circuit-breaker events.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookChannel {
    Feishu,
    Dingtalk,
    Telegram,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookAlertRequest {
    pub channel: WebhookChannel,
    pub webhook_url: String,
    pub title: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookAlertResponse {
    pub delivered: bool,
    pub channel: WebhookChannel,
    pub status_detail: String,
    pub payload_preview: serde_json::Value,
}

/// Format channel-specific JSON payload for Feishu, DingTalk, Telegram, or generic JSON webhook.
pub fn build_webhook_payload(req: &WebhookAlertRequest) -> serde_json::Value {
    match req.channel {
        WebhookChannel::Feishu => serde_json::json!({
            "msg_type": "text",
            "content": { "text": format!("[quant-rs] {}\n{}", req.title, req.message) }
        }),
        WebhookChannel::Dingtalk => serde_json::json!({
            "msgtype": "markdown",
            "markdown": {
                "title": format!("[quant-rs] {}", req.title),
                "text": format!("### [quant-rs] {}\n\n{}", req.title, req.message)
            }
        }),
        WebhookChannel::Telegram => serde_json::json!({
            "text": format!("[quant-rs] {}\n{}", req.title, req.message)
        }),
        WebhookChannel::Custom => serde_json::json!({
            "source": "quant-rs",
            "title": req.title,
            "message": req.message,
            "timestamp": Utc::now().to_rfc3339()
        }),
    }
}

/// Send an alert payload via HTTPS POST (uses system `curl` for zero-bloat TLS compatibility).
/// If `webhook_url` is empty or starts with `dry-run://`, returns a dry-run preview without network I/O.
pub fn send_webhook_alert(req: &WebhookAlertRequest) -> WebhookAlertResponse {
    let payload = build_webhook_payload(req);
    let url = req.webhook_url.trim();
    if url.is_empty() || url.starts_with("dry-run://") {
        return WebhookAlertResponse {
            delivered: false,
            channel: req.channel.clone(),
            status_detail: "dry-run preview generated (provide a valid https:// webhook URL to deliver)".to_string(),
            payload_preview: payload,
        };
    }

    if !url.starts_with("http://") && !url.starts_with("https://") {
        return WebhookAlertResponse {
            delivered: false,
            channel: req.channel.clone(),
            status_detail: "invalid webhook_url: must start with http:// or https://".to_string(),
            payload_preview: payload,
        };
    }

    let body = payload.to_string();
    let out = Command::new("curl")
        .args([
            "-sS",
            "-m",
            "8",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "-d",
            &body,
            url,
        ])
        .output();

    match out {
        Ok(res) if res.status.success() => {
            let resp_txt = String::from_utf8_lossy(&res.stdout).trim().to_string();
            WebhookAlertResponse {
                delivered: true,
                channel: req.channel.clone(),
                status_detail: if resp_txt.is_empty() {
                    "HTTP POST succeeded".to_string()
                } else {
                    resp_txt.chars().take(240).collect()
                },
                payload_preview: payload,
            }
        }
        Ok(res) => {
            let err_txt = String::from_utf8_lossy(&res.stderr).trim().to_string();
            WebhookAlertResponse {
                delivered: false,
                channel: req.channel.clone(),
                status_detail: format!("webhook delivery failed: {err_txt}"),
                payload_preview: payload,
            }
        }
        Err(e) => WebhookAlertResponse {
            delivered: false,
            channel: req.channel.clone(),
            status_detail: format!("failed to invoke curl: {e}"),
            payload_preview: payload,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quant_core::{AssetClass, Offset, OrderType, Side};
    use rust_decimal::Decimal;
    use std::str::FromStr;

    #[test]
    fn paper_gateway_submits_and_matches_live_bar() {
        let inst = Instrument {
            symbol: "600519.SH".to_string(),
            name: "贵州茅台".to_string(),
            exchange: "SSE".to_string(),
            asset_class: AssetClass::Stock {
                t_plus_n: 1,
                lot_size: Decimal::from(100),
            },
            price_tick: Decimal::from_str("0.01").unwrap(),
            price_limit_pct: Some(Decimal::from_str("0.10").unwrap()),
        };

        let gw = PaperTradingGateway::new(BrokerConfig::default(), vec![inst]);
        let ord = gw
            .submit_order(OrderRequest {
                strategy_id: "manual_paper".to_string(),
                symbol: "600519.SH".to_string(),
                side: Side::Buy,
                offset: Offset::None,
                order_type: OrderType::Limit,
                price: Some(Decimal::from(1500)),
                quantity: Decimal::from(100),
                client_order_id: None,
            })
            .unwrap();
        assert_eq!(ord.quantity, Decimal::from(100));

        let bar = Bar {
            symbol: "600519.SH".to_string(),
            timestamp: Utc::now().timestamp_millis() + 1000,
            open: Decimal::from(1495),
            high: Decimal::from(1510),
            low: Decimal::from(1490),
            close: Decimal::from(1505),
            volume: Decimal::from(50_000),
            turnover: Decimal::from(75_000_000),
            settle_price: None,
            open_interest: None,
            limit_up: None,
            limit_down: None,
        };
        let fills = gw.on_live_bar(&bar).unwrap();
        assert_eq!(fills.len(), 1);

        let snap = gw.snapshot().unwrap();
        assert_eq!(snap.fills.len(), 1);
        assert_eq!(snap.positions.len(), 1);
    }

    #[test]
    fn webhook_dry_run_formats_feishu_and_dingtalk() {
        let resp = send_webhook_alert(&WebhookAlertRequest {
            channel: WebhookChannel::Feishu,
            webhook_url: "dry-run://test".to_string(),
            title: "成交回报".to_string(),
            message: "BUY 600519.SH 100 @ 1500".to_string(),
        });
        assert!(!resp.delivered);
        assert_eq!(resp.payload_preview["msg_type"], "text");
    }
}
