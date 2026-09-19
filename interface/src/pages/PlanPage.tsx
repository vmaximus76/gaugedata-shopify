import { Layout } from '@shopify/polaris';
import { PlanPicker } from '../components/PlanPicker';
import { Section } from '../components/Section';
import { SECTION_COLOR } from '../theme';
import { t } from '../i18n';

/** Pricing: the plans, billed through Shopify. */
export function PlanPage() {
  return (
    <Layout>
      <Layout.Section>
        <Section id="plan" color={SECTION_COLOR.money} title={t('navPlan')} bodyPadding="16px">
          <PlanPicker />
        </Section>
      </Layout.Section>
    </Layout>
  );
}
