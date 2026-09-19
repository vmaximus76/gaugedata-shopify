import type { ReactNode } from 'react';
import { Card } from '@shopify/polaris';
import { SectionBar } from './SectionBar';

interface MetricCardProps {
  title: string;
  color: string;
  children: ReactNode;
}

// padding="0" on Card hands all spacing to SectionBar so the colored strip
// runs edge-to-edge with matching 8px corner radius (see SectionBar).
export const MetricCard = ({ title, color, children }: MetricCardProps) => (
  <Card padding="0">
    <SectionBar color={color}>{title}</SectionBar>
    <div style={{ padding: '20px 16px', display: 'flex', justifyContent: 'center' }}>{children}</div>
  </Card>
);
