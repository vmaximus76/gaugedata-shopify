import type { ReactNode } from 'react';

/**
 * The unit of data display: a number in a square. Big bold value, small
 * caps label, colored accent bar on top. Never show a number as bare text —
 * wrap it in one of these.
 */
export function StatTile({
  value,
  label,
  sub,
  color = '#4f6bb3',
  size = 'md',
}: {
  value: ReactNode;
  label: string;
  sub?: string;
  color?: string;
  size?: 'sm' | 'md' | 'lg';
}) {
  const valueSize = size === 'lg' ? '30px' : size === 'sm' ? '20px' : '24px';
  const pad = size === 'lg' ? '14px 18px' : size === 'sm' ? '8px 12px' : '11px 16px';
  return (
    <div
      style={{
        background: '#f6f6f8',
        borderRadius: '10px',
        padding: pad,
        borderTop: `4px solid ${color}`,
        minWidth: size === 'lg' ? '130px' : '96px',
        textAlign: 'center',
        flex: '0 0 auto',
      }}
    >
      <div style={{ fontSize: valueSize, fontWeight: 800, color, lineHeight: 1.15 }}>{value}</div>
      <div
        style={{
          fontSize: '10.5px',
          fontWeight: 700,
          letterSpacing: '0.06em',
          textTransform: 'uppercase',
          color: '#5c5f62',
          marginTop: '3px',
        }}
      >
        {label}
      </div>
      {sub && (
        <div style={{ fontSize: '11.5px', fontWeight: 600, color: '#8c9196', marginTop: '2px' }}>
          {sub}
        </div>
      )}
    </div>
  );
}
