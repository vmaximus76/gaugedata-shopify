import { useState, type ReactNode } from 'react';
import { Popover, BlockStack, Text, Button } from '@shopify/polaris';

interface SectionTipProps {
  tipId: string;
  message: string;
  children: ReactNode;
}

const storageKey = (tipId: string) => `gaugedata_tip_seen_${tipId}`;

// A single-appearance contextual popup: shows once per section the first
// time a merchant sees it, then stays dismissed for good. Deliberately not a
// sequenced, dimmed-backdrop guided tour -- each section explains itself
// independently and never comes back uninvited.
export const SectionTip = ({ tipId, message, children }: SectionTipProps) => {
  const [active, setActive] = useState(() => {
    if (typeof window === 'undefined') return false;
    return window.localStorage.getItem(storageKey(tipId)) !== 'true';
  });

  const dismiss = () => {
    window.localStorage.setItem(storageKey(tipId), 'true');
    setActive(false);
  };

  return (
    <Popover active={active} activator={<div>{children}</div>} onClose={dismiss} preferredAlignment="left">
      <div style={{ padding: '12px', maxWidth: '260px' }}>
        <BlockStack gap="300">
          <Text as="p" variant="bodySm">
            {message}
          </Text>
          <Button size="slim" onClick={dismiss}>
            Got it
          </Button>
        </BlockStack>
      </div>
    </Popover>
  );
};
