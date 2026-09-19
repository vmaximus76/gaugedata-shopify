/**
 * GaugeData order pixel.
 *
 * Reports a completed purchase the moment it happens, straight from the
 * shopper's own browser via Shopify's `checkout_completed` standard event --
 * no Admin API order access needed, so no `read_orders` scope and no
 * "Protected customer data" approval gate. Same bootstrap + ingest pipeline
 * the storefront tracker (gaugedata-tracker) already uses: resolve the
 * shop's write-only tracking token from /storefront/config, then POST
 * `ORDER_PLACED:<summary>` -- the daemon and dashboard don't care whether
 * an ORDER_PLACED event came from a pixel or a webhook, they just read it
 * off the same event stream.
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
