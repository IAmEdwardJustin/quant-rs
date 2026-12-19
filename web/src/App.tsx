import React, { useCallback, useEffect, useState } from 'react';
import { Activity, Palette, AlertCircle } from 'lucide-react';
import {
  fetchInstruments,
  fetchMarketBars,
  fetchStrategies,
  runBacktestApi,
  runBacktestSweepApi,
  runRollingWalkForwardApi,
  runStressTestApi,
  runWalkForwardApi,
  uploadMarketCsv,
  uploadPythonStrategy,
  type RunBacktestPayload,
  type UploadMarketPayload,
} from './api';
import { SidebarConfig } from './components/SidebarConfig';
import { KpiBar } from './components/KpiBar';
import { KlineChart } from './components/KlineChart';
import { EquityDrawdownChart } from './components/EquityDrawdownChart';
import { BlotterTable } from './components/BlotterTable';
import { CsvImportModal } from './components/CsvImportModal';
import { AnalyticsSuitePanel } from './components/AnalyticsSuitePanel';
import type {
  BacktestResponseDto,
  ChartBarDto,
  ColorScheme,
  InstrumentDto,
  SelectedStrategyConfig,
  StrategyMetaDto,
  VisibleDateRange,
} from './types';

const EMPTY_FILLS: BacktestResponseDto['fills'] = [];
const EMPTY_EQUITY: BacktestResponseDto['equity_curve'] = [];
const EMPTY_ORDERS: BacktestResponseDto['orders'] = [];

