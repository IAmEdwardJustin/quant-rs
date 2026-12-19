import React, { useRef } from 'react';
import { Play, Upload, Sliders, Layers, Loader2, Database, ShieldAlert } from 'lucide-react';
import type { InstrumentDto, SelectedStrategyConfig, StrategyMetaDto } from '../types';

interface SidebarConfigProps {
  instruments: InstrumentDto[];
  selectedSymbols: string[];
  onToggleSymbol: (symbol: string) => void;
  onOpenCsvModal: () => void;
  strategyMetas: StrategyMetaDto[];
  strategyConfigs: SelectedStrategyConfig[];
  onToggleStrategy: (name: string) => void;
  onUpdateStrategyParams: (name: string, paramsText: string) => void;
  onUploadPythonFile: (file: File) => Promise<void>;
  initialCapital: string;
  setInitialCapital: (v: string) => void;
  slippageBps: string;
  setSlippageBps: (v: string) => void;
  stockCommissionRate: string;
  setStockCommissionRate: (v: string) => void;
  stockStampDutyRate: string;
  setStockStampDutyRate: (v: string) => void;
  futureCommissionRate: string;
  setFutureCommissionRate: (v: string) => void;
  futureCloseTodayRate: string;
  setFutureCloseTodayRate: (v: string) => void;
  latencyMs: number;
  setLatencyMs: (v: number) => void;
  startDate: string;
  setStartDate: (v: string) => void;
  endDate: string;
  setEndDate: (v: string) => void;
  benchmarkSymbol: string;
  setBenchmarkSymbol: (v: string) => void;
  maxPositionPct: string;
  setMaxPositionPct: (v: string) => void;
  maxDrawdownHaltPct: string;
  setMaxDrawdownHaltPct: (v: string) => void;
  maintenanceMarginRatio: string;
  setMaintenanceMarginRatio: (v: string) => void;
  sizingMode: string;
  setSizingMode: (v: string) => void;
  sizingValue: string;
  setSizingValue: (v: string) => void;
  experimentLabel: string;
  setExperimentLabel: (v: string) => void;
  running: boolean;
  onRunBacktest: () => void;
}

