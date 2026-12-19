use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::str::FromStr;
use std::sync::Mutex;

use quant_core::{
    Bar, Fill, Offset, OrderRequest, OrderType, QuantError, QuantResult, Side, Strategy,
    StrategyContext,
};
use quant_strategies::StrategyMeta;
use rust_decimal::Decimal;
use serde::Deserialize;

/// Locate a real local Python 3 interpreter (avoiding Windows Store `python3.exe` empty stubs).
pub fn find_python_command() -> Option<(String, Vec<String>)> {
    if let Ok(custom) = std::env::var("QUANT_PYTHON_BIN") {
        let trimmed = custom.trim().to_string();
        if !trimmed.is_empty() {
            return Some((trimmed, Vec::new()));
        }
    }

    // Prefer `python` and `py -3` first on Windows to avoid the Microsoft Store `python3.exe` alias.
    #[cfg(target_os = "windows")]
    let candidates: &[(&str, &[&str])] = &[
        ("python", &[]),
        ("py", &["-3"]),
        ("python3", &[]),
    ];
    #[cfg(not(target_os = "windows"))]
    let candidates: &[(&str, &[&str])] = &[
        ("python3", &[]),
        ("python", &[]),
        ("py", &["-3"]),
    ];

    for (bin, args) in candidates {
        let out = Command::new(bin)
            .args(*args)
            .arg("--version")
            .env("PYTHONUTF8", "1")
            .output();
        if let Ok(res) = out {
            if res.status.success() {
                let ver = format!(
                    "{} {}",
                    String::from_utf8_lossy(&res.stdout),
                    String::from_utf8_lossy(&res.stderr)
                );
                if ver.contains("Python 3.") {
                    return Some((
                        bin.to_string(),
                        args.iter().map(|s| s.to_string()).collect(),
                    ));
                }
            }
        }
    }
    None
}

/// Pure-Rust filesystem fallback so uploaded `.py` strategies always appear in the UI even if
/// Python is not yet configured in PATH.
fn fallback_scan_py_files(py_dir: &Path, reason: &str) -> Vec<StrategyMeta> {
    let Ok(entries) = std::fs::read_dir(py_dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().and_then(|e| e.to_str()) == Some("py")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| !n.starts_with('_') && n != "base.py")
                    .unwrap_or(false)
        })
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("custom_py")
                .to_string();
            StrategyMeta {
                name: stem.clone(),
                display_name: format!("{stem} (Python)"),
                kind: "python".to_string(),
                description: format!("Python 策略文件 ({reason})"),
                default_params: serde_json::json!({ "symbol": "600519.SH", "order_quantity": "100" }),
                source_path: Some(p.to_string_lossy().to_string()),
            }
        })
        .collect()
}

/// Discover `.py` strategy metadata in `py_dir` via `_runner.py --discover` with pure-Rust fallback.
pub fn discover_python_strategies_subprocess(py_dir: &Path) -> Vec<StrategyMeta> {
    let runner = py_dir.join("_runner.py");
    if !runner.exists() {
        return fallback_scan_py_files(py_dir, "缺少 _runner.py");
    }
    let Some((bin, prefix_args)) = find_python_command() else {
        return fallback_scan_py_files(py_dir, "未检测到本机 Python 3，安装后即可直接运行");
    };
    let output = Command::new(&bin)
        .args(&prefix_args)
        .arg(&runner)
        .arg("--discover")
        .arg(py_dir)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .output();

    match output {
        Ok(out) if out.status.success() => {
            match serde_json::from_slice::<Vec<StrategyMeta>>(&out.stdout) {
                Ok(metas) => metas,
                Err(e) => {
                    tracing::warn!("failed to parse python discover JSON: {e}");
                    fallback_scan_py_files(py_dir, "元数据解析回退")
                }
            }
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            tracing::warn!("python discover exited with error: {}", err.trim());
            fallback_scan_py_files(py_dir, "策略扫描回退")
        }
        Err(e) => {
            tracing::warn!("failed to invoke python discover: {e}");
            fallback_scan_py_files(py_dir, "Python 调用回退")
        }
    }
}

