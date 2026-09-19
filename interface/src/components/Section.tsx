import { useState, type ReactNode } from 'react';
import { Collapsible } from '@shopify/polaris';
import { SectionBar } from './SectionBar';

const Triangle = ({ open }: { open: boolean }) => (
  <svg
    width="10"
    height="10"
    viewBox="0 0 12 12"
    aria-hidden="true"
    style={{
      transform: open ? 'rotate(0deg)' : 'rotate(-90deg)',
      transition: 'transform 0.15s ease',
      opacity: 0.85,
    }}
  >
    <path d="M2 4 L6 8 L10 4 Z" fill="#FFFFFF" />
  </svg>
);

/**
 * A titled card whose body collapses from the triangle on the right of its
 * heading bar. Open/closed state is remembered per `id` in the browser.
 */
export function Section({
  id,
  color,
  muted = false,
  title,
  children,
  defaultOpen = true,
  bodyPadding = '14px 16px',
}: {
  id: string;
  color?: string;
  muted?: boolean;
  title: ReactNode;
  children: ReactNode;
  defaultOpen?: boolean;
  bodyPadding?: string;
}) {
  const [open, setOpen] = useState<boolean>(() => {
    try {
      const v = localStorage.getItem(`gd-sec-${id}`);
      return v === null ? defaultOpen : v === '1';
    } catch {
      return defaultOpen;
    }
  });

  const toggle = () =>
    setOpen((o) => {
      const next = !o;
      try {
        localStorage.setItem(`gd-sec-${id}`, next ? '1' : '0');
      } catch {
        /* private mode */
      }
      return next;
    });

  return (
    <div
      style={{
        background: '#ffffff',
        borderRadius: '12px',
        boxShadow: '0 1px 0 rgba(0,0,0,0.05), 0 0 1px rgba(0,0,0,0.12)',
        overflow: 'hidden',
      }}
    >
      <SectionBar
        color={color}
        muted={muted}
        open={open}
        onToggle={toggle}
        controls={<Triangle open={open} />}
      >
        {title}
      </SectionBar>
      <Collapsible open={open} id={`sec-${id}`} transition={{ duration: '150ms', timingFunction: 'ease' }}>
        <div style={{ padding: bodyPadding }}>{children}</div>
      </Collapsible>
    </div>
  );
}