export default function App() {
  const [colorScheme, setColorScheme] = useState<ColorScheme>('cn');
  const [instruments, setInstruments] = useState<InstrumentDto[]>([]);
  const [selectedSymbols, setSelectedSymbols] = useState<string[]>([
    '600519.SH',
    'IF2506.CFFEX',
  ]);
  const [activeChartSymbol, setActiveChartSymbol] = useState<string>('600519.SH');
  const [timeframe, setTimeframe] = useState<string>('1d');
  const [bars, setBars] = useState<ChartBarDto[]>([]);

  const [strategyMetas, setStrategyMetas] = useState<StrategyMetaDto[]>([]);
  const [strategyConfigs, setStrategyConfigs] = useState<SelectedStrategyConfig[]>([]);

  const [initialCapital, setInitialCapital] = useState('1000000');
  const [slippageBps, setSlippageBps] = useState('2');
  const [stockCommissionRate, setStockCommissionRate] = useState('0.0003');
  const [stockStampDutyRate, setStockStampDutyRate] = useState('0.0005');
  const [futureCommissionRate, setFutureCommissionRate] = useState('0.000023');
  const [futureCloseTodayRate, setFutureCloseTodayRate] = useState('0.00023');
  const [latencyMs, setLatencyMs] = useState(50);

  const [startDate, setStartDate] = useState('');
  const [endDate, setEndDate] = useState('');
  const [benchmarkSymbol, setBenchmarkSymbol] = useState('600519.SH');
  const [maxPositionPct, setMaxPositionPct] = useState('');
  const [maxDrawdownHaltPct, setMaxDrawdownHaltPct] = useState('');
  const [maintenanceMarginRatio, setMaintenanceMarginRatio] = useState('0.75');
  const [sizingMode, setSizingMode] = useState('disabled');
  const [sizingValue, setSizingValue] = useState('0.02');
  const [experimentLabel, setExperimentLabel] = useState('');

  const [csvModalOpen, setCsvModalOpen] = useState(false);
  const [running, setRunning] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [infoMsg, setInfoMsg] = useState<string | null>(null);
  const [report, setReport] = useState<BacktestResponseDto | null>(null);
  const [syncedRange, setSyncedRange] = useState<VisibleDateRange | null>(null);

  const syncStrategyMetas = useCallback((metas: StrategyMetaDto[], autoEnableName?: string) => {
    setStrategyMetas(metas);
    setStrategyConfigs((prev) => {
      const prevMap = new Map(prev.map((p) => [p.name, p]));
      return metas.map((m) => {
        const existing = prevMap.get(m.name);
        if (existing) {
          return {
            ...existing,
            source_path: m.source_path,
            enabled: autoEnableName && m.name === autoEnableName ? true : existing.enabled,
          };
        }
        return {
          id: `${m.kind}_${m.name}`,
          name: m.name,
          kind: m.kind,
          source_path: m.source_path,
          enabled:
            m.name === 'dual_ma_stock' ||
            m.name === 'futures_trend_breakout' ||
            (autoEnableName !== undefined && m.name === autoEnableName),
          paramsText: JSON.stringify(m.default_params, null, 2),
        };
      });
    });
  }, []);

  useEffect(() => {
    (async () => {
      try {
        const [instList, stratList] = await Promise.all([
          fetchInstruments(),
          fetchStrategies(),
        ]);
        setInstruments(instList);
        syncStrategyMetas(stratList);
      } catch (err) {
        setErrorMsg(`无法连接 quant-server 后端：${(err as Error).message}`);
      }
    })();
  }, [syncStrategyMetas]);

  useEffect(() => {
    if (!activeChartSymbol) return;
    fetchMarketBars(activeChartSymbol, timeframe)
      .then((b) => setBars(b))
      .catch((err) => setErrorMsg(`加载 ${activeChartSymbol} 行情失败：${err.message}`));
  }, [activeChartSymbol, timeframe]);

  const handleToggleSymbol = (symbol: string) => {
    setSelectedSymbols((prev) => {
      const next = prev.includes(symbol) ? prev.filter((s) => s !== symbol) : [...prev, symbol];
      if (next.length > 0 && !next.includes(activeChartSymbol)) {
        setActiveChartSymbol(next[0]);
      }
      return next;
    });
  };

  const handleToggleStrategy = (name: string) => {
    setStrategyConfigs((prev) =>
      prev.map((s) => (s.name === name ? { ...s, enabled: !s.enabled } : s))
    );
  };

  const handleUpdateStrategyParams = (name: string, paramsText: string) => {
    let paramsError: string | undefined;
    try {
      JSON.parse(paramsText);
    } catch {
      paramsError = 'JSON 格式无效';
    }
    setStrategyConfigs((prev) =>
      prev.map((s) => (s.name === name ? { ...s, paramsText, paramsError } : s))
    );
  };

  const handleUploadPythonFile = async (file: File) => {
    try {
      setErrorMsg(null);
      setInfoMsg(null);
      const code = await file.text();
      const updated = await uploadPythonStrategy(file.name, code);
      const stem = file.name.replace(/\.py$/i, '');
      syncStrategyMetas(updated, stem);
      setInfoMsg(`已成功导入并勾选 Python 策略：${file.name}（点击左侧「运行回测」即可执行）`);
    } catch (err) {
      setErrorMsg(`导入 Python 策略失败：${(err as Error).message}`);
    }
  };

  const handleImportCsv = async (payload: UploadMarketPayload) => {
    const res = await uploadMarketCsv(payload);
    setInstruments(res.instruments);
    setSelectedSymbols((prev) =>
      prev.includes(res.imported_symbol) ? prev : [...prev, res.imported_symbol]
    );
    setActiveChartSymbol(res.imported_symbol);
    setTimeframe('1d');
  };

  const buildPayload = (): RunBacktestPayload | null => {
    const activeStrategies = strategyConfigs.filter((s) => s.enabled);
    if (activeStrategies.length === 0) {
      setErrorMsg('请至少勾选一个 Rust 或 Python 策略。');
      return null;
    }

    const parsedStrategies = [];
    for (const s of activeStrategies) {
      try {
        const params = JSON.parse(s.paramsText);
        parsedStrategies.push({
          id: s.id,
          kind: s.kind,
          name: s.name,
          source_path: s.source_path,
          params,
        });
      } catch {
        setErrorMsg(`策略 ${s.name} 的 JSON 参数解析失败，请修正后再运行。`);
        return null;
      }
    }

    return {
      symbols: selectedSymbols,
      initial_capital: initialCapital.replace(/[,，\s]+/g, '') || '1000000',
      slippage_bps: slippageBps.replace(/[,，\s]+/g, '') || '0',
      stock_commission_rate: stockCommissionRate,
      stock_stamp_duty_rate: stockStampDutyRate,
      future_commission_rate: futureCommissionRate,
      future_close_today_rate: futureCloseTodayRate,
      max_position_pct: maxPositionPct.trim() || undefined,
      max_drawdown_halt_pct: maxDrawdownHaltPct.trim() || undefined,
      maintenance_margin_ratio: maintenanceMarginRatio.trim() || undefined,
      start_date: startDate.trim() || undefined,
      end_date: endDate.trim() || undefined,
      benchmark_symbol: benchmarkSymbol.trim() || undefined,
      sizing_mode: sizingMode,
      sizing_value: sizingValue.trim() || undefined,
      experiment_label: experimentLabel.trim() || undefined,
      latency_ms: latencyMs,
      strategies: parsedStrategies,
    };
  };

  const handleRunBacktest = async () => {
    setErrorMsg(null);
    const payload = buildPayload();
    if (!payload) return;

    setRunning(true);
    try {
      const res = await runBacktestApi(payload);
      setReport(res);
    } catch (err) {
      setErrorMsg(`回测执行失败：${(err as Error).message}`);
    } finally {
      setRunning(false);
    }
  };

  const handleRunSweep = async (cfg: {
    strategyId: string;
    paramXName: string;
    paramXValues: unknown[];
    paramYName: string;
    paramYValues: unknown[];
    objective: 'sharpe' | 'total_return' | 'calmar';
  }) => {
    const base = buildPayload();
    if (!base) throw new Error('请先配置有效的回测策略');
    return runBacktestSweepApi({
      ...base,
      strategy_id: cfg.strategyId,
      param_x_name: cfg.paramXName,
      param_x_values: cfg.paramXValues,
      param_y_name: cfg.paramYName,
      param_y_values: cfg.paramYValues,
      objective: cfg.objective,
    });
  };

  const handleApplyBestParams = (
    strategyId: string,
    paramXName: string,
    xVal: unknown,
    paramYName: string,
    yVal: unknown
  ) => {
    setStrategyConfigs((prev) =>
      prev.map((s) => {
        if (s.id !== strategyId) return s;
        try {
          const parsed = JSON.parse(s.paramsText);
          parsed[paramXName] = xVal;
          parsed[paramYName] = yVal;
          return { ...s, paramsText: JSON.stringify(parsed, null, 2), paramsError: undefined };
        } catch {
          return s;
        }
      })
    );
  };

  const handleRunWalkForward = async (splitDate: string) => {
    const base = buildPayload();
    if (!base) throw new Error('请先配置有效的回测策略');
    return runWalkForwardApi({ ...base, split_date: splitDate });
  };

  const handleRunRollingWalkForward = async (numFolds: number) => {
    const base = buildPayload();
    if (!base) throw new Error('请先配置有效的回测策略');
    return runRollingWalkForwardApi({ ...base, num_folds: numFolds });
  };

  const handleRunStressTest = async (iterations: number) => {
    const base = buildPayload();
    if (!base) throw new Error('请先配置有效的回测策略');
    return runStressTestApi({ ...base, iterations });
  };

  const handleVisibleRangeChange = useCallback((range: VisibleDateRange | null) => {
    setSyncedRange((prev) => {
      if (prev?.from === range?.from && prev?.to === range?.to) return prev;
      return range;
    });
  }, []);

  return (
    <div className="h-screen flex flex-col bg-transparent text-slate-100 overflow-hidden">
      <header className="h-14 shrink-0 bg-[#0c111d]/90 backdrop-blur-md border-b border-slate-800/80 px-5 flex items-center justify-between shadow-sm">
        <div className="flex items-center gap-3">
          <div className="w-8 h-8 rounded-lg bg-gradient-to-br from-sky-500 to-indigo-600 flex items-center justify-center shadow-lg shadow-sky-500/20">
            <Activity className="w-4 h-4 text-white" />
          </div>
          <div>
            <div className="flex items-center gap-2">
              <span className="font-mono font-bold tracking-wider text-sm text-white">quant-rs</span>
              <span className="inline-flex items-center gap-1 text-[10px] px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 font-medium">
                <span className="w-1.5 h-1.5 rounded-full bg-emerald-400 animate-pulse" />
                引擎就绪
              </span>
            </div>
            <div className="text-[10px] text-slate-400">
              Rust Decimal 精确撮合 · 股票/期货双轨 · 多因子 & 实盘流水线
            </div>
          </div>
        </div>

        <button
          type="button"
          onClick={() => setColorScheme((c) => (c === 'cn' ? 'us' : 'cn'))}
          className="inline-flex items-center gap-1.5 text-xs px-2.5 py-1 rounded bg-[#161c2c] border border-[#253149] hover:border-sky-500/50 text-slate-200 transition"
        >
          <Palette className="w-3.5 h-3.5 text-sky-400" />
          {colorScheme === 'cn' ? '红涨绿跌 (CN)' : '绿涨红跌 (US)'}
        </button>
      </header>

      <div className="flex-1 flex overflow-hidden">
        <SidebarConfig
          instruments={instruments}
          selectedSymbols={selectedSymbols}
          onToggleSymbol={handleToggleSymbol}
          onOpenCsvModal={() => setCsvModalOpen(true)}
          strategyMetas={strategyMetas}
          strategyConfigs={strategyConfigs}
          onToggleStrategy={handleToggleStrategy}
          onUpdateStrategyParams={handleUpdateStrategyParams}
          onUploadPythonFile={handleUploadPythonFile}
          initialCapital={initialCapital}
          setInitialCapital={setInitialCapital}
          slippageBps={slippageBps}
          setSlippageBps={setSlippageBps}
          stockCommissionRate={stockCommissionRate}
          setStockCommissionRate={setStockCommissionRate}
          stockStampDutyRate={stockStampDutyRate}
          setStockStampDutyRate={setStockStampDutyRate}
          futureCommissionRate={futureCommissionRate}
          setFutureCommissionRate={setFutureCommissionRate}
          futureCloseTodayRate={futureCloseTodayRate}
          setFutureCloseTodayRate={setFutureCloseTodayRate}
          latencyMs={latencyMs}
          setLatencyMs={setLatencyMs}
          startDate={startDate}
          setStartDate={setStartDate}
          endDate={endDate}
          setEndDate={setEndDate}
          benchmarkSymbol={benchmarkSymbol}
          setBenchmarkSymbol={setBenchmarkSymbol}
          maxPositionPct={maxPositionPct}
          setMaxPositionPct={setMaxPositionPct}
          maxDrawdownHaltPct={maxDrawdownHaltPct}
          setMaxDrawdownHaltPct={setMaxDrawdownHaltPct}
          maintenanceMarginRatio={maintenanceMarginRatio}
          setMaintenanceMarginRatio={setMaintenanceMarginRatio}
          sizingMode={sizingMode}
          setSizingMode={setSizingMode}
          sizingValue={sizingValue}
          setSizingValue={setSizingValue}
          experimentLabel={experimentLabel}
          setExperimentLabel={setExperimentLabel}
          running={running}
          onRunBacktest={handleRunBacktest}
        />

        <main className="flex-1 overflow-y-auto p-4 space-y-3.5">
          {infoMsg && (
          <div className="bg-emerald-950/60 border border-emerald-700/70 text-emerald-200 px-3 py-2 rounded text-xs flex items-center justify-between">
            <span>{infoMsg}</span>
            <button onClick={() => setInfoMsg(null)} className="text-emerald-400 hover:text-emerald-200 ml-3">关闭</button>
          </div>
        )}
        {errorMsg && (
            <div className="flex items-center gap-2 px-3.5 py-2.5 rounded-lg bg-rose-500/15 border border-rose-500/40 text-rose-200 text-xs">
              <AlertCircle className="w-4 h-4 shrink-0 text-rose-400" />
              <span>{errorMsg}</span>
            </div>
          )}

          <KpiBar metrics={report?.metrics ?? null} colorScheme={colorScheme} />

          <div className="flex items-center gap-1.5 flex-wrap">
            {(selectedSymbols.length > 0 ? selectedSymbols : instruments.map((i) => i.symbol)).map(
              (sym) => (
                <button
                  key={sym}
                  type="button"
                  onClick={() => setActiveChartSymbol(sym)}
                  className={`px-3 py-1 rounded text-xs font-mono transition border ${
                    activeChartSymbol === sym
                      ? 'bg-sky-500/20 text-sky-300 border-sky-500/50'
                      : 'bg-[#111622] text-slate-400 border-[#1f293d] hover:text-slate-200'
                  }`}
                >
                  {sym}
                </button>
              )
            )}
          </div>

          <KlineChart
            symbol={activeChartSymbol}
            timeframe={timeframe}
            onTimeframeChange={setTimeframe}
            bars={bars}
            fills={report?.fills ?? EMPTY_FILLS}
            colorScheme={colorScheme}
            onVisibleRangeChange={handleVisibleRangeChange}
          />

          <EquityDrawdownChart
            equityCurve={report?.equity_curve ?? EMPTY_EQUITY}
            colorScheme={colorScheme}
            syncedRange={syncedRange}
          />

          <AnalyticsSuitePanel
            report={report}
            colorScheme={colorScheme}
            instruments={instruments}
            strategyConfigs={strategyConfigs}
            onRunSweep={handleRunSweep}
            onApplyBestParams={handleApplyBestParams}
            onRunWalkForward={handleRunWalkForward}
            onRunRollingWalkForward={handleRunRollingWalkForward}
            onRunStressTest={handleRunStressTest}
          />

          <BlotterTable
            orders={report?.orders ?? EMPTY_ORDERS}
            fills={report?.fills ?? EMPTY_FILLS}
            colorScheme={colorScheme}
          />
        </main>
      </div>

      <CsvImportModal
        open={csvModalOpen}
        onClose={() => setCsvModalOpen(false)}
        onImport={handleImportCsv}
      />
    </div>
  );
}
