import type { ReactNode } from 'react';

/**
 * The section heading bar: crosshair mark + ALL-CAPS title. Two modes —
 *
 *   `color` set → filled: white title on a brand-colour band. The three
 *                 gauge cards and every active <Section> use this; the
 *                 colour says what the box is about (see theme.ts).
 *   `muted`     → a solid gray band (same white-on-fill treatment), for
 *                 saved/archive sections — reads as a bar, just not a
 *                 meaning-colour.
 *
 * Corner radius matches Card (--p-border-radius-200) so the bar reads as
 * part of the card.
 */
// The crosshair mark from the GaugeData logo (matches gd_logo_fin.svg).
export const CrosshairMark = ({ size = 22.5, color = '#FFFFFF' }: { size?: number; color?: string }) => (
  <svg
    width={size}
    height={size}
    viewBox="0 0 76.25 73.78"
    aria-hidden="true"
    style={{ flexShrink: 0, marginRight: 8 }}
  >
    <path
      fill={color}
      d="M76.25,35.77h-33.66c-.2-.8-.53-1.57-1.15-2.2s-1.4-.96-2.2-1.16V0h-2.21s0,32.42,0,32.42c-.8.2-1.58.53-2.2,1.16s-.96,1.4-1.15,2.2H0s0,2.21,0,2.21h33.67c.2.81.53,1.58,1.16,2.21s1.4.96,2.2,1.16v32.42s2.21,0,2.21,0v-32.42c.8-.2,1.58-.53,2.2-1.16s.96-1.41,1.16-2.21h33.66s0-2.21,0-2.21Z"
    />
    <circle cx="38.13" cy="36.89" r="19.27" fill="none" stroke={color} strokeWidth="3.34" />
  </svg>
);

export const SECTION_BAR_RADIUS = '8px';

export const SectionBar = ({
  color,
  muted = false,
  open,
  onToggle,
  children,
  controls,
}: {
  color?: string;
  muted?: boolean;
  open?: boolean;
  /** When set, the whole bar is the click target for collapse/expand. */
  onToggle?: () => void;
  children: ReactNode;
  controls?: ReactNode;
}) => {
  const bg = muted ? '#6d7175' : (color ?? '#6d7175');
  const clickable = !!onToggle;
  return (
    <div
      role={clickable ? 'button' : undefined}
      tabIndex={clickable ? 0 : undefined}
      aria-expanded={clickable ? open : undefined}
      onClick={onToggle}
      onKeyDown={
        clickable
          ? (e) => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                onToggle!();
              }
            }
          : undefined
      }
      style={{
        background: bg,
        color: '#FFFFFF',
        fontWeight: 800,
        fontSize: '15px',
        letterSpacing: '0.01em',
        textTransform: 'uppercase',
        display: 'flex',
        alignItems: 'center',
        padding: '12px 16px',
        borderTopLeftRadius: SECTION_BAR_RADIUS,
        borderTopRightRadius: SECTION_BAR_RADIUS,
        gap: '8px',
        cursor: clickable ? 'pointer' : 'default',
        userSelect: 'none',
      }}
    >
      <span style={{ display: 'inline-flex', alignItems: 'center' }}>
        <CrosshairMark color="#FFFFFF" />
        {children}
      </span>
      <span style={{ marginLeft: 'auto', display: 'inline-flex', alignItems: 'center', gap: '4px' }}>
        {controls}
      </span>
    </div>
  );
};
