import React, { useEffect, useMemo, useState } from 'react';
import {
  Flame,
  Split,
  BarChart3,
  Loader2,
  CheckCircle2,
  Activity,
  History,
  Radio,
  Trash2,
  Send,
  RefreshCw,
  Layers,
  ShieldCheck,
} from 'lucide-react';
import { ProQuantSuitePanel } from './ProQuantSuitePanel';
import {
  deleteExperimentApi,
  fetchExperimentsApi,
  fetchPaperStatusApi,
  injectPaperQuoteApi,
  resetPaperApi,
  submitPaperOrderApi,
  testWebhookAlertApi,
} from '../api';
import type {
  BacktestResponseDto,
  ColorScheme,
  ExperimentRecordDto,
  GridSweepResultDto,
  InstrumentDto,
  PaperSnapshotDto,
  RollingWalkForwardResponseDto,
  SelectedStrategyConfig,
  StressTestResponseDto,
  WalkForwardResponseDto,
  WebhookAlertResponseDto,
} from '../types';

interface AnalyticsSuitePanelProps {
  report: BacktestResponseDto | null;
  colorScheme: ColorScheme;
  instruments: InstrumentDto[];
  strategyConfigs: SelectedStrategyConfig[];
  onRunSweep: (cfg: {
    strategyId: string;
    paramXName: string;
    paramXValues: unknown[];
    paramYName: string;
    paramYValues: unknown[];
    objective: 'sharpe' | 'total_return' | 'calmar';
  }) => Promise<GridSweepResultDto>;
  onApplyBestParams: (
    strategyId: string,
    paramXName: string,
    xVal: unknown,
    paramYName: string,
    yVal: unknown
  ) => void;
  onRunWalkForward: (splitDate: string) => Promise<WalkForwardResponseDto>;
  onRunRollingWalkForward: (numFolds: number) => Promise<RollingWalkForwardResponseDto>;
  onRunStressTest: (iterations: number) => Promise<StressTestResponseDto>;
}

function parseValueList(raw: string): unknown[] {
  return raw
    .split(/[,，\s]+/)
    .map((s) => s.trim())
    .filter(Boolean)
    .map((s) => {
      const n = Number(s);
      return Number.isFinite(n) ? n : s;
    });
}

