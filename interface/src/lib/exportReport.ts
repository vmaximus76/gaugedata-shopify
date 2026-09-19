import type { Broadcast, DashboardMetrics } from '../hooks/useLiveMetrics';
import type { WeeklySummary } from '../components/WeeklySummaryCard';

const downloadBlob = (blob: Blob, filename: string) => {
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = filename;
  link.click();
  URL.revokeObjectURL(url);
};

export const exportActivityCsv = (broadcasts: Broadcast[]) => {
  const rows = [
    ['Time', 'Activity', 'Detail', 'Device', 'Browser', 'Source', 'Visitor'],
    ...broadcasts.map((b) => [
      b.time,
      b.message,
      b.detail,
      b.device,
      b.browser,
      b.source,
      b.visitor,
    ]),
  ];
  const csv = rows
    .map((row) => row.map((cell) => `"${String(cell ?? '').replace(/"/g, '""')}"`).join(','))
    .join('\n');
  downloadBlob(new Blob([csv], { type: 'text/csv' }), 'gaugedata-live-activity.csv');
};

// A lightweight print-to-PDF summary rather than a bundled PDF-generation
// library -- the merchant's browser print dialog already offers "Save as
// PDF", which covers the same outcome without adding build weight.
export const downloadSpeedHealthSummary = (metrics: DashboardMetrics) => {
  const printWindow = window.open('', '_blank', 'width=640,height=800');
  if (!printWindow) return;

  // Pipeline latency thresholds: under 200ms reads as healthy for a polled
  // telemetry round-trip; above that suggests daemon or network trouble.
  const speedStatus = metrics.storeSpeedMs > 0 && metrics.storeSpeedMs < 200 ? 'Responsive' : 'Needs attention';
  const checkoutStatus = metrics.checkoutErrorRate === 0 ? '100% Secure' : `${(100 - metrics.checkoutErrorRate).toFixed(0)}% Secure`;
  const generatedAt = new Date().toLocaleString('en-US', { hour12: true });

  printWindow.document.write(`
    <!doctype html>
    <html>
      <head>
        <title>Store Speed Health Summary</title>
        <style>
          body { font-family: -apple-system, 'Segoe UI', sans-serif; padding: 40px; color: #1a1a1a; }
          h1 { font-size: 22px; margin-bottom: 4px; }
          .meta { color: #666; font-size: 12px; margin-bottom: 24px; }
          .row { display: flex; justify-content: space-between; padding: 12px 0; border-bottom: 1px solid #e1e1e1; }
          .label { color: #666; }
          .value { font-weight: 600; }
        </style>
      </head>
      <body>
        <h1>Store Speed Health Summary</h1>
        <div class="meta">Generated ${generatedAt}</div>
        <div class="row"><span class="label">Store Speed Health</span><span class="value">${speedStatus}</span></div>
        <div class="row"><span class="label">Visitors Onsite</span><span class="value">${metrics.liveShoppers}</span></div>
        <div class="row"><span class="label">Checkout Pipeline Success</span><span class="value">${checkoutStatus}</span></div>
      </body>
    </html>
  `);
  printWindow.document.close();
  printWindow.focus();
  printWindow.print();
};

const eventTime = (ms: number) =>
  new Date(ms).toLocaleString('en-US', { hour12: true });

/** Full event-level CSV: one row per storefront event this week. */
export const exportWeeklyCsv = (s: WeeklySummary) => {
  const rows = [
    ['Time', 'What happened'],
    ['Visitors', String(s.visitors)],
    ['Page views', String(s.views)],
    ['Cart adds', String(s.cartAdds)],
    ['Checkouts started', String(s.checkoutStarts)],
    ['Checkout errors', String(s.checkoutErrors)],
    [],
    ['Time', 'Event'],
    ...s.events.map((e) => [eventTime(e.receivedAt), e.payload]),
  ];
  const csv = rows.map((row) => row.map((cell) => `"${cell.replace(/"/g, '""')}"`).join(',')).join('\n');
  downloadBlob(new Blob([csv], { type: 'text/csv' }), 'gaugedata-weekly-report.csv');
};

/** Printable weekly report -- browser print dialog offers "Save as PDF". */
export const printWeeklyReport = (s: WeeklySummary) => {
  const w = window.open('', '_blank', 'width=720,height=900');
  if (!w) return;
  const li = (items: Array<{ name: string; count: number }>, unit: string) =>
    items.map((i) => `<li>${i.name} — ${i.count} ${unit}</li>`).join('');
  w.document.write(`<!doctype html><html><head><title>GaugeData Weekly Report</title>
    <style>body{font-family:-apple-system,'Segoe UI',sans-serif;padding:40px;color:#1a1a1a}
    h1{font-size:22px;margin-bottom:4px}.meta{color:#666;font-size:12px;margin-bottom:24px}
    table{width:100%;border-collapse:collapse;margin-bottom:24px}
    td,th{padding:10px 0;border-bottom:1px solid #e1e1e1;text-align:left}
    th{color:#666;font-weight:500}</style></head><body>
    <h1>Your Week in Plain Numbers</h1>
    <div class="meta">Generated ${new Date().toLocaleString('en-US', { hour12: true })}</div>
    <table>
      <tr><th>Visitors</th><td>${s.visitors.toLocaleString()}</td></tr>
      <tr><th>Page views</th><td>${s.views.toLocaleString()}</td></tr>
      <tr><th>Items added to carts</th><td>${s.cartAdds.toLocaleString()}</td></tr>
      <tr><th>Checkouts started</th><td>${s.checkoutStarts.toLocaleString()}</td></tr>
      <tr><th>Checkout errors</th><td>${s.checkoutErrors.toLocaleString()}</td></tr>
    </table>
    ${s.topPages.length ? `<h3>Most-viewed pages</h3><ul>${li(s.topPages, 'views')}</ul>` : ''}
    ${s.topItems.length ? `<h3>Most-added items</h3><ul>${li(s.topItems, 'adds')}</ul>` : ''}
    </body></html>`);
  w.document.close();
  w.focus();
  w.print();
};

/** Copies the plain-English summary for pasting into email/text. */
export const copyWeeklySummary = async (text: string) => {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    /* clipboard blocked: no-op, merchant still has the text on screen */
  }
};
