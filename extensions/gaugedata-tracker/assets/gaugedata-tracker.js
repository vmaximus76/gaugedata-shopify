/**
 * GaugeData storefront tracker.
 *
 * Emits plain-text telemetry events to the GaugeData daemon:
 *   PAGE_VIEW                    — once per page load (after window load)
 *   PERF:<ms>                    — real page-load time from Navigation Timing
 *   CART_ADD:<cart summary|id>   — successful add-to-cart, with the whole
 *                                  cart's contents when /cart.js resolves
 *                                  (falls back to the bare item id if not)
 *   CHECKOUT_START               — navigation into checkout
 *   CHECKOUT_ERROR               — failed checkout/cart request
 *
 * Bootstrap: fetches the shop's write-only tracking token from
 * /storefront/config?shop=<domain>, then POSTs events with the
 * X-Gauge-Shop-Token header. Silent-fail by design: tracking must never
 * break the storefront.
 */
(function () {
  'use strict';

  var script = document.currentScript;
  if (!script) return;
  if (script.getAttribute('data-gaugedata-enabled') === 'false') return;

  // Don't count the merchant's own working sessions:
  //  - Shopify.designMode is true inside the theme editor's live preview,
  //    which reloads every time they open it (a big source of phantom
  //    "page views" while setting the app up).
  //  - navigator.webdriver is automation — Lighthouse, the theme check
  //    crawler, headless test runs.
  try {
    if (window.Shopify && window.Shopify.designMode) return;
    if (navigator.webdriver) return;
    // Storefront password / bot-challenge pages aren't real shopper visits.
    if (/^\/(password|challenge)(\/|$)/.test(location.pathname)) return;
  } catch (e) {}

  var SHOP = script.getAttribute('data-gaugedata-shop');
  var ENDPOINT = (script.getAttribute('data-gaugedata-endpoint') || '').replace(/\/+$/, '');
  if (!SHOP || !ENDPOINT) return;

  // Merchant-configurable in the theme editor (block.settings on the app
  // embed) -- every storefront's own header, sticky nav, or existing
  // announcement bar is different, so the banner's position and color
  // aren't safe to hardcode one way for every theme.
  var BANNER_POSITION = script.getAttribute('data-gaugedata-banner-position') === 'bottom' ? 'bottom' : 'top';
  var BANNER_COLOR = script.getAttribute('data-gaugedata-banner-color') || '#1f9d55';

  var MAX_EVENTS_PER_PAGE = 60;
  // Daemon's ingest cap (see INGEST_MAX_LEN in telemetry.rs) -- a full cart
  // summary needs more room than a bare id ever did.
  var MAX_BODY = 220;
  var sent = 0;
  var token = null;

  // Captured before hookCart() replaces window.fetch, so the cart-add
  // enrichment fetch below (and every other native call) bypasses our own
  // interception instead of recursing through it.
  var nativeFetch = window.fetch;

  // Anonymous visitor id: random, stored locally, never personal -- it lets
  // the dashboard count PEOPLE instead of guessing from event gaps. Same
  // approach every analytics product uses.
  var vid = '';
  try {
    vid = localStorage.getItem('gd_vid');
    if (!vid) {
      vid = Math.random().toString(36).slice(2, 8);
      localStorage.setItem('gd_vid', vid);
    }
  } catch (e) {}

  function send(kind) {
    if (!token || sent >= MAX_EVENTS_PER_PAGE) return;
    sent++;
    try {
      fetch(ENDPOINT, {
        method: 'POST',
        mode: 'cors',
        headers: {
          'Content-Type': 'text/plain',
          'X-Gauge-Shop-Token': token,
          // Bypass ngrok's free-tier browser interstitial, which would
          // otherwise replace our responses with an HTML warning page.
          'ngrok-skip-browser-warning': 'true',
        },
        body: (vid ? vid + '|' : '') + String(kind).slice(0, MAX_BODY - (vid ? vid.length + 1 : 0)),
        keepalive: true,
      }).catch(function () {});
    } catch (e) {
      /* never surface tracking failures to shoppers */
    }
  }

  // --- bootstrap: resolve the tracking token -------------------------------
  fetch(ENDPOINT + '/storefront/config?shop=' + encodeURIComponent(SHOP), {
    headers: { 'ngrok-skip-browser-warning': 'true' },
  })
    .then(function (res) {
      if (!res.ok) throw new Error('config unavailable');
      return res.json();
    })
    .then(function (config) {
      token = config.token;
      if (!token) return;

      // A scoped offer (one product/category) only shows on that page --
      // announcing "10% off this snowboard" on the homepage would be
      // confusing at best. A storewide offer (no targetPath) shows
      // everywhere, same as before.
      if (
        config.offer &&
        config.offer.headline &&
        (!config.offer.targetPath || location.pathname === config.offer.targetPath)
      ) {
        showOfferBanner(config.offer);
      }

      // Keep the banner in step with the merchant: show it within seconds of
      // a special starting, and drop it when one stops, on pages already open.
      setInterval(function () {
        fetch(ENDPOINT + '/storefront/config?shop=' + encodeURIComponent(SHOP), {
          headers: { 'ngrok-skip-browser-warning': 'true' },
        })
          .then(function (r) { return r.ok ? r.json() : null; })
          .then(function (c) {
            if (!c) return;
            var o = c.offer;
            if (current && (!offerApplies(o) || o.expiresAt !== current.expiresAt)) current.teardown();
            if (!current && offerApplies(o)) showOfferBanner(o);
          })
          .catch(function () {});
      }, 10000);

      // --- page view (after load so speed metrics elsewhere are settled) ---
      // Path gives the dashboard feed real detail ("/products/the-complete-snowboard");
      // truncated server-side to the 40-byte payload contract.
      var path = location.pathname.slice(1, 22);
      // Traffic source: two-letter tag appended to the payload
      // ("PAGE_VIEW:products/x|se"). se=search so=social li=link di=direct.
      var src = 'di';
      if (document.referrer) {
        try {
          var ref = new URL(document.referrer);
          if (ref.host !== location.host) {
            src = /google|bing|yahoo|duckduckgo|ecosia|qwant/.test(ref.host) ? 'se'
              : /facebook|instagram|tiktok|pinterest|twitter|x\.com|linkedin|youtube|reddit/.test(ref.host) ? 'so'
              : 'li';
          }
        } catch (e) {}
      }
      path = path + '|' + src;

      // Real page speed: total time to the load event, straight from the
      // browser's Navigation Timing. One sample per page load; the dashboard
      // shows the median of real shopper visits, not a synthetic probe.
      function sendPageSpeed() {
        try {
          var nav = performance.getEntriesByType('navigation')[0];
          var loadMs = nav ? Math.round(nav.loadEventEnd - (nav.activationStart || 0)) : 0;
          if (loadMs > 0 && loadMs < 120000) send('PERF:' + loadMs);
        } catch (e) {}
      }

      if (document.readyState === 'complete') {
        send('PAGE_VIEW:' + path);
        sendPageSpeed();
      } else {
        window.addEventListener(
          'load',
          function () {
            send('PAGE_VIEW:' + path);
            // loadEventEnd isn't final until just after the load event.
            setTimeout(sendPageSpeed, 0);
          },
          { once: true },
        );
      }

      // Search and collection pages carry their own signals.
      if (location.pathname.indexOf('/search') === 0) {
        var q = new URLSearchParams(location.search).get('q');
        if (q) send('SEARCH:' + q.slice(0, 24));
      } else if (location.pathname.indexOf('/collections/') === 0) {
        send('COLLECT:' + location.pathname.split('/')[2]);
      }

      hookCart();
      hookCheckout();
    })
    .catch(function () { /* app not installed or daemon down: inert */ });

  // --- "Send a special": a merchant-authored offer banner --------------------
  // The merchant's counterpart to the tracker below: this is the one thing
  // GaugeData *writes* to the storefront rather than reads from it. Server
  // already filters out an expired offer, but the client re-checks too --
  // a shopper who loaded the page just as it expired shouldn't see it.
  // "Xh Ym" once there's more than an hour left, "M:SS" ticking seconds
  // once it's down to the last hour -- the last stretch is where a
  // countdown actually creates urgency, so that's where it's worth the
  // per-second precision.
  function formatCountdown(ms) {
    if (ms <= 0) return '0:00';
    var totalSec = Math.floor(ms / 1000);
    var h = Math.floor(totalSec / 3600);
    var m = Math.floor((totalSec % 3600) / 60);
    var s = totalSec % 60;
    if (h > 0) return h + 'h ' + (m < 10 ? '0' : '') + m + 'm';
    return m + ':' + (s < 10 ? '0' : '') + s;
  }

  var current = null;

  function offerApplies(o) {
    return !!(o && o.headline && (!o.targetPath || location.pathname === o.targetPath));
  }

  function fallbackCopy(t) {
    try {
      var ta = document.createElement('textarea');
      ta.value = t;
      ta.style.cssText = 'position:fixed;opacity:0';
      document.body.appendChild(ta);
      ta.select();
      document.execCommand('copy');
      ta.remove();
    } catch (e) {}
  }

  function showOfferBanner(offer) {
    try {
      if (offer.expiresAt && Date.now() > offer.expiresAt) return;
      var dismissKey = 'gd_offer_dismissed_' + offer.expiresAt;
      if (sessionStorage.getItem(dismissKey)) return;

      var atTop = BANNER_POSITION !== 'bottom';
      var bar = document.createElement('div');
      bar.setAttribute(
        'style',
        'position:fixed;' + (atTop ? 'top:0;' : 'bottom:0;') + 'left:0;right:0;z-index:2147483647;' +
          'background:' + BANNER_COLOR + ';color:#fff;' +
          'font:600 14px/1.4 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;' +
          'padding:10px 44px 10px 16px;text-align:center;box-shadow:0 2px 8px rgba(0,0,0,.15)'
      );

      var main = document.createElement('span');
      var text = String(offer.headline).slice(0, 140);
      var disc = offer.discount ? String(offer.discount).slice(0, 90) : '';
      // "Use code X for 15% off": show the code as a boxed, click-to-copy chip.
      var cm = /^Use code ([A-Za-z0-9]+)( .*)?$/.exec(disc);
      if (cm) {
        main.appendChild(document.createTextNode(text + ' \u2014 Use code '));
        var chip = document.createElement('button');
        chip.type = 'button';
        chip.setAttribute('aria-label', 'Copy code ' + cm[1]);
        chip.setAttribute(
          'style',
          'display:inline-flex;align-items:center;gap:6px;margin:0 2px;padding:2px 10px;cursor:pointer;' +
            'background:#fff;color:#111;border:2px dashed rgba(0,0,0,.45);border-radius:6px;' +
            'font:800 16px/1.3 ui-monospace,Menlo,Consolas,monospace;letter-spacing:.06em'
        );
        var codeEl = document.createElement('span');
        codeEl.textContent = cm[1];
        var hint = document.createElement('span');
        hint.textContent = 'COPY';
        hint.setAttribute('style', 'font:700 10px/1 -apple-system,sans-serif;letter-spacing:.08em;opacity:.65');
        chip.appendChild(codeEl);
        chip.appendChild(hint);
        chip.onclick = function () {
          var done = function () {
            hint.textContent = 'COPIED \u2713';
            setTimeout(function () { hint.textContent = 'COPY'; }, 1800);
          };
          try {
            navigator.clipboard.writeText(cm[1]).then(done, function () { fallbackCopy(cm[1]); done(); });
          } catch (e) {
            fallbackCopy(cm[1]);
            done();
          }
        };
        main.appendChild(chip);
        main.appendChild(document.createTextNode(cm[2] || ''));
      } else {
        if (disc) text += ' \u2014 ' + disc;
        main.textContent = text;
      }
      bar.appendChild(main);

      // A ticking countdown, pure client-side from the expiry the merchant
      // chose -- the live part of the banner. (An earlier version also
      // polled a live shopper count into this line; pulled per feedback --
      // the banner reads cleaner as just the offer and the clock.)
      var meta = document.createElement('span');
      meta.setAttribute('style', 'margin-left:8px;opacity:.85;font-weight:700');
      bar.appendChild(meta);

      var timers = [];

      function teardown() {
        for (var i = 0; i < timers.length; i++) clearInterval(timers[i]);
        current = null;
        bar.remove();
        document.body.style[atTop ? 'marginTop' : 'marginBottom'] = '';
      }

      function updateMeta() {
        if (!offer.expiresAt) {
          meta.textContent = '';
          return;
        }
        var left = offer.expiresAt - Date.now();
        if (left <= 0) {
          teardown();
          return;
        }
        meta.textContent = '· ends in ' + formatCountdown(left);
      }

      var close = document.createElement('button');
      close.setAttribute('aria-label', 'Dismiss');
      close.textContent = '×';
      close.setAttribute(
        'style',
        'position:absolute;right:10px;top:50%;transform:translateY(-50%);' +
          'background:none;border:none;color:#fff;font-size:20px;line-height:1;cursor:pointer;padding:4px 8px'
      );
      close.onclick = function () {
        try {
          sessionStorage.setItem(dismissKey, '1');
        } catch (e) {}
        teardown();
      };
      bar.appendChild(close);

      // Reserves space for the bar rather than overlapping page content --
      // the one part of this that can't be made universally safe: a theme
      // with its own fixed header or sticky footer may still overlap.
      // That's what the position setting in the theme editor is for --
      // pick whichever side this theme doesn't already occupy.
      document.body.insertBefore(bar, atTop ? document.body.firstChild : null);
      document.body.style[atTop ? 'marginTop' : 'marginBottom'] = (bar.offsetHeight || 40) + 'px';

      updateMeta();
      timers.push(setInterval(updateMeta, 1000));
      current = { expiresAt: offer.expiresAt, teardown: teardown };
    } catch (e) {
      /* never break the storefront over a banner */
    }
  }

  // --- add-to-cart: intercept fetch + classic form posts --------------------
  // Just the id of the item that was added -- used as the fallback if the
  // richer /cart.js lookup below fails for any reason.
  function cartAddId(url, formData) {
    try {
      if (formData && typeof formData.get === 'function') {
        var id = formData.get('id') || formData.get('variant_id');
        if (id) return String(id);
      }
      var match = url.match(/[?&](?:id|variant_id)=(\d+)/);
      if (match) return match[1];
    } catch (e) {}
    return '';
  }

  // The whole cart, not just the item that was just added -- "detailed"
  // means the merchant sees what's actually in there, not one isolated
  // add event. `:` and `|` are stripped from titles since those are the
  // wire format's own separators.
  function cartSummary(cart) {
    try {
      var items = (cart && cart.items) || [];
      if (!items.length) return '';
      var names = [];
      for (var i = 0; i < items.length && i < 3; i++) {
        var title = String(items[i].product_title || items[i].title || 'item')
          .replace(/[:|]/g, '')
          .slice(0, 40);
        names.push(items[i].quantity > 1 ? title + ' x' + items[i].quantity : title);
      }
      var extra = items.length > 3 ? ' +' + (items.length - 3) + ' more' : '';
      var n = cart.item_count || items.length;
      var total = typeof cart.total_price === 'number' ? '$' + (cart.total_price / 100).toFixed(2) + ' ' : '';
      return (total + n + (n === 1 ? ' item ' : ' items ') + names.join(', ') + extra).slice(0, 180);
    } catch (e) {
      return '';
    }
  }

  function sendCartAdd(rawId) {
    try {
      nativeFetch('/cart.js', { headers: { 'ngrok-skip-browser-warning': 'true' } })
        .then(function (r) { return r.json(); })
        .then(function (cart) {
          send('CART_ADD:' + (cartSummary(cart) || rawId));
        })
        .catch(function () {
          send('CART_ADD:' + rawId);
        });
    } catch (e) {
      send('CART_ADD:' + rawId);
    }
  }

  // A failed cart/checkout request is only useful to the merchant if it
  // says where it happened and why. Shopify's cart API answers a refused
  // add with JSON like {"status":422,"description":"..."}; that reason is
  // the one thing that tells them what to fix (sold out, subscription-only
  // product, quantity limit...). Wire format, after "CHECKOUT_ERROR:":
  //   <step>~<http status>~<page path>~<Shopify's reason>
  // No "|" anywhere: the daemon reads a trailing "|xx" as a traffic source.
  function clean(s, max) {
    return String(s == null ? '' : s).replace(/[|~\r\n]+/g, ' ').trim().slice(0, max);
  }

  function sendProblem(step, res) {
    var status = res ? res.status : 0;
    var path = clean(location.pathname, 80);
    function emit(reason) {
      send('CHECKOUT_ERROR:' + step + '~' + status + '~' + path + '~' + clean(reason, 110));
    }
    if (!res) return emit('');
    try {
      res
        .clone()
        .json()
        .then(function (body) {
          emit((body && (body.description || body.message || body.errors)) || '');
        })
        .catch(function () {
          emit('');
        });
    } catch (e) {
      emit('');
    }
  }

  function hookCart() {
    if (typeof nativeFetch === 'function') {
      window.fetch = function (input, init) {
        var url = typeof input === 'string' ? input : (input && input.url) || '';
        var isCartAdd = /\/cart\/add/.test(url);
        var isCheckout = /\/checkout/.test(url);
        return nativeFetch.apply(this, arguments).then(
          function (res) {
            if (isCartAdd) {
              if (res.ok) sendCartAdd(cartAddId(url, init && init.body));
              else sendProblem('cart', res);
            }
            if (isCheckout && !res.ok) sendProblem('checkout', res);
            return res;
          },
          function (err) {
            // Network failure: the visitor's request never reached Shopify.
            if (isCartAdd) sendProblem('cart', null);
            else if (isCheckout) sendProblem('checkout', null);
            throw err;
          }
        );
      };
    }

    // Classic (non-fetch) theme form posts to /cart/add navigate the page;
    // capture the submit before navigation so the beacon gets out.
    document.addEventListener(
      'submit',
      function (event) {
        var action = (event.target && event.target.getAttribute('action')) || '';
        if (/\/cart\/add/.test(action)) sendCartAdd(cartAddId(action, null));
      },
      true
    );
  }

  // --- checkout start: first navigation toward /checkout -------------------
  function hookCheckout() {
    var reported = false;
    function onCheckoutNav() {
      if (reported) return;
      reported = true;
      send('CHECKOUT_START');
    }

    document.addEventListener(
      'click',
      function (event) {
        var target = event.target;
        while (target && target !== document.body) {
          if (target.tagName === 'A') {
            var href = target.getAttribute('href') || '';
            if (/\/checkout/.test(href)) onCheckoutNav();
            break;
          }
          target = target.parentElement;
        }
      },
      true
    );

    document.addEventListener(
      'submit',
      function (event) {
        var action = (event.target && event.target.getAttribute('action')) || '';
        if (/\/checkout/.test(action)) onCheckoutNav();
      },
      true
    );

    // Already on a checkout-inclusive URL (additional checkout buttons).
    if (/\/checkout/.test(location.pathname)) onCheckoutNav();
  }
})();
