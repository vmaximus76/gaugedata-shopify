import { Text } from '@shopify/polaris';

interface CircularGaugeProps {
  value: number;
  maxValue: number;
  label: string;
  color: string;
  size?: number;
  strokeWidth?: number;
}

// Pure SVG ring, no charting library -- two overlaid circles (a static track
// and a progress arc) plus a value readout absolutely centered over the SVG
// rather than embedded as SVG <text>, so the readout can be normal Polaris
// typography instead of hand-tuned SVG font metrics.
export const CircularGauge = ({ value, maxValue, label, color, size = 120, strokeWidth = 12 }: CircularGaugeProps) => {
  const radius = (size - strokeWidth) / 2;
  const circumference = 2 * Math.PI * radius;
  const clampedValue = Math.min(Math.max(value, 0), maxValue);
  const progress = maxValue > 0 ? clampedValue / maxValue : 0;
  const dashOffset = circumference * (1 - progress);
  const center = size / 2;

  return (
    <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'center', gap: '8px' }}>
      <div style={{ position: 'relative', width: size, height: size }}>
        {/* Rotated so the arc starts at 12 o'clock instead of SVG's default
            3 o'clock start point. */}
        <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} style={{ transform: 'rotate(-90deg)' }}>
          <circle
            cx={center}
            cy={center}
            r={radius}
            fill="none"
            stroke="var(--p-color-border-secondary, #e3e3e3)"
            strokeWidth={strokeWidth}
          />
          <circle
            cx={center}
            cy={center}
            r={radius}
            fill="none"
            stroke={color}
            strokeWidth={strokeWidth}
            strokeLinecap="round"
            strokeDasharray={circumference}
            strokeDashoffset={dashOffset}
            style={{ transition: 'stroke-dashoffset 0.6s ease' }}
          />
        </svg>
        <div
          style={{
            position: 'absolute',
            inset: 0,
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
          }}
        >
          <Text as="span" variant="headingXl" numeric fontWeight="bold">
            {Math.round(clampedValue)}
          </Text>
        </div>
      </div>
      <span
        style={{
          fontSize: '13px',
          fontWeight: 700,
          textTransform: 'uppercase',
          letterSpacing: '0.05em',
          color: '#3c4146',
        }}
      >
        {label}
      </span>
    </div>
  );
};
