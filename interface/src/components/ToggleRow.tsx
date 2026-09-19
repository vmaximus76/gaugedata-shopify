import { t } from '../i18n';

/**
 * One self-contained setting row: title + its explanation live together
 * inside a tinted card, with the on/off switch on the right. Turning it on
 * tints the whole card so state is obvious at a glance.
 */
export function ToggleRow({
  title,
  description,
  on,
  onLabel = t('toggleOn'),
  offLabel = t('toggleOff'),
  accent = '#1F9D55',
  disabled = false,
  loading = false,
  onToggle,
}: {
  title: string;
  description: string;
  on: boolean;
  onLabel?: string;
  offLabel?: string;
  accent?: string;
  disabled?: boolean;
  loading?: boolean;
  onToggle: () => void;
}) {
  const active = on && !disabled;
  return (
    <div
      style={{
        display: 'flex',
        alignItems: 'flex-start',
        gap: '14px',
        padding: '14px 16px',
        borderRadius: '12px',
        borderLeft: `4px solid ${active ? accent : '#d6d9e0'}`,
        background: active ? tint(accent) : '#f6f6f8',
        opacity: disabled ? 0.55 : 1,
        transition: 'background 0.15s ease',
      }}
    >
      <div style={{ minWidth: 0, flex: 1 }}>
        <div style={{ fontSize: '15px', fontWeight: 700, color: '#202223' }}>{title}</div>
        <div style={{ fontSize: '13px', fontWeight: 500, color: '#5c5f62', marginTop: '4px', lineHeight: 1.45 }}>
          {description}
        </div>
        <div
          style={{
            fontSize: '11px',
            fontWeight: 800,
            letterSpacing: '0.05em',
            textTransform: 'uppercase',
            color: active ? accent : '#8c9196',
            marginTop: '8px',
          }}
        >
          {active ? onLabel : offLabel}
        </div>
      </div>

      <button
        role="switch"
        aria-checked={on}
        aria-label={title}
        disabled={disabled || loading}
        onClick={onToggle}
        style={{
          all: 'unset',
          flex: '0 0 auto',
          width: '46px',
          height: '26px',
          borderRadius: '999px',
          background: active ? accent : '#c9ccd1',
          position: 'relative',
          cursor: disabled || loading ? 'default' : 'pointer',
          marginTop: '2px',
          transition: 'background 0.15s ease',
        }}
      >
        <span
          style={{
            position: 'absolute',
            top: '3px',
            left: active ? '23px' : '3px',
            width: '20px',
            height: '20px',
            borderRadius: '50%',
            background: '#fff',
            boxShadow: '0 1px 3px rgba(0,0,0,0.25)',
            transition: 'left 0.15s ease',
          }}
        />
      </button>
    </div>
  );
}

/** ~8% of the accent over white, for the active-card wash. */
function tint(hex: string): string {
  const n = parseInt(hex.slice(1), 16);
  const r = (n >> 16) & 255;
  const g = (n >> 8) & 255;
  const b = n & 255;
  const mix = (c: number) => Math.round(c + (255 - c) * 0.9);
  return `rgb(${mix(r)}, ${mix(g)}, ${mix(b)})`;
}