export const AnalyticsSuitePanel: React.FC<AnalyticsSuitePanelProps> = ({
  report,
  colorScheme,
  instruments,
  strategyConfigs,
  onRunSweep,
  onApplyBestParams,
  onRunWalkForward,
  onRunRollingWalkForward,
  onRunStressTest,
}) => {
  const [tab, setTab] = useState<
    'attribution' | 'sweep' | 'walkforward' | 'stress' | 'experiments' | 'paper' | 'pro_research' | 'live_pipeline'
  >('attribution');

  // Sweep state
  const rustStrategies = useMemo(
    () => strategyConfigs.filter((s) => s.enabled && s.kind === 'rust'),
    [strategyConfigs]
  );
  const [sweepStrategyId, setSweepStrategyId] = useState('');
  const [paramXName, setParamXName] = useState('fast_window');
  const [paramXRaw, setParamXRaw] = useState('3, 5, 8, 10, 12');
  const [paramYName, setParamYName] = useState('slow_window');
  const [paramYRaw, setParamYRaw] = useState('15, 20, 30, 40, 60');
  const [objective, setObjective] = useState<'sharpe' | 'total_return' | 'calmar'>('sharpe');
  const [sweepLoading, setSweepLoading] = useState(false);
  const [sweepResult, setSweepResult] = useState<GridSweepResultDto | null>(null);
  const [sweepErr, setSweepErr] = useState<string | null>(null);

  // Walk-Forward + Rolling WF state
  const [splitDate, setSplitDate] = useState('2025-07-01');
  const [rollingFolds, setRollingFolds] = useState(3);
  const [wfLoading, setWfLoading] = useState(false);
  const [wfResult, setWfResult] = useState<WalkForwardResponseDto | null>(null);
  const [rollingResult, setRollingResult] = useState<RollingWalkForwardResponseDto | null>(null);
  const [wfErr, setWfErr] = useState<string | null>(null);

  // Stress Test (Monte Carlo + Slippage)
  const [mcIters, setMcIters] = useState(1000);
  const [stressLoading, setStressLoading] = useState(false);
  const [stressResult, setStressResult] = useState<StressTestResponseDto | null>(null);
  const [stressErr, setStressErr] = useState<string | null>(null);

  // SQLite Experiments
  const [experiments, setExperiments] = useState<ExperimentRecordDto[]>([]);
  const [expLoading, setExpLoading] = useState(false);

  // Paper Trading + Webhook
  const [paperSnap, setPaperSnap] = useState<PaperSnapshotDto | null>(null);
  const [paperSymbol, setPaperSymbol] = useState('600519.SH');
  const [paperSide, setPaperSide] = useState<'buy' | 'sell'>('buy');
  const [paperPrice, setPaperPrice] = useState('1500');
  const [paperQty, setPaperQty] = useState('100');
  const [paperMsg, setPaperMsg] = useState<string | null>(null);
  const [webhookChannel, setWebhookChannel] = useState<'feishu' | 'dingtalk' | 'telegram' | 'custom'>('feishu');
  const [webhookUrl, setWebhookUrl] = useState('dry-run://preview');
  const [webhookRes, setWebhookRes] = useState<WebhookAlertResponseDto | null>(null);

  const loadExperiments = async () => {
    setExpLoading(true);
    try {
      setExperiments(await fetchExperimentsApi());
    } finally {
      setExpLoading(false);
    }
  };

  const loadPaperStatus = async () => {
    try {
      setPaperSnap(await fetchPaperStatusApi());
    } catch {
      // ignore if offline
    }
  };

  useEffect(() => {
    if (tab === 'experiments') loadExperiments();
    if (tab === 'paper') loadPaperStatus();
  }, [tab, report?.experiment_id]);

  const upBg = (intensity: number) =>
    colorScheme === 'cn'
      ? `rgba(239, 68, 68, ${intensity})`
      : `rgba(34, 197, 94, ${intensity})`;
  const downBg = (intensity: number) =>
    colorScheme === 'cn'
      ? `rgba(34, 197, 94, ${intensity})`
      : `rgba(239, 68, 68, ${intensity})`;
  const upText = colorScheme === 'cn' ? 'text-rose-400' : 'text-emerald-400';
  const downText = colorScheme === 'cn' ? 'text-emerald-400' : 'text-rose-400';

  const fmtPct = (v?: string | null) => {
    if (v == null || v === '') return '--';
    const n = Number(v) * 100;
    return `${n >= 0 ? '+' : ''}${n.toFixed(2)}%`;
  };

  const handleSweepClick = async () => {
    setSweepErr(null);
    const xVals = parseValueList(paramXRaw);
    const yVals = parseValueList(paramYRaw);
    if (xVals.length === 0 || yVals.length === 0) {
      setSweepErr('请填写有效的参数候选值列表（逗号分隔）');
      return;
    }
    const targetId = sweepStrategyId || rustStrategies[0]?.id || '';
    setSweepLoading(true);
    try {
      setSweepResult(
        await onRunSweep({
          strategyId: targetId,
          paramXName: paramXName.trim(),
          paramXValues: xVals,
          paramYName: paramYName.trim(),
          paramYValues: yVals,
          objective,
        })
      );
    } catch (e) {
      setSweepErr((e as Error).message);
    } finally {
      setSweepLoading(false);
    }
  };

  const handleWfClick = async () => {
    setWfErr(null);
    setWfLoading(true);
    try {
      const [single, rolling] = await Promise.all([
        onRunWalkForward(splitDate.trim()),
        onRunRollingWalkForward(rollingFolds),
      ]);
      setWfResult(single);
      setRollingResult(rolling);
    } catch (e) {
      setWfErr((e as Error).message);
    } finally {
      setWfLoading(false);
    }
  };

  const handleStressClick = async () => {
    setStressErr(null);
    setStressLoading(true);
    try {
      setStressResult(await onRunStressTest(mcIters));
    } catch (e) {
      setStressErr((e as Error).message);
    } finally {
      setStressLoading(false);
    }
  };

  const handlePaperOrder = async () => {
    setPaperMsg(null);
    try {
      const res = await submitPaperOrderApi({
        symbol: paperSymbol,
        side: paperSide,
        order_type: 'limit',
        price: paperPrice,
        quantity: paperQty,
      });
      setPaperSnap(res.snapshot);
      setPaperMsg(`已提交仿真委托：${paperSide.toUpperCase()} ${paperSymbol} ${paperQty} @ ${paperPrice}`);
    } catch (e) {
      setPaperMsg(`下单失败：${(e as Error).message}`);
    }
  };

  const handlePaperQuote = async () => {
    setPaperMsg(null);
    try {
      const p = Number(paperPrice) || 1500;
      const res = await injectPaperQuoteApi({
        symbol: paperSymbol,
        open: String(p),
        high: String((p * 1.01).toFixed(2)),
        low: String((p * 0.99).toFixed(2)),
        close: String(p),
        volume: '50000',
      });
      setPaperSnap(res.snapshot);
      setPaperMsg(`已推送实时行情 ${paperSymbol} @ ${p} 并触发仿真撮合与盯市`);
    } catch (e) {
      setPaperMsg(`推送行情失败：${(e as Error).message}`);
    }
  };

  const handleWebhookTest = async () => {
    const res = await testWebhookAlertApi({
      channel: webhookChannel,
      webhook_url: webhookUrl,
      title: 'quant-rs 实盘/风控告警测试',
      message: `当前仿真账户净值 ¥${paperSnap?.account.total_equity ?? '1000000'}，持仓 ${paperSnap?.positions.length ?? 0} 条`,
    });
    setWebhookRes(res);
  };

  const heatmapData = useMemo(() => {
    if (!sweepResult) return null;
    const xs = Array.from(new Set(sweepResult.cells.map((c) => String(c.x_value))));
    const ys = Array.from(new Set(sweepResult.cells.map((c) => String(c.y_value))));
    const map = new Map(
      sweepResult.cells.map((c) => [`${String(c.x_value)}|${String(c.y_value)}`, c])
    );
    const scores = sweepResult.cells.map((c) =>
      sweepResult.objective === 'total_return'
        ? Number(c.total_return)
        : sweepResult.objective === 'calmar'
        ? Number(c.calmar_ratio)
        : Number(c.sharpe_ratio)
    );
    const maxAbs = Math.max(0.0001, ...scores.map((s) => Math.abs(s)));
    return { xs, ys, map, maxAbs };
  }, [sweepResult]);

  const tabBtn = (id: typeof tab, icon: React.ReactNode, label: string) => (
    <button
      type="button"
      onClick={() => setTab(id)}
      className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded text-xs font-medium transition ${
        tab === id
          ? 'bg-sky-500/20 text-sky-300 border border-sky-500/40'
          : 'text-slate-400 hover:text-slate-200'
      }`}
    >
      {icon}
      {label}
    </button>
  );

  return (
    <div className="bg-[#111622] border border-[#1f293d] rounded-lg overflow-hidden">
      <div className="px-3.5 py-2 border-b border-[#1f293d] flex items-center justify-between flex-wrap gap-1.5 bg-[#0e131d]">
        <div className="flex items-center gap-1 flex-wrap">
          {tabBtn('attribution', <BarChart3 className="w-3.5 h-3.5" />, '月度与归因')}
          {tabBtn('sweep', <Flame className="w-3.5 h-3.5" />, '参数热力图')}
          {tabBtn('walkforward', <Split className="w-3.5 h-3.5" />, '样本内外/滚动WF')}
          {tabBtn('stress', <Activity className="w-3.5 h-3.5" />, '蒙特卡洛/滑点压测')}
          {tabBtn('experiments', <History className="w-3.5 h-3.5" />, 'SQLite 实验对比')}
          {tabBtn('paper', <Radio className="w-3.5 h-3.5" />, '仿真交易 & Webhook')}
          {tabBtn('pro_research', <Layers className="w-3.5 h-3.5" />, '拆单/因子/再平衡')}
          {tabBtn('live_pipeline', <ShieldCheck className="w-3.5 h-3.5" />, '实盘对账/流水线')}
        </div>
      </div>

      <div className="p-3.5 text-xs">
        {tab === 'attribution' && (
          <div className="space-y-4">
            {!report ? (
              <div className="text-slate-500 py-4 text-center">
                点击左侧「运行回测」后，自动生成月度收益热力图、策略归因与相关性矩阵，并自动归档至 SQLite。
              </div>
            ) : (
              <>
                <div>
                  <div className="text-[11px] font-semibold text-slate-400 uppercase tracking-wider mb-2">
                    月度收益分布 ({report.monthly_returns.length} 个月)
                  </div>
                  <div className="grid grid-cols-3 sm:grid-cols-6 xl:grid-cols-12 gap-1.5">
                    {report.monthly_returns.map((m) => {
                      const val = Number(m.return_pct);
                      const intensity = Math.min(0.45, Math.max(0.1, Math.abs(val) * 4));
                      return (
                        <div
                          key={m.year_month}
                          style={{ backgroundColor: val >= 0 ? upBg(intensity) : downBg(intensity) }}
                          className="rounded px-2 py-1.5 border border-[#253149]/60 text-center"
                        >
                          <div className="text-[10px] font-mono text-slate-300">{m.year_month}</div>
                          <div className="text-xs font-mono font-semibold text-slate-100 mt-0.5">
                            {fmtPct(m.return_pct)}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>

                <div className="grid grid-cols-1 xl:grid-cols-3 gap-3.5">
                  <div className="xl:col-span-2 overflow-x-auto">
                    <div className="text-[11px] font-semibold text-slate-400 uppercase tracking-wider mb-2">
                      分策略绩效归因
                    </div>
                    <table className="w-full text-left font-mono text-[11px] border-collapse">
                      <thead>
                        <tr className="text-slate-400 border-b border-[#1f293d]">
                          <th className="py-1.5 pr-3">策略 ID</th>
                          <th className="py-1.5 px-2 text-right">成交数</th>
                          <th className="py-1.5 px-2 text-right">平仓数</th>
                          <th className="py-1.5 px-2 text-right">胜率</th>
                          <th className="py-1.5 px-2 text-right">已实现盈亏</th>
                          <th className="py-1.5 px-2 text-right">手续费+税</th>
                          <th className="py-1.5 pl-2 text-right">净盈亏</th>
                        </tr>
                      </thead>
                      <tbody>
                        {report.strategy_attributions.map((a) => {
                          const net = Number(a.net_pnl);
                          const fee = Number(a.total_commission) + Number(a.total_stamp_duty);
                          return (
                            <tr key={a.strategy_id} className="border-b border-[#1a2234]">
                              <td className="py-1.5 pr-3 text-sky-300">{a.strategy_id}</td>
                              <td className="py-1.5 px-2 text-right">{a.total_fills}</td>
                              <td className="py-1.5 px-2 text-right">{a.closing_trades}</td>
                              <td className="py-1.5 px-2 text-right">
                                {(Number(a.win_rate) * 100).toFixed(1)}%
                              </td>
                              <td className="py-1.5 px-2 text-right">¥{a.realized_pnl}</td>
                              <td className="py-1.5 px-2 text-right text-slate-400">
                                ¥{fee.toFixed(2)}
                              </td>
                              <td
                                className={`py-1.5 pl-2 text-right font-semibold ${
                                  net >= 0 ? upText : downText
                                }`}
                              >
                                {net >= 0 ? '+' : ''}¥{a.net_pnl}
                              </td>
                            </tr>
                          );
                        })}
                      </tbody>
                    </table>
                  </div>

                  <div>
                    <div className="text-[11px] font-semibold text-slate-400 uppercase tracking-wider mb-2">
                      策略日盈亏相关性矩阵
                    </div>
                    {report.correlation_matrix.strategy_ids.length === 0 ? (
                      <div className="text-slate-500 text-[11px]">暂无多策略相关性数据</div>
                    ) : (
                      <table className="w-full text-center font-mono text-[11px] border-collapse">
                        <thead>
                          <tr className="text-slate-400 border-b border-[#1f293d]">
                            <th className="py-1 text-left">策略</th>
                            {report.correlation_matrix.strategy_ids.map((id) => (
                              <th key={id} className="py-1 px-1 truncate max-w-[80px]" title={id}>
                                {id.slice(0, 8)}
                              </th>
                            ))}
                          </tr>
                        </thead>
                        <tbody>
                          {report.correlation_matrix.strategy_ids.map((rowId, i) => (
                            <tr key={rowId} className="border-b border-[#1a2234]">
                              <td className="py-1 text-left text-slate-300 truncate max-w-[90px]">
                                {rowId.slice(0, 10)}
                              </td>
                              {report.correlation_matrix.matrix[i].map((val, j) => (
                                <td
                                  key={j}
                                  className={`py-1 px-1 ${
                                    i === j ? 'text-sky-300 font-semibold' : 'text-slate-200'
                                  }`}
                                >
                                  {Number(val).toFixed(2)}
                                </td>
                              ))}
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    )}
                  </div>
                </div>
              </>
            )}
          </div>
        )}

        {tab === 'sweep' && (
          <div className="space-y-3.5">
            <div className="grid grid-cols-2 md:grid-cols-6 gap-2 items-end">
              <div>
                <label className="block text-[11px] text-slate-400 mb-1">目标 Rust 策略</label>
                <select
                  value={sweepStrategyId || rustStrategies[0]?.id || ''}
                  onChange={(e) => setSweepStrategyId(e.target.value)}
                  className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 font-mono text-slate-100"
                >
                  {rustStrategies.map((s) => (
                    <option key={s.id} value={s.id}>
                      {s.name}
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <label className="block text-[11px] text-slate-400 mb-1">参数 X 名称</label>
                <input
                  value={paramXName}
                  onChange={(e) => setParamXName(e.target.value)}
                  className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 font-mono text-slate-100"
                />
              </div>
              <div>
                <label className="block text-[11px] text-slate-400 mb-1">X 候选值</label>
                <input
                  value={paramXRaw}
                  onChange={(e) => setParamXRaw(e.target.value)}
                  className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 font-mono text-slate-100"
                />
              </div>
              <div>
                <label className="block text-[11px] text-slate-400 mb-1">参数 Y 名称</label>
                <input
                  value={paramYName}
                  onChange={(e) => setParamYName(e.target.value)}
                  className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 font-mono text-slate-100"
                />
              </div>
              <div>
                <label className="block text-[11px] text-slate-400 mb-1">Y 候选值</label>
                <input
                  value={paramYRaw}
                  onChange={(e) => setParamYRaw(e.target.value)}
                  className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 font-mono text-slate-100"
                />
              </div>
              <div className="flex gap-1.5">
                <select
                  value={objective}
                  onChange={(e) =>
                    setObjective(e.target.value as 'sharpe' | 'total_return' | 'calmar')
                  }
                  className="w-24 bg-[#0b0e14] border border-[#253149] rounded px-1.5 py-1.5 text-slate-100"
                >
                  <option value="sharpe">夏普</option>
                  <option value="total_return">收益率</option>
                  <option value="calmar">卡玛</option>
                </select>
                <button
                  type="button"
                  disabled={sweepLoading || rustStrategies.length === 0}
                  onClick={handleSweepClick}
                  className="flex-1 inline-flex items-center justify-center gap-1 px-2.5 py-1.5 rounded bg-sky-500 hover:bg-sky-400 disabled:bg-slate-700 text-slate-950 font-semibold"
                >
                  {sweepLoading ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : '并行扫描'}
                </button>
              </div>
            </div>

            {sweepErr && (
              <div className="px-3 py-2 rounded bg-rose-500/15 border border-rose-500/40 text-rose-200">
                {sweepErr}
              </div>
            )}

            {sweepResult && heatmapData && (
              <div className="space-y-2.5">
                {sweepResult.best_cell && (
                  <div className="flex items-center justify-between flex-wrap gap-2 px-3 py-2 rounded bg-sky-500/10 border border-sky-500/30">
                    <div className="flex items-center gap-2 font-mono text-sky-200">
                      <CheckCircle2 className="w-4 h-4 text-sky-400" />
                      最优组合（{sweepResult.total_runs} 组并行）：
                      <span className="font-semibold text-white">
                        {sweepResult.param_x_name}={String(sweepResult.best_cell.x_value)},{' '}
                        {sweepResult.param_y_name}={String(sweepResult.best_cell.y_value)}
                      </span>
                      · 收益 {fmtPct(sweepResult.best_cell.total_return)} · 夏普{' '}
                      {Number(sweepResult.best_cell.sharpe_ratio).toFixed(3)}
                    </div>
                    <button
                      type="button"
                      onClick={() =>
                        onApplyBestParams(
                          sweepStrategyId || rustStrategies[0]?.id || '',
                          sweepResult.param_x_name,
                          sweepResult.best_cell!.x_value,
                          sweepResult.param_y_name,
                          sweepResult.best_cell!.y_value
                        )
                      }
                      className="px-2.5 py-1 rounded bg-sky-500 hover:bg-sky-400 text-slate-950 font-semibold text-[11px]"
                    >
                      一键应用最优参数
                    </button>
                  </div>
                )}

                <div className="overflow-x-auto">
                  <table className="w-full text-center font-mono text-[11px] border-collapse">
                    <thead>
                      <tr className="text-slate-400">
                        <th className="py-1.5 px-2 text-left border border-[#1f293d] bg-[#0e131d]">
                          {sweepResult.param_y_name} \ {sweepResult.param_x_name}
                        </th>
                        {heatmapData.xs.map((x) => (
                          <th key={x} className="py-1.5 px-2 border border-[#1f293d] bg-[#0e131d]">
                            {x}
                          </th>
                        ))}
                      </tr>
                    </thead>
                    <tbody>
                      {heatmapData.ys.map((y) => (
                        <tr key={y}>
                          <td className="py-1.5 px-2 text-left font-semibold text-slate-300 border border-[#1f293d] bg-[#0e131d]">
                            {y}
                          </td>
                          {heatmapData.xs.map((x) => {
                            const cell = heatmapData.map.get(`${x}|${y}`);
                            if (!cell) return <td key={x} className="border border-[#1f293d]">-</td>;
                            const score =
                              sweepResult.objective === 'total_return'
                                ? Number(cell.total_return)
                                : sweepResult.objective === 'calmar'
                                ? Number(cell.calmar_ratio)
                                : Number(cell.sharpe_ratio);
                            const ratio = Math.min(1, Math.abs(score) / heatmapData.maxAbs);
                            const bg =
                              score >= 0
                                ? upBg(0.12 + ratio * 0.42)
                                : downBg(0.12 + ratio * 0.42);
                            const isBest =
                              sweepResult.best_cell &&
                              String(sweepResult.best_cell.x_value) === x &&
                              String(sweepResult.best_cell.y_value) === y;
                            return (
                              <td
                                key={x}
                                style={{ backgroundColor: bg }}
                                className={`py-1.5 px-2 border ${
                                  isBest
                                    ? 'border-sky-400 ring-1 ring-sky-400'
                                    : 'border-[#1f293d]'
                                }`}
                              >
                                <div className="font-semibold text-slate-100">
                                  {sweepResult.objective === 'total_return'
                                    ? fmtPct(cell.total_return)
                                    : score.toFixed(3)}
                                </div>
                                <div className="text-[10px] text-slate-300/80">
                                  {fmtPct(cell.total_return)} / {cell.total_trades}笔
                                </div>
                              </td>
                            );
                          })}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            )}
          </div>
        )}

        {tab === 'walkforward' && (
          <div className="space-y-3.5">
            <div className="flex items-end gap-2.5 flex-wrap">
              <div>
                <label className="block text-[11px] text-slate-400 mb-1">单次切分日期</label>
                <input
                  type="date"
                  value={splitDate}
                  onChange={(e) => setSplitDate(e.target.value)}
                  className="bg-[#0b0e14] border border-[#253149] rounded px-2.5 py-1.5 font-mono text-slate-100"
                />
              </div>
              <div>
                <label className="block text-[11px] text-slate-400 mb-1">滚动步进折数</label>
                <input
                  type="number"
                  min={2}
                  max={6}
                  value={rollingFolds}
                  onChange={(e) => setRollingFolds(Number(e.target.value) || 3)}
                  className="w-20 bg-[#0b0e14] border border-[#253149] rounded px-2.5 py-1.5 font-mono text-slate-100"
                />
              </div>
              <button
                type="button"
                disabled={wfLoading}
                onClick={handleWfClick}
                className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded bg-sky-500 hover:bg-sky-400 disabled:bg-slate-700 text-slate-950 font-semibold"
              >
                {wfLoading && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                并行执行 IS/OOS 与滚动步进验证
              </button>
            </div>

            {wfErr && (
              <div className="px-3 py-2 rounded bg-rose-500/15 border border-rose-500/40 text-rose-200">
                {wfErr}
              </div>
            )}

            {wfResult && (
              <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                {[
                  { title: `样本内 In-Sample (≤ ${wfResult.split_date})`, rep: wfResult.in_sample },
                  { title: `样本外 Out-of-Sample (> ${wfResult.split_date})`, rep: wfResult.out_of_sample },
                ].map(({ title, rep }) => (
                  <div
                    key={title}
                    className="rounded-lg border border-[#253149] bg-[#0e131d] p-3 space-y-2"
                  >
                    <div className="font-semibold text-slate-100">{title}</div>
                    <div className="grid grid-cols-3 gap-2 font-mono text-[11px]">
                      <div className="bg-[#111622] rounded p-2">
                        <div className="text-slate-400">总收益率</div>
                        <div
                          className={`text-sm font-semibold mt-0.5 ${
                            Number(rep.metrics.total_return) >= 0 ? upText : downText
                          }`}
                        >
                          {fmtPct(rep.metrics.total_return)}
                        </div>
                      </div>
                      <div className="bg-[#111622] rounded p-2">
                        <div className="text-slate-400">夏普 / 卡玛</div>
                        <div className="text-sm font-semibold text-slate-100 mt-0.5">
                          {Number(rep.metrics.sharpe_ratio).toFixed(2)} /{' '}
                          {Number(rep.metrics.calmar_ratio).toFixed(2)}
                        </div>
                      </div>
                      <div className="bg-[#111622] rounded p-2">
                        <div className="text-slate-400">最大回撤</div>
                        <div className={`text-sm font-semibold mt-0.5 ${downText}`}>
                          -{(Number(rep.metrics.max_drawdown) * 100).toFixed(2)}%
                        </div>
                      </div>
                    </div>
                  </div>
                ))}
              </div>
            )}

            {rollingResult && (
              <div className="overflow-x-auto">
                <div className="text-[11px] font-semibold text-slate-400 uppercase tracking-wider mb-1.5">
                  多折滚动步进结果（平均样本外收益 {fmtPct(rollingResult.avg_oos_return)} · 平均样本外夏普{' '}
                  {Number(rollingResult.avg_oos_sharpe).toFixed(2)}）
                </div>
                <table className="w-full text-left font-mono text-[11px] border-collapse">
                  <thead>
                    <tr className="text-slate-400 border-b border-[#1f293d]">
                      <th className="py-1.5 pr-2">折</th>
                      <th className="py-1.5 px-2">样本内区间</th>
                      <th className="py-1.5 px-2">样本外区间</th>
                      <th className="py-1.5 px-2 text-right">IS 收益</th>
                      <th className="py-1.5 px-2 text-right">OOS 收益</th>
                      <th className="py-1.5 px-2 text-right">OOS 夏普</th>
                      <th className="py-1.5 pl-2 text-right">OOS 最大回撤</th>
                    </tr>
                  </thead>
                  <tbody>
                    {rollingResult.folds.map((f) => (
                      <tr key={f.fold} className="border-b border-[#1a2234]">
                        <td className="py-1.5 pr-2 text-sky-300">#{f.fold}</td>
                        <td className="py-1.5 px-2 text-slate-400">
                          {f.is_start} ~ {f.is_end}
                        </td>
                        <td className="py-1.5 px-2 text-slate-200">
                          {f.oos_start} ~ {f.oos_end}
                        </td>
                        <td className="py-1.5 px-2 text-right">{fmtPct(f.is_return)}</td>
                        <td
                          className={`py-1.5 px-2 text-right font-semibold ${
                            Number(f.oos_return) >= 0 ? upText : downText
                          }`}
                        >
                          {fmtPct(f.oos_return)}
                        </td>
                        <td className="py-1.5 px-2 text-right">{Number(f.oos_sharpe).toFixed(2)}</td>
                        <td className={`py-1.5 pl-2 text-right ${downText}`}>
                          -{(Number(f.oos_max_drawdown) * 100).toFixed(2)}%
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>
        )}

        {tab === 'stress' && (
          <div className="space-y-3.5">
            <div className="flex items-end gap-2.5 flex-wrap">
              <div>
                <label className="block text-[11px] text-slate-400 mb-1">蒙特卡洛重采样次数</label>
                <input
                  type="number"
                  min={100}
                  max={5000}
                  step={100}
                  value={mcIters}
                  onChange={(e) => setMcIters(Number(e.target.value) || 1000)}
                  className="w-28 bg-[#0b0e14] border border-[#253149] rounded px-2.5 py-1.5 font-mono text-slate-100"
                />
              </div>
              <button
                type="button"
                disabled={stressLoading}
                onClick={handleStressClick}
                className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded bg-sky-500 hover:bg-sky-400 disabled:bg-slate-700 text-slate-950 font-semibold"
              >
                {stressLoading && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                执行蒙特卡洛 + 5 档滑点压力测试
              </button>
            </div>

            {stressErr && (
              <div className="px-3 py-2 rounded bg-rose-500/15 border border-rose-500/40 text-rose-200">
                {stressErr}
              </div>
            )}

            {stressResult && (
              <div className="grid grid-cols-1 xl:grid-cols-2 gap-3.5">
                <div className="rounded-lg border border-[#253149] bg-[#0e131d] p-3 space-y-2">
                  <div className="font-semibold text-slate-100">
                    蒙特卡洛置信区间（{stressResult.monte_carlo.iterations} 次 ·{' '}
                    {stressResult.monte_carlo.closing_trades} 笔平仓抽样）
                  </div>
                  <div className="grid grid-cols-3 gap-2 font-mono text-[11px]">
                    <div className="bg-[#111622] rounded p-2">
                      <div className="text-slate-400">5% 悲观收益</div>
                      <div className="text-sm font-semibold mt-0.5 text-amber-300">
                        {fmtPct(stressResult.monte_carlo.p05_return)}
                      </div>
                    </div>
                    <div className="bg-[#111622] rounded p-2">
                      <div className="text-slate-400">50% 中位收益</div>
                      <div className="text-sm font-semibold mt-0.5 text-sky-300">
                        {fmtPct(stressResult.monte_carlo.p50_return)}
                      </div>
                    </div>
                    <div className="bg-[#111622] rounded p-2">
                      <div className="text-slate-400">95% 乐观收益</div>
                      <div className={`text-sm font-semibold mt-0.5 ${upText}`}>
                        {fmtPct(stressResult.monte_carlo.p95_return)}
                      </div>
                    </div>
                    <div className="bg-[#111622] rounded p-2">
                      <div className="text-slate-400">95% 极端回撤</div>
                      <div className={`text-sm font-semibold mt-0.5 ${downText}`}>
                        -{(Number(stressResult.monte_carlo.p95_max_drawdown) * 100).toFixed(2)}%
                      </div>
                    </div>
                    <div className="bg-[#111622] rounded p-2">
                      <div className="text-slate-400">99% 尾部回撤</div>
                      <div className={`text-sm font-semibold mt-0.5 ${downText}`}>
                        -{(Number(stressResult.monte_carlo.p99_max_drawdown) * 100).toFixed(2)}%
                      </div>
                    </div>
                    <div className="bg-[#111622] rounded p-2">
                      <div className="text-slate-400">盈利概率</div>
                      <div className="text-sm font-semibold mt-0.5 text-slate-100">
                        {(Number(stressResult.monte_carlo.prob_of_profit) * 100).toFixed(1)}%
                      </div>
                    </div>
                  </div>
                </div>

                <div className="rounded-lg border border-[#253149] bg-[#0e131d] p-3">
                  <div className="font-semibold text-slate-100 mb-2">
                    滑点摩擦敏感性压测（基准 {stressResult.slippage_sensitivity.base_slippage_bps} bps）
                  </div>
                  <table className="w-full text-right font-mono text-[11px] border-collapse">
                    <thead>
                      <tr className="text-slate-400 border-b border-[#1f293d]">
                        <th className="py-1 text-left">滑点倍数</th>
                        <th className="py-1">实际 bps</th>
                        <th className="py-1">总收益率</th>
                        <th className="py-1">夏普</th>
                        <th className="py-1">最大回撤</th>
                      </tr>
                    </thead>
                    <tbody>
                      {stressResult.slippage_sensitivity.points.map((pt) => (
                        <tr key={pt.multiplier} className="border-b border-[#1a2234]">
                          <td className="py-1 text-left text-sky-300">{pt.multiplier}x</td>
                          <td className="py-1">{pt.slippage_bps}</td>
                          <td
                            className={`py-1 font-semibold ${
                              Number(pt.total_return) >= 0 ? upText : downText
                            }`}
                          >
                            {fmtPct(pt.total_return)}
                          </td>
                          <td className="py-1">{Number(pt.sharpe_ratio).toFixed(2)}</td>
                          <td className={`py-1 ${downText}`}>
                            -{(Number(pt.max_drawdown) * 100).toFixed(2)}%
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            )}
          </div>
        )}

        {tab === 'experiments' && (
          <div className="space-y-2.5">
            <div className="flex items-center justify-between">
              <span className="text-slate-400">
                每次点击「运行回测」自动持久化到 `data/experiments.db`（最近 50 条）
              </span>
              <button
                type="button"
                onClick={loadExperiments}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded bg-[#1a2234] text-slate-300 hover:text-white border border-[#253149]"
              >
                <RefreshCw className={`w-3 h-3 ${expLoading ? 'animate-spin' : ''}`} />
                刷新
              </button>
            </div>
            {experiments.length === 0 ? (
              <div className="text-slate-500 py-4 text-center">暂无历史回测实验记录</div>
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-left font-mono text-[11px] border-collapse">
                  <thead>
                    <tr className="text-slate-400 border-b border-[#1f293d]">
                      <th className="py-1.5 pr-2">#</th>
                      <th className="py-1.5 px-2">时间</th>
                      <th className="py-1.5 px-2">标签 / 策略</th>
                      <th className="py-1.5 px-2 text-right">总收益</th>
                      <th className="py-1.5 px-2 text-right">夏普</th>
                      <th className="py-1.5 px-2 text-right">卡玛</th>
                      <th className="py-1.5 px-2 text-right">最大回撤</th>
                      <th className="py-1.5 px-2 text-right">成交数</th>
                      <th className="py-1.5 pl-2 text-right">操作</th>
                    </tr>
                  </thead>
                  <tbody>
                    {experiments.map((e) => (
                      <tr key={e.id} className="border-b border-[#1a2234]">
                        <td className="py-1.5 pr-2 text-slate-400">{e.id}</td>
                        <td className="py-1.5 px-2 text-slate-400">{e.created_at}</td>
                        <td className="py-1.5 px-2 text-sky-300">{e.label}</td>
                        <td
                          className={`py-1.5 px-2 text-right font-semibold ${
                            Number(e.total_return) >= 0 ? upText : downText
                          }`}
                        >
                          {fmtPct(e.total_return)}
                        </td>
                        <td className="py-1.5 px-2 text-right">{Number(e.sharpe_ratio).toFixed(2)}</td>
                        <td className="py-1.5 px-2 text-right">{Number(e.calmar_ratio).toFixed(2)}</td>
                        <td className={`py-1.5 px-2 text-right ${downText}`}>
                          -{(Number(e.max_drawdown) * 100).toFixed(2)}%
                        </td>
                        <td className="py-1.5 px-2 text-right">{e.total_trades}</td>
                        <td className="py-1.5 pl-2 text-right">
                          <button
                            type="button"
                            onClick={async () => {
                              await deleteExperimentApi(e.id);
                              loadExperiments();
                            }}
                            className="text-slate-500 hover:text-rose-400 p-1"
                            title="删除记录"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>
        )}

        {tab === 'paper' && (
          <div className="grid grid-cols-1 xl:grid-cols-2 gap-3.5">
            <div className="rounded-lg border border-[#253149] bg-[#0e131d] p-3 space-y-2.5">
              <div className="flex items-center justify-between">
                <span className="font-semibold text-slate-100">
                  仿真交易台 (`quant-live` · {paperSnap?.gateway ?? 'paper-sim-v1'})
                </span>
                <button
                  type="button"
                  onClick={async () => {
                    const res = await resetPaperApi('1000000');
                    setPaperSnap(res.snapshot);
                    setPaperMsg('仿真账户已重置为 ¥1,000,000');
                  }}
                  className="text-[11px] px-2 py-0.5 rounded bg-[#1a2234] text-slate-300 border border-[#253149] hover:text-white"
                >
                  重置账户
                </button>
              </div>

              {paperSnap && (
                <div className="grid grid-cols-3 gap-2 font-mono text-[11px]">
                  <div className="bg-[#111622] rounded p-2">
                    <div className="text-slate-400">总权益</div>
                    <div className="text-slate-100 font-semibold">¥{paperSnap.account.total_equity}</div>
                  </div>
                  <div className="bg-[#111622] rounded p-2">
                    <div className="text-slate-400">可用资金</div>
                    <div className="text-slate-100">¥{paperSnap.account.available_cash}</div>
                  </div>
                  <div className="bg-[#111622] rounded p-2">
                    <div className="text-slate-400">持仓 / 成交</div>
                    <div className="text-sky-300">
                      {paperSnap.positions.length} 仓 / {paperSnap.fills.length} 笔
                    </div>
                  </div>
                </div>
              )}

              <div className="grid grid-cols-4 gap-1.5">
                <select
                  value={paperSymbol}
                  onChange={(e) => setPaperSymbol(e.target.value)}
                  className="bg-[#0b0e14] border border-[#253149] rounded px-2 py-1 font-mono text-slate-100"
                >
                  {instruments.map((i) => (
                    <option key={i.symbol} value={i.symbol}>
                      {i.symbol}
                    </option>
                  ))}
                </select>
                <select
                  value={paperSide}
                  onChange={(e) => setPaperSide(e.target.value as 'buy' | 'sell')}
                  className="bg-[#0b0e14] border border-[#253149] rounded px-2 py-1 text-slate-100"
                >
                  <option value="buy">买入</option>
                  <option value="sell">卖出</option>
                </select>
                <input
                  value={paperPrice}
                  onChange={(e) => setPaperPrice(e.target.value)}
                  placeholder="限价"
                  className="bg-[#0b0e14] border border-[#253149] rounded px-2 py-1 font-mono text-slate-100"
                />
                <input
                  value={paperQty}
                  onChange={(e) => setPaperQty(e.target.value)}
                  placeholder="数量"
                  className="bg-[#0b0e14] border border-[#253149] rounded px-2 py-1 font-mono text-slate-100"
                />
              </div>

              <div className="flex gap-2">
                <button
                  type="button"
                  onClick={handlePaperOrder}
                  className="flex-1 py-1.5 rounded bg-sky-500 hover:bg-sky-400 text-slate-950 font-semibold"
                >
                  提交仿真限价单
                </button>
                <button
                  type="button"
                  onClick={handlePaperQuote}
                  className="flex-1 py-1.5 rounded bg-emerald-500/20 hover:bg-emerald-500/30 text-emerald-300 border border-emerald-500/40 font-semibold"
                >
                  推送实时行情撮合
                </button>
              </div>
              {paperMsg && <div className="text-[11px] font-mono text-sky-300">{paperMsg}</div>}
            </div>

            <div className="rounded-lg border border-[#253149] bg-[#0e131d] p-3 space-y-2.5">
              <div className="font-semibold text-slate-100">
                实时告警推送（飞书 / 钉钉 / Telegram / Webhook）
              </div>
              <div className="grid grid-cols-3 gap-2">
                <select
                  value={webhookChannel}
                  onChange={(e) =>
                    setWebhookChannel(
                      e.target.value as 'feishu' | 'dingtalk' | 'telegram' | 'custom'
                    )
                  }
                  className="bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-slate-100"
                >
                  <option value="feishu">飞书机器人</option>
                  <option value="dingtalk">钉钉机器人</option>
                  <option value="telegram">Telegram Bot</option>
                  <option value="custom">通用 JSON</option>
                </select>
                <input
                  value={webhookUrl}
                  onChange={(e) => setWebhookUrl(e.target.value)}
                  placeholder="https://... 或 dry-run://preview"
                  className="col-span-2 bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 font-mono text-slate-100"
                />
              </div>
              <button
                type="button"
                onClick={handleWebhookTest}
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded bg-violet-500/20 hover:bg-violet-500/30 text-violet-200 border border-violet-500/40 font-semibold"
              >
                <Send className="w-3.5 h-3.5" />
                发送 / 预览告警消息
              </button>
              {webhookRes && (
                <div className="bg-[#0b0e14] border border-[#1f293d] rounded p-2 font-mono text-[10px] text-slate-300 overflow-x-auto">
                  <div>
                    状态：{webhookRes.delivered ? '✅ 已推送' : 'ℹ️ 预览模式'} ·{' '}
                    {webhookRes.status_detail}
                  </div>
                  <pre className="mt-1 text-sky-300">
                    {JSON.stringify(webhookRes.payload_preview, null, 2)}
                  </pre>
                </div>
              )}
            </div>
          </div>
        )}

        {(tab === 'pro_research' || tab === 'live_pipeline') && (
          <ProQuantSuitePanel mode={tab} instruments={instruments} />
        )}
      </div>
    </div>
  );
};
