import { Text } from '@shopify/polaris';
import { auditLine } from '../lib/audit';
import type { AuditEntry } from '../hooks/useControl';
import { t } from '../i18n';
import { when } from '../lib/time';

/** The "Recent actions" list: everything you and Scout did, newest first. */
export function ActionLog({ entries }: { entries: AuditEntry[] }) {
  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '6px' }}>
      {entries.length === 0 && (
        <Text as="p" variant="bodySm" tone="subdued">
          {t('nothingYet')}
        </Text>
      )}
      {entries.map((e) => (
        <div
          key={e.id}
          style={{
            display: 'flex',
            gap: '9px',
            alignItems: 'center',
            background: '#f7f7f9',
            borderRadius: '7px',
            padding: '4px 12px',
          }}
        >
          <span
            style={{
              fontSize: '10px',
              fontWeight: 800,
              letterSpacing: '0.05em',
              textTransform: 'uppercase',
              color: '#8c9196',
              minWidth: '52px',
              flex: '0 0 auto',
            }}
          >
            {e.actor === 'merchant' ? t('actorYou') : t('actorScout')}
          </span>
          <span
            style={{
              fontSize: '12px',
              fontWeight: 600,
              color: '#43474d',
              overflow: 'hidden',
              textOverflow: 'ellipsis',
              whiteSpace: 'nowrap',
              flex: '1 1 auto',
              minWidth: 0,
            }}
          >
            {auditLine(e)}
          </span>
          <span style={{ marginLeft: 'auto', fontSize: '11.5px', color: '#9ca0a5', fontWeight: 600, flex: '0 0 auto' }}>
            {when(e.createdAt)}
          </span>
        </div>
      ))}
    </div>
  );
}
