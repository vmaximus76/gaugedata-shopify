/**
 * GaugeData order + page-view pixel.
 *
 * Reports storefront activity straight from the shopper's own browser via
 * Shopify's standard web-pixel events:
 *   page_view           — every storefront page (see note below)
 *   checkout_completed  — a purchase, as ORDER_PLACED:<summary>
 *
 * No Admin API order access needed, so no `read_orders` scope and no
 * "Protected customer data" approval gate. Same bootstrap + ingest pipeline
 * the storefront tracker (gaugedata-tracker) already uses: resolve the
 * shop's write-only tracking token from /storefront/config, then POST —
 * the daemon and dashboard don't care whether an event came from the pixel
 * or the tracker, they just read it off the same event stream.
 *
 * Why the pixel reports page views when the tracker already does: the
 * tracker only runs if the store's published theme has the app embed
 * enabled with the right ingest endpoint, and stores where that setting
 * drifted (or embeds got stripped by an uninstall) report nothing at all.
 * The pixel is guaranteed to run on every page once activated. The daemon
 * deduplicates the pair (same shop + same path within a few seconds)
 * because the pixel sandbox has no access to the page's localStorage and
 * so can't share the tracker's visitor id.
 */
import { register } from "@shopify/web-pixels-extension";

const ENDPOINT = "https://api.gaugedata.app";
const MAX_NAMED_ITEMS = 3;

register(({ analytics, init }) => {
  const domain = init.data && init.data.shop && init.data.shop.myshopifyDomain;
  if (!domain) return;

  fetch(`${ENDPOINT}/storefront/config?shop=${encodeURIComponent(domain)}`)
    .then((r) => r.json())
    .then((config) => {
      const token = config.token;
      if (!token) return;

      // The pixel sandbox can't reach the page's window/location; Shopify
      // hands us the page URL through the event context instead.
      const pagePath = (event) => {
        try {
          const loc = (event.context && event.context.document && event.context.document.location) ||
            (init.context && init.context.document && init.context.document.location);
          const p = loc && loc.pathname;
          return p ? String(p).slice(0, 150) : "/";
        } catch (e) {
          return "/";
        }
      };

      analytics.subscribe("page_view", (event) => {
        fetch(ENDPOINT, {
          method: "POST",
          headers: { "Content-Type": "text/plain", "X-Gauge-Shop-Token": token },
          body: `PAGE_VIEW:${pagePath(event)}`,
          keepalive: true,
        }).catch(() => {});
      });

      analytics.subscribe("checkout_completed", (event) => {
        try {
          const checkout = event.data.checkout;
          const items = checkout.lineItems || [];
          const n = items.reduce((sum, li) => sum + (li.quantity || 1), 0);

          const names = items.slice(0, MAX_NAMED_ITEMS).map((li) => {
            const title = String(li.title || "item").replace(/[:|]/g, "").slice(0, 40);
            return li.quantity > 1 ? `${title} x${li.quantity}` : title;
          });
          const extra = items.length > MAX_NAMED_ITEMS ? ` +${items.length - MAX_NAMED_ITEMS} more` : "";

          const total = checkout.totalPrice ? `$${checkout.totalPrice.amount} ` : "";
          const summary = `${total}${n} ${n === 1 ? "item" : "items"} ${names.join(", ")}${extra}`.slice(0, 200);

          fetch(ENDPOINT, {
            method: "POST",
            headers: { "Content-Type": "text/plain", "X-Gauge-Shop-Token": token },
            body: `ORDER_PLACED:${summary}`,
            keepalive: true,
          }).catch(() => {});
        } catch (e) {
          /* never let a malformed event break checkout */
        }
      });
    })
    .catch(() => {});
});
