import React, { useMemo, useState } from 'react';
import type { ColorScheme, FillDto, OrderDto } from '../types';

interface BlotterTableProps {
  orders: OrderDto[];
  fills: FillDto[];
  colorScheme: ColorScheme;
}

const PAGE_SIZE = 10;

export const BlotterTable: React.FC<BlotterTableProps> = ({ orders, fills, colorScheme }) => {
  const [tab, setTab] = useState<'fills' | 'orders'>('fills');
  const [statusFilter, setStatusFilter] = useState<string>('ALL');
  const [symbolFilter, setSymbolFilter] = useState<string>('ALL');
  const [page, setPage] = useState<number>(1);

  const upClass = colorScheme === 'cn' ? 'text-rose-400' : 'text-emerald-400';
  const downClass = colorScheme === 'cn' ? 'text-emerald-400' : 'text-rose-400';

  const allSymbols = useMemo(() => {
    const s = new Set<string>();
    orders.forEach((o) => s.add(o.symbol));
    fills.forEach((f) => s.add(f.symbol));
    return Array.from(s).sort();
  }, [orders, fills]);

  const filteredFills = useMemo(() => {
    return fills
      .filter((f) => symbolFilter === 'ALL' || f.symbol === symbolFilter)
      .slice()
      .reverse();
  }, [fills, symbolFilter]);

  const filteredOrders = useMemo(() => {
    return orders
      .filter((o) => symbolFilter === 'ALL' || o.symbol === symbolFilter)
      .filter((o) => statusFilter === 'ALL' || o.status === statusFilter)
      .slice()
      .reverse();
  }, [orders, symbolFilter, statusFilter]);

  const totalItems = tab === 'fills' ? filteredFills.length : filteredOrders.length;
  const totalPages = Math.max(1, Math.ceil(totalItems / PAGE_SIZE));
  const safePage = Math.min(page, totalPages);
  const start = (safePage - 1) * PAGE_SIZE;

  const statusBadge = (status: string) => {
    const map: Record<string, { label: string; cls: string }> = {
      filled: { label: '已成', cls: 'bg-emerald-500/15 text-emerald-300 border-emerald-500/30' },
      partially_filled: { label: '部成', cls: 'bg-amber-500/15 text-amber-300 border-amber-500/30' },
      pending: { label: '挂单', cls: 'bg-sky-500/15 text-sky-300 border-sky-500/30' },
      cancelled: { label: '撤单', cls: 'bg-slate-500/20 text-slate-300 border-slate-500/30' },
      rejected: { label: '废单', cls: 'bg-rose-500/20 text-rose-300 border-rose-500/30' },
    };
    const item = map[status] || {
      label: status,
      cls: 'bg-slate-700 text-slate-200 border-slate-600',
    };
    return (
      <span className={`px-1.5 py-0.5 rounded text-[10px] border ${item.cls}`}>{item.label}</span>
    );
  };

  return (
    <div className="bg-[#111622] border border-[#1f293d] rounded-lg overflow-hidden">
      <div className="px-3.5 py-2 border-b border-[#1f293d] flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => {
              setTab('fills');
              setPage(1);
            }}
            className={`px-3 py-1 rounded text-xs font-medium transition ${
              tab === 'fills'
                ? 'bg-sky-500/20 text-sky-300 border border-sky-500/40'
                : 'text-slate-400 hover:text-slate-200'
            }`}
          >
            成交明细 ({fills.length})
          </button>
          <button
            type="button"
            onClick={() => {
              setTab('orders');
              setPage(1);
            }}
            className={`px-3 py-1 rounded text-xs font-medium transition ${
              tab === 'orders'
                ? 'bg-sky-500/20 text-sky-300 border border-sky-500/40'
                : 'text-slate-400 hover:text-slate-200'
            }`}
          >
            挂单记录 ({orders.length})
          </button>
        </div>

        <div className="flex items-center gap-2 text-xs">
          <select
            value={symbolFilter}
            onChange={(e) => {
              setSymbolFilter(e.target.value);
              setPage(1);
            }}
            className="bg-[#0b0e14] border border-[#253149] rounded px-2 py-1 text-xs font-mono text-slate-200"
          >
            <option value="ALL">全部标的</option>
            {allSymbols.map((s) => (
              <option key={s} value={s}>
                {s}
              </option>
            ))}
          </select>

          {tab === 'orders' && (
            <select
              value={statusFilter}
              onChange={(e) => {
                setStatusFilter(e.target.value);
                setPage(1);
              }}
              className="bg-[#0b0e14] border border-[#253149] rounded px-2 py-1 text-xs text-slate-200"
            >
              <option value="ALL">全部状态</option>
              <option value="filled">已成</option>
              <option value="partially_filled">部成</option>
              <option value="cancelled">撤单</option>
              <option value="rejected">废单</option>
              <option value="pending">挂单</option>
            </select>
          )}
        </div>
      </div>

      <div className="overflow-x-auto">
        {tab === 'fills' ? (
          <table className="w-full text-left text-xs font-mono tabular-nums">
            <thead className="bg-[#0e131d] text-slate-400 border-b border-[#1f293d]">
              <tr>
                <th className="px-3 py-2">#</th>
                <th className="px-3 py-2">日期</th>
                <th className="px-3 py-2">策略</th>
                <th className="px-3 py-2">标的</th>
                <th className="px-3 py-2">方向/开平</th>
                <th className="px-3 py-2 text-right">成交价</th>
                <th className="px-3 py-2 text-right">数量</th>
                <th className="px-3 py-2 text-right">佣金 / 印花税</th>
                <th className="px-3 py-2 text-right">实现盈亏</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[#1a2234]">
              {filteredFills.slice(start, start + PAGE_SIZE).map((f) => {
                const isBuy = f.side.toUpperCase() === 'BUY';
                const pnlClass =
                  f.realized_pnl_num > 0
                    ? upClass
                    : f.realized_pnl_num < 0
                    ? downClass
                    : 'text-slate-400';
                return (
                  <tr key={f.fill_id} className="hover:bg-[#161e2e]">
                    <td className="px-3 py-2 text-slate-500">{f.fill_id}</td>
                    <td className="px-3 py-2 text-slate-300">{f.date}</td>
                    <td className="px-3 py-2 text-sky-300">{f.strategy_id}</td>
                    <td className="px-3 py-2 text-slate-100">{f.symbol}</td>
                    <td className="px-3 py-2">
                      <span className={isBuy ? upClass : downClass}>
                        {f.side} · {f.offset}
                      </span>
                    </td>
                    <td className="px-3 py-2 text-right text-slate-100">{f.price}</td>
                    <td className="px-3 py-2 text-right text-slate-200">{f.quantity}</td>
                    <td className="px-3 py-2 text-right text-slate-400">
                      {f.commission} / {f.stamp_duty}
                    </td>
                    <td className={`px-3 py-2 text-right font-semibold ${pnlClass}`}>
                      {f.realized_pnl_num > 0 ? `+${f.realized_pnl}` : f.realized_pnl}
                    </td>
                  </tr>
                );
              })}
              {filteredFills.length === 0 && (
                <tr>
                  <td colSpan={9} className="px-3 py-6 text-center text-slate-500">
                    暂无成交记录
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        ) : (
          <table className="w-full text-left text-xs font-mono tabular-nums">
            <thead className="bg-[#0e131d] text-slate-400 border-b border-[#1f293d]">
              <tr>
                <th className="px-3 py-2">订单ID</th>
                <th className="px-3 py-2">策略</th>
                <th className="px-3 py-2">标的</th>
                <th className="px-3 py-2">方向/类型</th>
                <th className="px-3 py-2 text-right">委托 / 已成</th>
                <th className="px-3 py-2 text-right">均价</th>
                <th className="px-3 py-2">状态</th>
                <th className="px-3 py-2">拒单原因 / 备注</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[#1a2234]">
              {filteredOrders.slice(start, start + PAGE_SIZE).map((o) => (
                <tr key={o.order_id} className="hover:bg-[#161e2e]">
                  <td className="px-3 py-2 text-slate-500">#{o.order_id}</td>
                  <td className="px-3 py-2 text-sky-300">{o.strategy_id}</td>
                  <td className="px-3 py-2 text-slate-100">{o.symbol}</td>
                  <td className="px-3 py-2 text-slate-300">
                    {o.side.toUpperCase()} · {o.order_type} ({o.offset})
                  </td>
                  <td className="px-3 py-2 text-right text-slate-200">
                    {o.quantity} / {o.filled_quantity}
                  </td>
                  <td className="px-3 py-2 text-right text-slate-100">{o.avg_fill_price}</td>
                  <td className="px-3 py-2">{statusBadge(o.status)}</td>
                  <td className="px-3 py-2 text-rose-400 max-w-xs truncate">
                    {o.reject_reason || o.client_order_id || '--'}
                  </td>
                </tr>
              ))}
              {filteredOrders.length === 0 && (
                <tr>
                  <td colSpan={8} className="px-3 py-6 text-center text-slate-500">
                    暂无挂单记录
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        )}
      </div>

      <div className="px-3.5 py-2 border-t border-[#1f293d] flex items-center justify-between text-[11px] text-slate-400 font-mono">
        <span>
          第 {safePage} / {totalPages} 页 · 共 {totalItems} 条
        </span>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            disabled={safePage <= 1}
            onClick={() => setPage((p) => Math.max(1, p - 1))}
            className="px-2 py-0.5 rounded border border-[#253149] disabled:opacity-40 hover:bg-[#1a2234]"
          >
            上一页
          </button>
          <button
            type="button"
            disabled={safePage >= totalPages}
            onClick={() => setPage((p) => Math.min(totalPages, p + 1))}
            className="px-2 py-0.5 rounded border border-[#253149] disabled:opacity-40 hover:bg-[#1a2234]"
          >
            下一页
          </button>
        </div>
      </div>
    </div>
  );
};
