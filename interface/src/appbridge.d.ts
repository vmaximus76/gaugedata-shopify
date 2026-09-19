import type { DetailedHTMLProps, HTMLAttributes } from 'react';

// App Bridge / Polaris web components (loaded from the CDN scripts in
// index.html) register these custom elements. Declare them so TSX accepts
// them. React 19 moved the JSX namespace under the `react` module.
type CustomEl = DetailedHTMLProps<HTMLAttributes<HTMLElement>, HTMLElement>;

// s-app-nav / s-link: the current, documented nav components
// (https://shopify.dev/docs/api/app-home/latest/app-bridge-web-components/app-nav).
type NavLinkEl = CustomEl & { href?: string; rel?: string };

declare module 'react' {
  namespace JSX {
    interface IntrinsicElements {
      'ui-title-bar': CustomEl & { title?: string };
      's-app-nav': CustomEl;
      's-link': NavLinkEl;
    }
  }
}

// Also augment the legacy global JSX namespace for tooling that still reads it.
declare global {
  namespace JSX {
    interface IntrinsicElements {
      'ui-title-bar': CustomEl & { title?: string };
      's-app-nav': CustomEl;
      's-link': NavLinkEl;
    }
  }
}