struct ChildSession {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Drop for ChildSession {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, "{{\"type\":\"stop\"}}");
        let _ = self.stdin.flush();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Debug, Deserialize)]
struct BridgeOrderDto {
    strategy_id: Option<String>,
    symbol: String,
    side: String,
    offset: Option<String>,
    order_type: Option<String>,
    price: Option<String>,
    quantity: String,
    client_order_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct BridgeResponseDto {
    orders: Vec<BridgeOrderDto>,
}

/// Persistent subprocess-backed Python strategy adapter (`Send + Sync`, zero PyO3 DLL dependency).
pub struct SubprocessPyStrategyAdapter {
    id: String,
    session: Mutex<ChildSession>,
}

impl SubprocessPyStrategyAdapter {
    pub fn from_python_file(
        strategy_id: String,
        py_file: &Path,
        params: &serde_json::Value,
    ) -> Result<Self, String> {
        let (bin, prefix_args) = find_python_command().ok_or_else(|| {
            "未检测到本机 Python 3 环境（请安装 Python 3.8+ 并勾选 Add to PATH，或设置环境变量 QUANT_PYTHON_BIN）"
                .to_string()
        })?;

        let runner: PathBuf = py_file
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("_runner.py");
        if !runner.exists() {
            return Err(format!("missing python strategy runner: {}", runner.display()));
        }

        let params_json = serde_json::to_string(params).unwrap_or_else(|_| "{}".to_string());
        let mut child = Command::new(&bin)
            .args(&prefix_args)
            .arg("-u")
            .arg(&runner)
            .arg("--run")
            .arg(py_file)
            .arg(&strategy_id)
            .arg(&params_json)
            .env("PYTHONUTF8", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("failed to spawn python runner ({bin}): {e}"))?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "failed to open python stdin".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "failed to open python stdout".to_string())?;
        let mut reader = BufReader::new(stdout);

        let mut ready_line = String::new();
        reader
            .read_line(&mut ready_line)
            .map_err(|e| format!("failed to read python strategy startup: {e}"))?;
        if !ready_line.contains("\"ready\"") {
            let mut err_buf = String::new();
            if let Some(mut se) = child.stderr.take() {
                let _ = std::io::Read::read_to_string(&mut se, &mut err_buf);
            }
            let _ = child.kill();
            return Err(format!(
                "Python 策略初始化失败: {}",
                if err_buf.trim().is_empty() {
                    ready_line.trim().to_string()
                } else {
                    err_buf.trim().to_string()
                }
            ));
        }

        Ok(Self {
            id: strategy_id,
            session: Mutex::new(ChildSession {
                child,
                stdin,
                stdout: reader,
            }),
        })
    }

    fn dispatch_orders(
        &self,
        orders: Vec<BridgeOrderDto>,
        ctx: &mut dyn StrategyContext,
    ) -> QuantResult<()> {
        for o in orders {
            let side = match o.side.to_lowercase().as_str() {
                "buy" => Side::Buy,
                "sell" => Side::Sell,
                other => {
                    return Err(QuantError::InvalidOrder(format!(
                        "invalid python order side: {other}"
                    )))
                }
            };
            let offset = match o.offset.as_deref().unwrap_or("none").to_lowercase().as_str() {
                "open" => Offset::Open,
                "close" => Offset::Close,
                "close_today" => Offset::CloseToday,
                "close_yesterday" => Offset::CloseYesterday,
                _ => Offset::None,
            };
            let order_type = match o
                .order_type
                .as_deref()
                .unwrap_or("market")
                .to_lowercase()
                .as_str()
            {
                "limit" => OrderType::Limit,
                _ => OrderType::Market,
            };
            let quantity = Decimal::from_str(o.quantity.trim()).map_err(|_| {
                QuantError::InvalidOrder(format!("invalid python quantity: {}", o.quantity))
            })?;
            let price = match o.price {
                Some(p) if !p.trim().is_empty() => {
                    Some(Decimal::from_str(p.trim()).map_err(|_| {
                        QuantError::InvalidOrder(format!("invalid python limit price: {p}"))
                    })?)
                }
                _ => None,
            };

            let req = OrderRequest {
                strategy_id: o.strategy_id.unwrap_or_else(|| self.id.clone()),
                symbol: o.symbol,
                side,
                offset,
                order_type,
                price,
                quantity,
                client_order_id: o.client_order_id,
            };
            let _ = ctx.submit_order(req);
        }
        Ok(())
    }
}