export const SidebarConfig: React.FC<SidebarConfigProps> = ({
  instruments,
  selectedSymbols,
  onToggleSymbol,
  onOpenCsvModal,
  strategyMetas,
  strategyConfigs,
  onToggleStrategy,
  onUpdateStrategyParams,
  onUploadPythonFile,
  initialCapital,
  setInitialCapital,
  slippageBps,
  setSlippageBps,
  stockCommissionRate,
  setStockCommissionRate,
  stockStampDutyRate,
  setStockStampDutyRate,
  futureCommissionRate,
  setFutureCommissionRate,
  futureCloseTodayRate,
  setFutureCloseTodayRate,
  latencyMs,
  setLatencyMs,
  startDate,
  setStartDate,
  endDate,
  setEndDate,
  benchmarkSymbol,
  setBenchmarkSymbol,
  maxPositionPct,
  setMaxPositionPct,
  maxDrawdownHaltPct,
  setMaxDrawdownHaltPct,
  maintenanceMarginRatio,
  setMaintenanceMarginRatio,
  sizingMode,
  setSizingMode,
  sizingValue,
  setSizingValue,
  experimentLabel,
  setExperimentLabel,
  running,
  onRunBacktest,
}) => {
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const handleFileChange = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (file) {
      await onUploadPythonFile(file);
      e.target.value = '';
    }
  };

  return (
    <aside className="w-80 xl:w-[348px] shrink-0 bg-[#0d121f]/95 border-r border-slate-800/80 flex flex-col h-full overflow-hidden">
      <div className="px-4 py-3 border-b border-[#1f293d] flex items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Sliders className="w-4 h-4 text-sky-400" />
          <span className="text-sm font-semibold tracking-wide text-slate-100">回测配置</span>
        </div>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={onOpenCsvModal}
            className="inline-flex items-center gap-1 text-[11px] px-2 py-1 rounded bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 hover:bg-emerald-500/25 transition"
            title="导入真实 CSV 行情标的"
          >
            <Database className="w-3 h-3" />
            导入 CSV
          </button>
          <button
            type="button"
            onClick={() => fileInputRef.current?.click()}
            className="inline-flex items-center gap-1 text-[11px] px-2 py-1 rounded bg-sky-500/15 text-sky-300 border border-sky-500/30 hover:bg-sky-500/25 transition"
            title="导入自定义 .py 策略"
          >
            <Upload className="w-3 h-3" />
            导入 .py
          </button>
        </div>
        <input
          ref={fileInputRef}
          type="file"
          accept=".py"
          className="hidden"
          onChange={handleFileChange}
        />
      </div>

      <div className="flex-1 overflow-y-auto p-4 space-y-5">
        {/* 标的池选择 */}
        <section>
          <div className="text-xs font-semibold uppercase tracking-wider text-slate-400 mb-2 flex items-center gap-1.5">
            <Layers className="w-3.5 h-3.5 text-slate-400" />
            回测标的（股票 / 期货）
          </div>
          <div className="grid grid-cols-1 gap-1.5">
            {instruments.map((inst) => {
              const checked = selectedSymbols.includes(inst.symbol);
              const isFuture = inst.asset_class.type === 'future';
              return (
                <label
                  key={inst.symbol}
                  className={`flex items-center justify-between px-2.5 py-2 rounded border text-xs cursor-pointer transition ${
                    checked
                      ? 'bg-[#172033] border-sky-500/50 text-slate-100'
                      : 'bg-[#0e131d] border-[#1f293d] text-slate-400 hover:border-slate-600'
                  }`}
                >
                  <div className="flex items-center gap-2">
                    <input
                      type="checkbox"
                      checked={checked}
                      onChange={() => onToggleSymbol(inst.symbol)}
                      className="accent-sky-500 rounded"
                    />
                    <div>
                      <div className="font-mono font-medium">{inst.symbol}</div>
                      <div className="text-[11px] text-slate-400">{inst.name}</div>
                    </div>
                  </div>
                  <span
                    className={`px-1.5 py-0.5 rounded text-[10px] font-mono uppercase ${
                      isFuture
                        ? 'bg-amber-500/15 text-amber-300 border border-amber-500/30'
                        : 'bg-emerald-500/15 text-emerald-300 border border-emerald-500/30'
                    }`}
                  >
                    {isFuture ? '期货' : '股票'}
                  </span>
                </label>
              );
            })}
          </div>
        </section>

        {/* 策略选择与动态 JSON 参数 */}
        <section>
          <div className="text-xs font-semibold uppercase tracking-wider text-slate-400 mb-2">
            策略组合与 JSON 参数
          </div>
          <div className="space-y-2.5">
            {strategyConfigs.map((cfg) => {
              const meta = strategyMetas.find((m) => m.name === cfg.name);
              const isPy = cfg.kind === 'python';
              return (
                <div
                  key={cfg.name}
                  className={`rounded border p-2.5 transition ${
                    cfg.enabled
                      ? 'bg-[#151d2e] border-sky-500/40'
                      : 'bg-[#0e131d] border-[#1f293d] opacity-75'
                  }`}
                >
                  <label className="flex items-start justify-between gap-2 cursor-pointer">
                    <div className="flex items-start gap-2">
                      <input
                        type="checkbox"
                        checked={cfg.enabled}
                        onChange={() => onToggleStrategy(cfg.name)}
                        className="mt-0.5 accent-sky-500 rounded"
                      />
                      <div>
                        <div className="text-xs font-medium text-slate-100">
                          {meta?.display_name || cfg.name}
                        </div>
                        {meta?.description && (
                          <div className="text-[11px] text-slate-400 mt-0.5 leading-snug">
                            {meta.description}
                          </div>
                        )}
                      </div>
                    </div>
                    <span
                      className={`shrink-0 px-1.5 py-0.5 rounded text-[10px] font-mono uppercase ${
                        isPy
                          ? 'bg-violet-500/20 text-violet-300 border border-violet-500/30'
                          : 'bg-orange-500/20 text-orange-300 border border-orange-500/30'
                      }`}
                    >
                      {isPy ? 'PY' : 'RS'}
                    </span>
                  </label>

                  {cfg.enabled && (
                    <div className="mt-2">
                      <textarea
                        value={cfg.paramsText}
                        onChange={(e) => onUpdateStrategyParams(cfg.name, e.target.value)}
                        rows={5}
                        spellCheck={false}
                        className="w-full bg-[#0b0e14] border border-[#253149] rounded p-2 text-[11px] font-mono text-sky-200 focus:outline-none focus:border-sky-500 resize-y"
                      />
                      {cfg.paramsError && (
                        <div className="text-[11px] text-rose-400 mt-1">{cfg.paramsError}</div>
                      )}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </section>

        {/* 日期区间与基准 */}
        <section className="space-y-2">
          <div className="text-xs font-semibold uppercase tracking-wider text-slate-400">
            回测区间与绩效基准
          </div>
          <div className="grid grid-cols-2 gap-2">
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">开始日期</label>
              <input
                type="date"
                value={startDate}
                onChange={(e) => setStartDate(e.target.value)}
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-[11px] font-mono text-slate-100"
              />
            </div>
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">结束日期</label>
              <input
                type="date"
                value={endDate}
                onChange={(e) => setEndDate(e.target.value)}
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-[11px] font-mono text-slate-100"
              />
            </div>
          </div>
          <div>
            <label className="block text-[11px] text-slate-400 mb-1">基准标的（Alpha / Beta）</label>
            <select
              value={benchmarkSymbol}
              onChange={(e) => setBenchmarkSymbol(e.target.value)}
              className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-xs font-mono text-slate-100"
            >
              <option value="">无基准</option>
              {instruments.map((inst) => (
                <option key={inst.symbol} value={inst.symbol}>
                  {inst.symbol} · {inst.name}
                </option>
              ))}
            </select>
          </div>
        </section>

        {/* 组合动态头寸管理 + 风控 */}
        <section className="space-y-2">
          <div className="text-xs font-semibold uppercase tracking-wider text-slate-400 flex items-center gap-1.5">
            <ShieldAlert className="w-3.5 h-3.5 text-amber-400" />
            头寸管理与风控强平
          </div>
          <div className="grid grid-cols-3 gap-1.5">
            <div className="col-span-2">
              <label className="block text-[10px] text-slate-400 mb-1">组合定仓模式</label>
              <select
                value={sizingMode}
                onChange={(e) => setSizingMode(e.target.value)}
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-[11px] text-slate-100"
              >
                <option value="disabled">按策略原手数</option>
                <option value="fixed_equity_pct">固定净值比例</option>
                <option value="atr_volatility_target">ATR 波动率目标</option>
              </select>
            </div>
            <div>
              <label className="block text-[10px] text-slate-400 mb-1">目标比例</label>
              <input
                type="text"
                disabled={sizingMode === 'disabled'}
                value={sizingValue}
                onChange={(e) => setSizingValue(e.target.value)}
                placeholder="0.02"
                className="w-full bg-[#0b0e14] disabled:opacity-40 border border-[#253149] rounded px-2 py-1.5 text-[11px] font-mono text-slate-100"
              />
            </div>
          </div>
          <div className="grid grid-cols-3 gap-1.5">
            <div>
              <label className="block text-[10px] text-slate-400 mb-1">单笔敞口上限</label>
              <input
                type="text"
                value={maxPositionPct}
                onChange={(e) => setMaxPositionPct(e.target.value)}
                placeholder="不限"
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-[11px] font-mono text-slate-100"
              />
            </div>
            <div>
              <label className="block text-[10px] text-slate-400 mb-1">回撤熔断线</label>
              <input
                type="text"
                value={maxDrawdownHaltPct}
                onChange={(e) => setMaxDrawdownHaltPct(e.target.value)}
                placeholder="如 0.20"
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-[11px] font-mono text-slate-100"
              />
            </div>
            <div>
              <label className="block text-[10px] text-slate-400 mb-1">维持保证金率</label>
              <input
                type="text"
                value={maintenanceMarginRatio}
                onChange={(e) => setMaintenanceMarginRatio(e.target.value)}
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-[11px] font-mono text-slate-100"
              />
            </div>
          </div>
        </section>

        {/* 资金与费率 */}
        <section className="space-y-2.5">
          <div className="text-xs font-semibold uppercase tracking-wider text-slate-400">
            资金、滑点与双轨费率
          </div>
          <div className="grid grid-cols-2 gap-2">
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">初始资金 (¥)</label>
              <input
                type="text"
                value={initialCapital}
                onChange={(e) => setInitialCapital(e.target.value)}
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-xs font-mono text-slate-100"
              />
            </div>
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">滑点 (bps)</label>
              <input
                type="text"
                value={slippageBps}
                onChange={(e) => setSlippageBps(e.target.value)}
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-xs font-mono text-slate-100"
              />
            </div>
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">股票佣金率</label>
              <input
                type="text"
                value={stockCommissionRate}
                onChange={(e) => setStockCommissionRate(e.target.value)}
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-xs font-mono text-slate-100"
              />
            </div>
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">股票印花税</label>
              <input
                type="text"
                value={stockStampDutyRate}
                onChange={(e) => setStockStampDutyRate(e.target.value)}
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-xs font-mono text-slate-100"
              />
            </div>
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">期货开/平昨费率</label>
              <input
                type="text"
                value={futureCommissionRate}
                onChange={(e) => setFutureCommissionRate(e.target.value)}
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-xs font-mono text-slate-100"
              />
            </div>
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">期货平今费率</label>
              <input
                type="text"
                value={futureCloseTodayRate}
                onChange={(e) => setFutureCloseTodayRate(e.target.value)}
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-xs font-mono text-slate-100"
              />
            </div>
          </div>
          <div className="grid grid-cols-2 gap-2">
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">指令延迟 (ms)</label>
              <input
                type="number"
                min={0}
                value={latencyMs}
                onChange={(e) => setLatencyMs(Number(e.target.value) || 0)}
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-xs font-mono text-slate-100"
              />
            </div>
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">实验快照标签</label>
              <input
                type="text"
                value={experimentLabel}
                onChange={(e) => setExperimentLabel(e.target.value)}
                placeholder="如 v1-baseline"
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2 py-1.5 text-xs font-mono text-slate-100"
              />
            </div>
          </div>
        </section>
      </div>

      <div className="p-4 border-t border-[#1f293d] bg-[#0e131d]">
        <button
          type="button"
          disabled={running}
          onClick={onRunBacktest}
          className="w-full flex items-center justify-center gap-2 py-2.5 px-4 rounded-lg bg-gradient-to-r from-sky-500 to-indigo-500 hover:from-sky-400 hover:to-indigo-400 disabled:from-slate-700 disabled:to-slate-700 disabled:text-slate-400 text-white font-semibold text-sm transition shadow-lg shadow-sky-500/20"
        >
          {running ? (
            <>
              <Loader2 className="w-4 h-4 animate-spin" />
              Rust 引擎回测中...
            </>
          ) : (
            <>
              <Play className="w-4 h-4 fill-current" />
              运行回测（自动归档 SQLite）
            </>
          )}
        </button>
      </div>
    </aside>
  );
};
