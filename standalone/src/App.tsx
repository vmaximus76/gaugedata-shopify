/**
 * GaugeData standalone shell — v0 scaffold (2026-09-02).
 * Kept fully separate from interface/ (Shopify SKU) per SPEC ground rule 4.
 * Roadmap: email/password auth → site keys → live gauges (reuse the metric
 * concepts from interface/) → schema-graph status panel (the lead feature).
 */
export function App() {
  return (
    <div style={{ fontFamily: 'sans-serif', padding: 40, maxWidth: 720 }}>
      <h1 style={{ letterSpacing: '0.04em' }}>GAUGEDATA</h1>
      <p><b>Your site, found.</b> Real-time visitor telemetry, AI actions, and a complete
      structured-data graph — one pasted line, any website, zero configuration.</p>
      <p style={{ color: '#555' }}>Shell scaffold — auth and live data wiring land next
      (see ../SPEC.md §7 Enterprise track).</p>
    </div>
  )
}
