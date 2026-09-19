/** Colours for telling one anonymous visitor from another at a glance.
 *  Deliberately clear of the app's own palette -- blue #4f6bb3, purple
 *  #aa68ab, green #1f9d55, pink #ff004f, grey, amber -- so a visitor dot
 *  never reads as an event kind or a section accent. Every one is a
 *  distinct hue; past the twelfth simultaneous visitor (rare) they repeat. */
const VISITOR_COLORS = [
  '#0f9b8e', // teal
  '#e2681c', // burnt orange
  '#5a4fcf', // indigo
  '#b23c6d', // mulberry
  '#1a8fb0', // lagoon
  '#7d8b1f', // olive
  '#8a4fc4', // amethyst
  '#a65a2e', // sienna
  '#d24b3e', // vermilion
  '#2f9c7d', // spearmint
  '#6b4c8f', // dusty violet
  '#c2607f', // rose-mauve
];

interface HasVisitor {
  visitor?: string;
  at: number;
}

/** A colour per visitor in `items`, assigned by when they first showed up,
 *  so the same person keeps the same colour as the feed refreshes and you
 *  can follow one visitor's moves down a mixed stream. No label -- just the
 *  colour. */
export function visitorColors(items: HasVisitor[]): Map<string, string> {
  const firstSeen = new Map<string, number>();
  for (const b of items) {
    if (!b.visitor) continue;
    const prev = firstSeen.get(b.visitor);
    if (prev === undefined || b.at < prev) firstSeen.set(b.visitor, b.at);
  }

  const ordered = [...firstSeen.entries()]
    .sort((a, b) => a[1] - b[1])
    .map(([visitor]) => visitor);

  const colors = new Map<string, string>();
  ordered.forEach((visitor, i) => {
    colors.set(visitor, VISITOR_COLORS[i % VISITOR_COLORS.length]);
  });
  return colors;
}
