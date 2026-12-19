import React, { useRef, useState } from 'react';
import { X, Upload, Database, Loader2 } from 'lucide-react';
import type { UploadMarketPayload } from '../api';

interface CsvImportModalProps {
  open: boolean;
  onClose: () => void;
  onImport: (payload: UploadMarketPayload) => Promise<void>;
}

const SAMPLE_CSV = `trade_date,open,high,low,close,vol
20250102,100.00,103.50,99.20,102.80,152000
20250103,103.00,106.20,102.10,105.40,184000
20250106,105.20,107.80,104.00,104.60,141000
20250107,104.80,109.10,104.50,108.90,210000
20250108,109.00,111.40,107.60,110.20,196000`;

export const CsvImportModal: React.FC<CsvImportModalProps> = ({ open, onClose, onImport }) => {
  const [symbol, setSymbol] = useState('300750.SZ');
  const [name, setName] = useState('宁德时代');
  const [exchange, setExchange] = useState('SZSE');
  const [assetType, setAssetType] = useState<'stock' | 'future'>('stock');
  const [tPlusN, setTPlusN] = useState(1);
  const [lotSize, setLotSize] = useState('100');
  const [multiplier, setMultiplier] = useState('10');
  const [marginRate, setMarginRate] = useState('0.12');
  const [priceTick, setPriceTick] = useState('0.01');
  const [priceLimitPct, setPriceLimitPct] = useState('0.20');
  const [csvContent, setCsvContent] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const fileRef = useRef<HTMLInputElement | null>(null);

  if (!open) return null;

  const handleFilePick = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const text = await file.text();
    setCsvContent(text);
    const stem = file.name.replace(/\.csv$/i, '');
    if (stem && (!symbol || symbol === '300750.SZ')) {
      setSymbol(stem.toUpperCase());
    }
    e.target.value = '';
  };

  const handleSubmit = async () => {
    setErr(null);
    if (!symbol.trim()) {
      setErr('请填写标的代码');
      return;
    }
    if (!csvContent.trim()) {
      setErr('请上传或粘贴 CSV 行情数据');
      return;
    }
    setSubmitting(true);
    try {
      await onImport({
        symbol: symbol.trim(),
        name: name.trim() || symbol.trim(),
        exchange: exchange.trim() || 'CUSTOM',
        asset_type: assetType,
        t_plus_n: assetType === 'stock' ? tPlusN : undefined,
        lot_size: assetType === 'stock' ? lotSize : undefined,
        multiplier: assetType === 'future' ? multiplier : undefined,
        margin_rate: assetType === 'future' ? marginRate : undefined,
        price_tick: priceTick,
        price_limit_pct: priceLimitPct.trim() || undefined,
        csv_content: csvContent,
      });
      onClose();
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 bg-black/70 backdrop-blur-sm flex items-center justify-center p-4">
      <div className="w-full max-w-2xl bg-[#111622] border border-[#253149] rounded-xl shadow-2xl overflow-hidden">
        <div className="px-4 py-3 border-b border-[#1f293d] flex items-center justify-between bg-[#0e131d]">
          <div className="flex items-center gap-2 text-sm font-semibold text-slate-100">
            <Database className="w-4 h-4 text-sky-400" />
            导入真实行情 CSV（自动兼容 Tushare / AkShare / Yahoo / TradingView）
          </div>
          <button
            type="button"
            onClick={onClose}
            className="text-slate-400 hover:text-slate-100 p-1 rounded"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-4 space-y-3.5 max-h-[78vh] overflow-y-auto text-xs">
          {err && (
            <div className="px-3 py-2 rounded bg-rose-500/15 border border-rose-500/40 text-rose-200">
              {err}
            </div>
          )}

          <div className="grid grid-cols-2 md:grid-cols-4 gap-2.5">
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">标的代码</label>
              <input
                value={symbol}
                onChange={(e) => setSymbol(e.target.value)}
                placeholder="如 300750.SZ"
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2.5 py-1.5 font-mono text-slate-100"
              />
            </div>
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">名称</label>
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="如 宁德时代"
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2.5 py-1.5 text-slate-100"
              />
            </div>
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">交易所</label>
              <input
                value={exchange}
                onChange={(e) => setExchange(e.target.value)}
                placeholder="SSE / SZSE / CFFEX"
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2.5 py-1.5 font-mono text-slate-100"
              />
            </div>
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">品种类型</label>
              <select
                value={assetType}
                onChange={(e) => setAssetType(e.target.value as 'stock' | 'future')}
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2.5 py-1.5 text-slate-100"
              >
                <option value="stock">股票 / ETF (Stock)</option>
                <option value="future">期货合约 (Future)</option>
              </select>
            </div>
          </div>

          <div className="grid grid-cols-2 md:grid-cols-4 gap-2.5">
            {assetType === 'stock' ? (
              <>
                <div>
                  <label className="block text-[11px] text-slate-400 mb-1">T+N 制度</label>
                  <input
                    type="number"
                    min={0}
                    max={2}
                    value={tPlusN}
                    onChange={(e) => setTPlusN(Number(e.target.value) || 0)}
                    className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2.5 py-1.5 font-mono text-slate-100"
                  />
                </div>
                <div>
                  <label className="block text-[11px] text-slate-400 mb-1">每手股数 (Lot)</label>
                  <input
                    value={lotSize}
                    onChange={(e) => setLotSize(e.target.value)}
                    className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2.5 py-1.5 font-mono text-slate-100"
                  />
                </div>
              </>
            ) : (
              <>
                <div>
                  <label className="block text-[11px] text-slate-400 mb-1">合约乘数</label>
                  <input
                    value={multiplier}
                    onChange={(e) => setMultiplier(e.target.value)}
                    className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2.5 py-1.5 font-mono text-slate-100"
                  />
                </div>
                <div>
                  <label className="block text-[11px] text-slate-400 mb-1">保证金比例</label>
                  <input
                    value={marginRate}
                    onChange={(e) => setMarginRate(e.target.value)}
                    className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2.5 py-1.5 font-mono text-slate-100"
                  />
                </div>
              </>
            )}
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">最小变动价位</label>
              <input
                value={priceTick}
                onChange={(e) => setPriceTick(e.target.value)}
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2.5 py-1.5 font-mono text-slate-100"
              />
            </div>
            <div>
              <label className="block text-[11px] text-slate-400 mb-1">涨跌停比例 (可选)</label>
              <input
                value={priceLimitPct}
                onChange={(e) => setPriceLimitPct(e.target.value)}
                placeholder="如 0.10 或留空"
                className="w-full bg-[#0b0e14] border border-[#253149] rounded px-2.5 py-1.5 font-mono text-slate-100"
              />
            </div>
          </div>

          <div>
            <div className="flex items-center justify-between mb-1.5">
              <label className="text-[11px] text-slate-400">
                CSV 内容（支持 date/trade_date/timestamp, open, high, low, close, volume/vol）
              </label>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => setCsvContent(SAMPLE_CSV)}
                  className="text-[11px] px-2 py-0.5 rounded bg-[#1a2234] text-slate-300 hover:text-white border border-[#253149]"
                >
                  填入示例 CSV
                </button>
                <button
                  type="button"
                  onClick={() => fileRef.current?.click()}
                  className="inline-flex items-center gap-1 text-[11px] px-2 py-0.5 rounded bg-sky-500/20 text-sky-300 border border-sky-500/40 hover:bg-sky-500/30"
                >
                  <Upload className="w-3 h-3" />
                  选择本地 .csv
                </button>
                <input
                  ref={fileRef}
                  type="file"
                  accept=".csv,text/csv"
                  className="hidden"
                  onChange={handleFilePick}
                />
              </div>
            </div>
            <textarea
              rows={8}
              value={csvContent}
              onChange={(e) => setCsvContent(e.target.value)}
              spellCheck={false}
              placeholder="trade_date,open,high,low,close,vol&#10;20250102,100.00,105.50,99.10,104.25,120000"
              className="w-full bg-[#0b0e14] border border-[#253149] rounded p-2.5 font-mono text-[11px] text-sky-200 focus:outline-none focus:border-sky-500"
            />
          </div>
        </div>

        <div className="px-4 py-3 border-t border-[#1f293d] bg-[#0e131d] flex items-center justify-end gap-2">
          <button
            type="button"
            onClick={onClose}
            className="px-3.5 py-1.5 rounded text-xs bg-[#1a2234] text-slate-300 hover:text-white"
          >
            取消
          </button>
          <button
            type="button"
            disabled={submitting}
            onClick={handleSubmit}
            className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded text-xs font-semibold bg-sky-500 hover:bg-sky-400 disabled:bg-slate-700 text-slate-950"
          >
            {submitting && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
            导入至 Rust 数据仓
          </button>
        </div>
      </div>
    </div>
  );
};
