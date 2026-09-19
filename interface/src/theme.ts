/**
 * One palette, drawn from the GaugeData logo (gd_logo_fin.svg). The three
 * gauges up top are the legend — a merchant learns the code once there, and
 * every section bar below reuses the same three colours so the bar tells you
 * what the box is about before you read the title:
 *
 *   purple — people / live behaviour (Live Visitors gauge; Live Activity,
 *            Live Scout Review)
 *   green  — money (Checkout gauge; Recent Orders, Live Discount, Live Scout
 *            Actions, the plan)
 *   blue   — the store itself: speed, SEO, weekly overview, upkeep (Store
 *            Speed gauge; This Week, Refresh Product Pages)
 *
 *   pink   — needs you now, and nothing else: the Problems tile, a critical
 *            finding, the Stop button, the Pause toggle.
 *   gray   — not a "colour": saved/archive sections get a light muted bar
 *            (Full History, the actions log).
 */
export const C = {
  blue: '#4f6bb3',
  purple: '#aa68ab',
  green: '#1f9d55',
  pink: '#ff004f',
  gray: '#6d7175',
} as const;

// Header metric cards.
export const CARD_COLOR = {
  speed: C.blue,
  shoppers: C.purple,
  checkout: C.green,
} as const;

// Section heading bars — same three as the gauges, assigned by what the
// section is about. Archive sections pass `muted` instead (light gray bar).
export const SECTION_COLOR = {
  people: C.purple,
  money: C.green,
  store: C.blue,
} as const;
