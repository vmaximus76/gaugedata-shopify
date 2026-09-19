import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

// https://vite.dev/config/
export default defineConfig({
  plugins: [react()],
  server: {
    // Allows the dev server to be reached through a temporary cloudflared/ngrok
    // tunnel for testing the app embedded in Shopify Admin. The trycloudflare.com
    // hostname changes each time the tunnel restarts -- update this if it does.
    allowedHosts: ['.trycloudflare.com'],
    // Shopify's embedded-app iframe loader checks for an explicit
    // frame-ancestors CSP header confirming the app allows being framed by
    // Admin -- without it, loading the app inside admin.shopify.com can fail
    // even though nothing is actively blocking it. This is dev-only (Vite's
    // server.headers); the production hosting story still needs the same
    // header set at whatever actually serves this in prod.
    headers: {
      'Content-Security-Policy': "frame-ancestors https://admin.shopify.com https://*.myshopify.com;",
    },
  },
})
