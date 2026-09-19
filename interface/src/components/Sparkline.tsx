/** Tiny inline trend line built from a number series. Purely decorative
 *  reassurance that data is moving — no axes, no labels. */
export function Sparkline({
  data,
  color = '#4f6bb3',
  width = 132,
  height = 34,
  invert = false,
}: {
  data: number[];
  color?: string;
  width?: number;
  height?: number;
  /** true when lower is better (response time), so the fill still reads "good". */
  invert?: boolean;
}) {
  if (data.length < 2) {
    return <div style={{ width, height }} />;
  }
  const min = Math.min(...data);
  const max = Math.max(...data);
  const span = max - min || 1;
  const step = width / (data.length - 1);
  const points = data.map((v, i) => {
    const norm = (v - min) / span;
    const y = invert ? norm * (height - 4) + 2 : height - 2 - norm * (height - 4);
    return [i * step, y] as const;
  });
  const line = points.map(([x, y], i) => `${i === 0 ? 'M' : 'L'}${x.toFixed(1)} ${y.toFixed(1)}`).join(' ');
  const area = `${line} L${width} ${height} L0 ${height} Z`;

  return (
    <svg width={width} height={height} viewBox={`0 0 ${width} ${height}`} aria-hidden="true">
      <path d={area} fill={color} opacity={0.12} />
      <path d={line} fill="none" stroke={color} strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />
      <circle cx={points[points.length - 1][0]} cy={points[points.length - 1][1]} r={2.6} fill={color} />
    </svg>
  );
}
