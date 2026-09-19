import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { AppProvider } from '@shopify/polaris'
import { BrowserRouter } from 'react-router-dom'
import '@shopify/polaris/build/esm/styles.css'
import './index.css'
import App from './App.tsx'
import { ErrorBoundary } from './components/ErrorBoundary'
import { detectLocale } from './i18n'

// Polaris ships its own translations for every component string (buttons,
// pagination, form errors, date pickers…). English is bundled; any other
// admin language is pulled in on demand so eight unused locale files don't
// ride along in the initial download.
import polarisEn from '@shopify/polaris/locales/en.json'

const LOADERS: Record<string, () => Promise<{ default: unknown }>> = {
  de: () => import('@shopify/polaris/locales/de.json'),
  es: () => import('@shopify/polaris/locales/es.json'),
  fr: () => import('@shopify/polaris/locales/fr.json'),
  it: () => import('@shopify/polaris/locales/it.json'),
  ja: () => import('@shopify/polaris/locales/ja.json'),
  nl: () => import('@shopify/polaris/locales/nl.json'),
  pt: () => import('@shopify/polaris/locales/pt-BR.json'),
  'pt-br': () => import('@shopify/polaris/locales/pt-BR.json'),
  'pt-pt': () => import('@shopify/polaris/locales/pt-PT.json'),
}

const tag = detectLocale().toLowerCase()
const base = tag.split('-')[0]
let polarisI18n: unknown = polarisEn
if (base !== 'en') {
  const load = LOADERS[tag] ?? LOADERS[base]
  if (load) {
    try {
      polarisI18n = (await load()).default
    } catch {
      /* fall back to English */
    }
  }
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <AppProvider i18n={polarisI18n as never}>
      <ErrorBoundary>
        {/* Matches the /embed prefix the daemon proxies this app through
            (see App.tsx's navMenu comment) -- every real merchant arrives
            via api.gaugedata.app/embed/..., never this domain's bare root. */}
        <BrowserRouter basename="/embed">
          <App />
        </BrowserRouter>
      </ErrorBoundary>
    </AppProvider>
  </StrictMode>,
)
