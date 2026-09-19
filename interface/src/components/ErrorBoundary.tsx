import { Component, type ErrorInfo, type ReactNode } from 'react';
import { Banner, Box, BlockStack, Text, Button } from '@shopify/polaris';

/**
 * Catches a render/lifecycle crash anywhere below it and shows a recover
 * card instead of a blank screen -- a blank screen reads as a broken app.
 */
export class ErrorBoundary extends Component<
  { children: ReactNode },
  { error: Error | null }
> {
  state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    // Nothing to report to yet -- at least leave a trail in the console.
    console.error('GaugeData UI error', error, info.componentStack);
  }

  render() {
    if (!this.state.error) return this.props.children;
    return (
      <Box padding="400">
        <Banner tone="critical" title="Something went wrong on this screen">
          <BlockStack gap="300">
            <Text as="p" variant="bodyMd">
              Reloading usually clears it. If it keeps happening, email
              support@gaugedata.app.
            </Text>
            <div>
              <Button onClick={() => window.location.reload()}>Reload</Button>
            </div>
          </BlockStack>
        </Banner>
      </Box>
    );
  }
}