impl Strategy for SubprocessPyStrategyAdapter {
    fn id(&self) -> &str {
        &self.id
    }

    fn on_bar(&mut self, bar: &Bar, ctx: &mut dyn StrategyContext) -> QuantResult<()> {
        let acct = ctx.get_account();
        let mut pos_list = Vec::new();
        for side in [Side::Buy, Side::Sell] {
            if let Some(p) = ctx.get_position(&self.id, &bar.symbol, side) {
                pos_list.push(serde_json::json!({
                    "symbol": p.symbol,
                    "side": if p.side == Side::Buy { "buy" } else { "sell" },
                    "quantity": p.quantity.to_string(),
                    "available_quantity": p.available_quantity.to_string(),
                    "avg_cost": p.avg_cost.to_string(),
                    "unrealized_pnl": p.unrealized_pnl.to_string(),
                }));
            }
        }

        let msg = serde_json::json!({
            "type": "on_bar",
            "current_time": ctx.current_time(),
            "account": {
                "total_equity": acct.total_equity.to_string(),
                "cash": acct.cash.to_string(),
                "available_cash": acct.available_cash.to_string(),
            },
            "positions": pos_list,
            "bar": {
                "symbol": bar.symbol,
                "timestamp": bar.timestamp,
                "open": bar.open.to_string(),
                "high": bar.high.to_string(),
                "low": bar.low.to_string(),
                "close": bar.close.to_string(),
                "volume": bar.volume.to_string(),
            }
        });

        let resp_line = {
            let mut guard = self
                .session
                .lock()
                .map_err(|_| QuantError::InvalidOrder("python bridge lock poisoned".to_string()))?;
            writeln!(guard.stdin, "{msg}")
                .map_err(|e| QuantError::InvalidOrder(format!("python bridge write failed: {e}")))?;
            guard
                .stdin
                .flush()
                .map_err(|e| QuantError::InvalidOrder(format!("python bridge flush failed: {e}")))?;
            let mut line = String::new();
            guard
                .stdout
                .read_line(&mut line)
                .map_err(|e| QuantError::InvalidOrder(format!("python bridge read failed: {e}")))?;
            line
        };

        if let Ok(parsed) = serde_json::from_str::<BridgeResponseDto>(&resp_line) {
            self.dispatch_orders(parsed.orders, ctx)?;
        }
        Ok(())
    }

    fn on_fill(&mut self, fill: &Fill, ctx: &mut dyn StrategyContext) -> QuantResult<()> {
        let acct = ctx.get_account();
        let msg = serde_json::json!({
            "type": "on_fill",
            "current_time": ctx.current_time(),
            "account": {
                "total_equity": acct.total_equity.to_string(),
                "cash": acct.cash.to_string(),
                "available_cash": acct.available_cash.to_string(),
            },
            "positions": [],
            "fill": {
                "symbol": fill.symbol,
                "side": if fill.side == Side::Buy { "buy" } else { "sell" },
                "price": fill.price.to_string(),
                "quantity": fill.quantity.to_string(),
                "realized_pnl": fill.realized_pnl.to_string(),
                "timestamp": fill.timestamp,
            }
        });

        let resp_line = {
            let mut guard = self
                .session
                .lock()
                .map_err(|_| QuantError::InvalidOrder("python bridge lock poisoned".to_string()))?;
            writeln!(guard.stdin, "{msg}")
                .map_err(|e| QuantError::InvalidOrder(format!("python bridge write failed: {e}")))?;
            let _ = guard.stdin.flush();
            let mut line = String::new();
            let _ = guard.stdout.read_line(&mut line);
            line
        };

        if let Ok(parsed) = serde_json::from_str::<BridgeResponseDto>(&resp_line) {
            self.dispatch_orders(parsed.orders, ctx)?;
        }
        Ok(())
    }
}
