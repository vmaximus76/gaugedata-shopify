import { useEffect, useState } from 'react';
import { Modal, BlockStack, Text } from '@shopify/polaris';
import { useNavigate } from 'react-router-dom';
import type { Alert } from '../hooks/useControl';
import { t } from '../i18n';

const DISMISS_KEY = 'gd-scout-alert-seen';

/**
 * A centered pop-up for whatever Live Scout has flagged -- shown once per
 * browser session so a merchant actually notices it, then dismissible.
 * A genuinely new finding (a higher alert id than the one last dismissed)
 * brings it back. Suppressed while onboarding is up.
 */
export function ScoutAlertModal({ alerts, hold }: { alerts: Alert[]; hold: boolean }) {
  const navigate = useNavigate();
  const [open, setOpen] = useState(false);

  const topId = alerts.length ? Math.max(...alerts.map((a) => a.id)) : 0;

  useEffect(() => {
    if (hold || topId === 0) return;
    let seen = 0;
    try {
      seen = Number(sessionStorage.getItem(DISMISS_KEY) ?? '0');
    } catch {
      /* private mode -- show it, don't persist */
    }
    if (topId > seen) setOpen(true);
  }, [hold, topId]);

  const dismiss = () => {
    setOpen(false);
    try {
      sessionStorage.setItem(DISMISS_KEY, String(topId));
    } catch {
      /* ignore */
    }
  };

  if (topId === 0) return null;

  const top = alerts.find((a) => a.id === topId) ?? alerts[0];
  const more = alerts.length - 1;

  return (
    <Modal
      open={open}
      onClose={dismiss}
      title={t('scoutAlertBar')}
      primaryAction={{
        content: t('seeWhatToDo'),
        onAction: () => {
          dismiss();
          navigate('/scout');
        },
      }}
      secondaryActions={[{ content: t('scoutAlertDismiss'), onAction: dismiss }]}
    >
      <Modal.Section>
        <BlockStack gap="200">
          <Text as="p" variant="headingSm">
            {top.title}
          </Text>
          <Text as="p" variant="bodyMd">
            {top.detail}
          </Text>
          {more > 0 && (
            <Text as="p" variant="bodySm" tone="subdued">
              {t('scoutAlertMore', { n: more })}
            </Text>
          )}
        </BlockStack>
      </Modal.Section>
    </Modal>
  );
}
