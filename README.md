# quant-rs — 一站式量化回测与仿真交易平台（Rust + React + Python）

Quant-RS 是一款面向个人量化研究者与交易开发者的开源量化交易与回测平台，采用 Rust + React + Python 混合架构，兼顾高频计算性能、财务级精度与低门槛桌面体验。

## 一、项目背景

传统量化回测工具常面临三大痛点：浮点运算导致资金与持仓精度漂移、A 股与期货交易制度模拟不够完整、以及环境依赖复杂难以开箱即用。Quant-RS 从底层重构了撮合与风控引擎，并封装为单文件免配置桌面终端，让研究者能够专注于策略本身。

## 二、核心架构与技术特性

财务级精度引擎：Rust 核心层全链路采用 Decimal 定点数进行资金、手续费、保证金与盈亏核算，杜绝浮点误差。

股票与期货统一撮合：完整支持股票 T+1 交易制度、整手数约束、印花税与复权/除权价格分离；同时原生支持期货双向持仓、保证金占用、逐日盯市（MTM）与强平风控机制。

专业研究与压力测试工具链：内置 TWAP/VWAP 拆单与 L1 撮合模拟，集成多线程二维参数扫描、滚动样本外（Walk-Forward）检验、蒙特卡洛路径压力测试、滑点敏感性分析、ATR 波动率目标仓位、风险平价及横截面 IC/RankIC 因子分层引擎。

实盘就绪与自动化：提供模拟盘撮合网关、Webhook 告警、SQLite 断点恢复与持仓对账、QMT/CTP/IBKR/Crypto 接口适配，以及盘后自动数据拉取与回测流水线。

开箱即用的桌面端与 Python 策略桥接：前后端集成打包为独立便携程序，启动后自动分配本地端口并打开深色专业量化终端；支持直接在界面导入自定义 .py 策略脚本与 CSV 行情文件运行回测，实时展示 K 线买卖点标注、资金曲线、动态回撤与 Calmar/Alpha/Beta/IR 等绩效指标。

## 快速开始

### 方式一：Windows 便携版（免安装 Rust / Node）

前往 GitHub Releases 下载 `quant-rs-win64-portable.zip`，解压后双击 `双击启动量化终端.bat`（或直接运行 `quant-server.exe`）。程序会自动探测可用端口（默认 `8080`，占用时自动顺延至 `8081..8100`）并打开本地深色量化终端。

- 如需导入自定义 `.py` 策略，本机安装 Python 3.9+ 即可直接在页面上传 `.py` 文件运行。

### 方式二：源码编译运行（macOS / Linux / Windows）

前置环境：Rust (`cargo`)、Node.js 18+、Python 3.10+。

```bash
# 1. 构建前端静态资源
cd web && npm install && npm run build && cd ..

# 2. 启动一站式服务（默认绑定 127.0.0.1:8080，占用自动顺延）
cargo run --release -p quant-server
```

macOS / Linux 也可直接执行 `./start.sh`（支持 `./start.sh --dev` 前端热更新开发）。

## 核心功能

1. **财务级高精度撮合引擎（`quant-core` + `quant-broker`）**
   - 全链路 `rust_decimal::Decimal` 核算资金、手续费、印花税、保证金与逐日盯市盈亏。
   - 支持股票 T+1 / 整手 / 复权与除权价分离，期货双向持仓 / 维持保证金强平，以及 TWAP / VWAP 拆单与 L1 盘口撮合模拟。
2. **真实行情导入与数据同步（`quant-data` + `python/scripts/sync_market_data.py`）**
   - 终端内置 **「导入 CSV」**，支持上传或粘贴 Tushare / AkShare / Yahoo Finance / TradingView CSV。
   - 支持命令行自动同步行情、多周期重采样与 PIT 成分股池管理：
     ```bash
     python3 python/scripts/sync_market_data.py --source akshare --symbol 600519.SH --name 贵州茅台 --start 2024-01-01
     python3 python/scripts/sync_market_data.py --source yfinance --symbol AAPL --name Apple --exchange NASDAQ --start 2024-01-01
     ```
3. **动态头寸管理与组合风控（`quant-engine`）**
   - 支持策略原手数、固定净值比例（`FixedEquityPct`）、ATR 波动率目标（`AtrVolatilityTarget`）、风险平价与行业敞口风控。
   - 支持单笔敞口上限、组合回撤熔断与期货维持保证金强平。
4. **机构级归因、因子研究与防过拟合套件（`quant-analytics` + `quant-engine`）**
   - 基准 Alpha / Beta / 信息比率 / 卡玛比率、月度收益热力图、分策略归因、相关性矩阵与横截面 IC / RankIC 因子分层评估。
   - Rayon 多核二维参数寻优热力图、单次 IS/OOS 与多折滚动步进验证（Rolling Walk-Forward）、蒙特卡洛压力测试及 0x–5x 滑点敏感性分析。
5. **自定义 Python 策略即插即用（`python/strategies/_runner.py`）**
   - 通过子进程 JSON-Line 桥接执行用户上传的 `.py` 策略文件，与 Rust 撮合引擎无缝联动，无需重新编译。
6. **SQLite 实验追踪、自动化流水线与实盘网关（`quant-server` + `quant-live`）**
   - 每次回测自动落库 `data/experiments.db`，支持多版本实验横向对比与盘后定时自动拉数回测。
   - 提供 `LiveGateway` 统一接口，内置 `PaperTradingGateway` 模拟盘、SQLite 断点恢复对账、Webhook 告警及 QMT / CTP / IBKR / Crypto 适配器骨架。

## 目录结构

```text
quant-rs/
├── crates/
│   ├── quant-core/        # 核心数据结构、Decimal 账户与风控模型
│   ├── quant-broker/      # 股票/期货撮合、TWAP/VWAP 与 L1 模拟
│   ├── quant-data/        # CSV 导入、重采样、PIT 与复权数据层
│   ├── quant-analytics/   # 绩效归因、相关性与横截面 IC 因子引擎
│   ├── quant-engine/      # 回测主循环、Rayon 寻优、WF 与蒙特卡洛
│   ├── quant-live/        # 模拟盘、断点恢复、Webhook 与实盘适配器
│   └── quant-server/      # Axum API 服务、SPA 托管、SQLite 与 Python 桥接
├── python/                # 示例策略、子进程运行器与行情同步脚本
├── web/                   # React + TypeScript + Lightweight Charts 量化终端
└── data/                  # 示例行情与本地实验数据库目录
```

## 测试与验证

```bash
# 运行全部 27 项 Rust 单元测试与集成测试
cargo test --workspace
```

## License

MIT
