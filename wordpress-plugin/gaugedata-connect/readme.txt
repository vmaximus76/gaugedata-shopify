=== GaugeData Connect ===
Contributors: gaugedata
Tags: woocommerce, analytics, discounts, ecommerce
Requires at least: 5.8
Tested up to: 6.7
Requires PHP: 7.2
Stable tag: 1.0.0
License: GPLv2 or later
License URI: https://www.gnu.org/licenses/gpl-2.0.html

Connect your WooCommerce store to GaugeData in one click — measurement and discounts, nothing to paste.

== Description ==

GaugeData shows you who is on your store right now, what they are doing, and
lets you put a real discount in front of them while they are still there.

This plugin is the whole connection:

* It puts GaugeData's measurement line on every page of your storefront
  itself — no editing your theme, no pasting snippets.
* It creates a WooCommerce REST key for GaugeData the same way the key
  screen in WooCommerce would, and hands it over securely, so GaugeData can
  create the discounts you approve from its console.

**What data is collected:** the measurement line records anonymous shopper
behaviour on your storefront (page views, cart and checkout events) against
a random per-browser identifier. It does not collect names, emails, phone
numbers, addresses, order contents, or IP addresses, and the identifier is
not linked to anything that could contact a shopper. Full details:
https://gaugedata.app/privacy.html

**How to connect:** install this plugin, then in your GaugeData console open
your store's Settings and copy the connect link shown there. Paste it into
Settings → GaugeData here, press Connect, done. The link contains a
one-time code and expires, so a copy-pasted link from someone else's screen
is worth nothing.

Disconnecting — here or by removing your store in the GaugeData console —
deletes the REST key from your store and stops the measurement line.

== Installation ==

1. Upload the plugin ZIP via Plugins → Add New → Upload Plugin, and activate.
2. In your GaugeData console, open your store's Settings and copy the
   connect link.
3. In WordPress, open Settings → GaugeData, paste the link, press Connect.

== Changelog ==

= 1.0.0 =
* First release: one-paste connection, automatic measurement line, key
  created and deleted from inside WordPress.
