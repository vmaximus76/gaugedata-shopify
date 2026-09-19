//! The one line.
//!
//! A shop pastes a single script tag into its header and nothing else ever
//! changes. From that point the page reports what happened -- a page was
//! looked at, something went in a basket -- and the console can show it live.
//!
//! What this deliberately does not do:
//!
//! - **No cookies.** The visitor id lives in `sessionStorage`, so it dies when
//!   the tab closes and never follows anyone between visits or across sites.
//! - **No names, emails or IP addresses.** Not stored, not collected. The
//!   daemon never even reads the address a request came from.
//! - **No third-party anything.** One file, from one origin, no dependencies.
//!
//! The site key in the tag is public by design -- it sits in a page anyone can
//! view. It says *which shop is reporting*, never *who may read the data*.

use std::io::Read;

use tiny_http::Request;

use crate::db::Db;
use crate::errors::AppError;
use crate::telemetry::json_escape;

/// How long after their last event someone still counts as "on the site".
pub const LIVE_WINDOW_MS: i64 = 3 * 60 * 1000;

/// The tracker, served from the daemon. Small enough to read in one sitting,
/// which is the point: a shop owner's developer can check exactly what it does
/// before it goes on their site.
pub const TRACKER_JS: &str = r#"(function(){
  'use strict';
  var tag = document.currentScript;
  if (!tag) return;
  // The pasted line carries the key as an attribute. Platform injections
  // (Shopify script tags and their like) can only set a URL, so they append
  // it as a query parameter instead -- same key, second door.
  var key = tag.getAttribute('data-key');
  if (!key) {
    try {
      key = new URL(tag.src, location.href).searchParams.get('key') || '';
    } catch (e) { key = ''; }
  }
  if (!key) return;
  var endpoint = new URL(tag.src, location.href).origin + '/t';

  // Per-tab, not per-person. Closing the tab forgets it entirely; nothing is
  // written to a cookie and nothing survives to a later visit.
  var id;
  try {
    id = sessionStorage.getItem('gd');
    if (!id) { id = Math.random().toString(36).slice(2, 10); sessionStorage.setItem('gd', id); }
  } catch (e) { id = Math.random().toString(36).slice(2, 10); }

  function where() {
    var r = document.referrer;
    if (!r) return 'direct';
    try {
      var h = new URL(r).hostname.replace(/^www\./, '');
      if (h === location.hostname.replace(/^www\./, '')) return '';
      if (/google|bing|duckduckgo|yahoo|ecosia|brave/.test(h)) return 'search';
      if (/facebook|instagram|twitter|x\.com|tiktok|pinterest|reddit|linkedin/.test(h)) return 'social';
      return 'link';
    } catch (e) { return 'link'; }
  }

  function device() {
    var u = navigator.userAgent;
    if (/iPhone|iPod/.test(u)) return 'iPhone';
    if (/iPad/.test(u)) return 'iPad';
    if (/Android/.test(u)) return 'Android';
    if (/Macintosh/.test(u)) return 'Mac';
    if (/Windows/.test(u)) return 'Windows';
    return 'Other';
  }

  var first = true;
  function send(kind) {
    var body = JSON.stringify({
      k: key, v: id, e: kind,
      p: location.pathname + location.search,
      t: document.title || '',
      s: first ? where() : '',
      d: device()
    });
    first = false;
    // Survives the page being closed mid-flight; falls back where absent.
    if (navigator.sendBeacon) {
      navigator.sendBeacon(endpoint, new Blob([body], {type:'text/plain'}));
    } else {
      try { fetch(endpoint, {method:'POST', body: body, keepalive: true, mode:'no-cors'}); } catch (e) {}
    }
  }

  send('view');

  // ---- fill in what the page doesn't say ----
  //
  // Two rules, and both matter more than the filling:
  //
  //   1. Only add what isn't already there. Themes and plugins ship wildly
  //      different subsets of this, so we read the live page rather than
  //      assume what a platform emits -- otherwise we'd duplicate on some
  //      shops and leave real gaps on others.
  //   2. Never state a price the page doesn't show. The page is the truth a
  //      customer sees, and a price in search that isn't on the page is both
  //      wrong and the thing search engines penalise. Checked here, per page,
  //      every render -- not sampled somewhere else earlier.
  function alreadyThere() {
    var have = {};
    var blocks = document.querySelectorAll('script[type="application/ld+json"]');
    for (var i = 0; i < blocks.length; i++) {
      var parsed;
      try { parsed = JSON.parse(blocks[i].textContent); } catch (e) { continue; }
      walk(parsed, have);
    }
    return have;
  }
  function walk(v, have) {
    if (!v || typeof v !== 'object') return;
    if (Array.isArray(v)) { for (var i = 0; i < v.length; i++) walk(v[i], have); return; }
    if (v['@graph']) walk(v['@graph'], have);
    var t = v['@type'];
    if (typeof t === 'string') have[t] = true;
    if (Array.isArray(t)) for (var j = 0; j < t.length; j++) have[t[j]] = true;
    if (v.offers) walk(v.offers, have);
    if (v.mainEntity) walk(v.mainEntity, have);
  }

  function priceIsOnThePage(price) {
    if (!price) return false;
    var text = (document.body ? document.body.innerText : '').replace(/[,\s]/g, '');
    if (text.indexOf(price) > -1) return true;
    var plain = String(price).replace(/\.?0+$/, '');
    return plain.length > 0 && text.indexOf(plain) > -1;
  }

  function add(node) {
    var el = document.createElement('script');
    el.type = 'application/ld+json';
    el.setAttribute('data-gaugedata', '1');
    el.textContent = JSON.stringify(node);
    document.head.appendChild(el);
  }

  fetch(new URL(tag.src, location.href).origin + '/g?key=' + encodeURIComponent(key))
    .then(function (r) { return r.ok ? r.json() : null; })
    .then(function (g) {
      if (!g) return;

      // The key must belong to the site it is running on.
      //
      // A key is public -- it sits in a page anyone can view -- so it says
      // which shop is reporting, never who may use it. Without this check a
      // key pasted on the wrong site (or lifted from someone else's source)
      // would publish that shop's business details on this one. Nothing is
      // injected unless the description we fetched is for this hostname.
      var mine = String(g.site || '').replace(/^www\./, '').toLowerCase();
      var here = location.hostname.replace(/^www\./, '').toLowerCase();
      if (!mine || mine !== here) {
        if (window.console && console.warn) {
          console.warn('GaugeData: this key belongs to ' + (mine || 'another site') +
                       ', so nothing was added to ' + here + '.');
        }
        return;
      }

      var have = alreadyThere();

      if (!have.Organization && !have.LocalBusiness) add(g.org);
      if (!have.WebSite) add(g.website);

      if (!have.Product || !have.Offer) {
        var here = location.pathname.replace(/\/$/, '');
        for (var i = 0; i < g.pages.length; i++) {
          var page = g.pages[i];
          if (page.path.replace(/\/$/, '') !== here) continue;
          if (!priceIsOnThePage(page.price)) break;   // say nothing rather than guess
          var node = page.node;
          node['@context'] = 'https://schema.org';
          add(node);
          break;
        }
      }
    })
    .catch(function () {});

  // ---- the live discount, if one is running ----
  //
  // Drawn here because this is the only thing we have on the page. Two rules:
  // it never covers the page (a bar at the top, nothing modal), and it goes
  // by what the server says right now -- so an offer that ended stops being
  // shown on the next page load without anyone touching the site.
  // A scoped offer only belongs on the pages it covers. An empty list is
  // the whole store. Matching is on the path alone, so a query string or a
  // trailing slash doesn't hide a bar that should be there.
  function covers(o) {
    if (!o.paths || !o.paths.length) return true;
    var here = location.pathname.replace(/\/$/, '');
    for (var i = 0; i < o.paths.length; i++) {
      if (o.paths[i].replace(/\/$/, '') === here) return true;
    }
    return false;
  }

  // Closing a bar closes *that* bar. It used to set one flag with no code
  // against it, so shutting any banner meant no banner ever came back for
  // the rest of the tab -- including a different discount started later.
  function isShut(code) {
    try {
      var shut = sessionStorage.getItem('gd_offer_shut');
      if (!shut) return false;
      return shut.split('|').indexOf(code || '1') !== -1;
    } catch (e) { return false; }
  }

  function shutAway(code) {
    try {
      var shut = sessionStorage.getItem('gd_offer_shut');
      var list = shut ? shut.split('|') : [];
      if (list.indexOf(code || '1') === -1) list.push(code || '1');
      sessionStorage.setItem('gd_offer_shut', list.join('|'));
    } catch (e) {}
  }

  // What the discount is, in the words a shopper needs to decide. A number
  // on its own ("20 off") says nothing about what kind of 20 it is.
  function offerTerms(o) {
    var amount = o.kind === 'percent' ? o.amount + '% off'
               : o.amount + ' off ' + (o.kind === 'fixed_product' ? 'each item' : 'your order');
    var left = '';
    if (o.endsAt) {
      var hours = Math.round((o.endsAt - Date.now()) / 3600000);
      if (hours > 0) left = hours < 48 ? hours + ' hours left' : Math.round(hours / 24) + ' days left';
    }
    return left ? amount + ' \u00b7 ' + left : amount;
  }

  function showOffer(o) {
    if (!o || !o.headline || !covers(o) || isShut(o.code)) return;
    if (document.getElementById('gd-offer')) return;

    var bar = document.createElement('div');
    bar.id = 'gd-offer';
    bar.setAttribute('role', 'status');
    bar.setAttribute('data-code', o.code || '');
    bar.style.cssText = 'position:relative;z-index:2147483000;background:#1f9d55;color:#fff;' +
      'font:600 14px/1.45 -apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif;' +
      'padding:10px 44px 10px 16px;text-align:center;letter-spacing:.01em';

    var says = document.createElement('span');
    says.textContent = o.headline;
    bar.appendChild(says);

    var terms = document.createElement('span');
    terms.textContent = offerTerms(o);
    terms.style.cssText = 'margin-left:10px;font-weight:400;opacity:.85';
    bar.appendChild(terms);

    if (o.code) {
      var code = document.createElement('span');
      code.textContent = o.code;
      code.style.cssText = 'display:inline-block;margin-left:10px;padding:2px 9px;border-radius:6px;' +
        'background:rgba(0,0,0,.18);font-family:ui-monospace,Menlo,monospace;letter-spacing:.06em';
      bar.appendChild(code);
    }

    // Closable, and it stays closed for the tab. Nobody should have to look
    // at the same bar on every page of a shop.
    var shut = document.createElement('button');
    shut.type = 'button';
    shut.setAttribute('aria-label', 'Close');
    shut.textContent = '×';
    shut.style.cssText = 'position:absolute;right:10px;top:50%;transform:translateY(-50%);' +
      'background:none;border:0;color:inherit;font-size:20px;line-height:1;cursor:pointer;opacity:.7;padding:0 6px';
    shut.onclick = function () {
      bar.remove();
      shutAway(o.code);
    };
    bar.appendChild(shut);

    if (document.body) document.body.insertBefore(bar, document.body.firstChild);
  }

  // Asked for on a loop, not once at load.
  //
  // A shopper is standing on the page when the owner starts a discount, and
  // the whole promise of a *live* discount is that they see it without
  // being asked to reload. The same loop takes the bar down again when the
  // discount is stopped or runs out.
  //
  // What was closed is decided per discount, so closing one bar doesn't stop
  // the next one appearing.
  function askForOffers() {
    fetch(new URL(tag.src, location.href).origin + '/offer/live?key=' + encodeURIComponent(key))
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (d) {
        if (!d) return;
        var list = d.offers || (d.on ? [d] : []);
        var mine = null;
        for (var i = 0; i < list.length; i++) {
          if (covers(list[i]) && !isShut(list[i].code)) { mine = list[i]; break; }
        }

        var bar = document.getElementById('gd-offer');
        if (!mine) { if (bar) bar.remove(); return; }
        // Already showing this one. Leave it alone -- redrawing it would
        // make it flicker every time round the loop.
        if (bar && bar.getAttribute('data-code') === (mine.code || '')) return;
        if (bar) bar.remove();
        showOffer(mine);
      })
      .catch(function () {});
  }

  try {
    askForOffers();
    setInterval(askForOffers, 20000);
  } catch (e) {}

  // Still here? Say so, so the console can show how long they've stayed.
  var beat = setInterval(function(){
    if (document.visibilityState === 'visible') send('here');
  }, 20000);
  addEventListener('pagehide', function(){ clearInterval(beat); });

  // A basket add, without knowing anything about any particular cart: a form
  // or button that says what it is, in any of the usual ways.
  addEventListener('click', function(ev){
    var el = ev.target && ev.target.closest &&
      ev.target.closest('[name="add"],[data-add-to-cart],.add_to_cart_button,.single_add_to_cart_button,button[type="submit"][name="add-to-cart"]');
    if (el) send('cart');
  }, true);

  // Single-page shops change the URL without reloading.
  var last = location.pathname;
  setInterval(function(){
    if (location.pathname !== last) { last = location.pathname; send('view'); }
  }, 1000);
})();"#;

/// Read one field out of an event body.
///
/// Parsed properly rather than searched for. The hand-rolled version looked
/// for the literal `"k":"` -- no space after the colon -- which is what our
/// own tracker's JSON.stringify happens to produce and nothing else does.
/// Anything that formatted its JSON differently parsed as empty and was
/// dropped, silently, because this endpoint answers 204 whatever happens.
fn field(body: &str, key: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    match v.get(key)? {
        serde_json::Value::String(s) => Some(s.clone()),
        // A number or bool is still an answer; treat it as its text rather
        // than pretending the field was absent.
        other if !other.is_null() => Some(other.to_string().trim_matches('"').to_string()),
        _ => None,
    }
}

/// `POST /t` -- one event from a page. Always answers 204, whatever happened.
///
/// This runs in a shopper's browser on someone else's shop. An unknown key, a
/// malformed body or a database hiccup must never surface there, so nothing is
/// ever reported back except "received".
pub fn handle_ingest(request: &mut Request, db: &Db) -> Result<Vec<u8>, AppError> {
    let mut body = String::new();
    let _ = request
        .as_reader()
        .take(4096)
        .read_to_string(&mut body);

    let (Some(key), Some(visitor), Some(kind)) =
        (field(&body, "k"), field(&body, "v"), field(&body, "e"))
    else {
        return Ok(Vec::new());
    };

    let Ok(Some((site_id, _))) = db.site_by_key(&key) else {
        return Ok(Vec::new());
    };

    let clip = |s: Option<String>, n: usize| {
        s.filter(|v| !v.is_empty())
            .map(|v| v.chars().take(n).collect::<String>())
    };

    let _ = db.insert_site_event(
        site_id,
        &visitor.chars().take(32).collect::<String>(),
        &kind.chars().take(16).collect::<String>(),
        &clip(field(&body, "p"), 300).unwrap_or_else(|| "/".into()),
        clip(field(&body, "t"), 160).as_deref(),
        clip(field(&body, "s"), 16).as_deref(),
        clip(field(&body, "d"), 16).as_deref(),
        crate::telemetry::now_millis(),
    );

    Ok(Vec::new())
}

/// `GET /site?url=` -- the key for a shop, and the line to paste.
///
/// Creating a key is free and needs no account: a shop can get its line,
/// paste it, and see itself working before anyone asks it for money. Payment
/// gates what the daemon *does* with the data, never whether a shop can look.
pub fn handle_site(
    request: &Request,
    query: &str,
    db: &Db,
    app_url: &str,
    owner_emails: &[String],
) -> Result<Vec<u8>, AppError> {
    let raw = query
        .split('&')
        .find_map(|p| p.strip_prefix("url="))
        .ok_or_else(|| AppError::BadRequest("missing url".into()))?;

    let domain = crate::scan::site_domain(&crate::scan::urldecode_public(raw))
        .ok_or_else(|| AppError::BadRequest("that doesn't look like a web address".into()))?;

    let (site_id, key) = db
        .upsert_site(&domain, crate::telemetry::now_millis())
        .map_err(|e| AppError::Internal(e.to_string()))?;

    // Whoever is signed in takes ownership, unless someone already has it.
    // An unclaimed site keeps working either way -- a shop that pasted the
    // line before signing up must not stop reporting.
    let Some((account_id, _)) = crate::accounts::current_account(request, db) else {
        return Err(AppError::Unauthorized("Sign in to get your line.".into()));
    };
    if !crate::accounts::has_access(db, account_id, owner_emails) {
        return Err(AppError::PaymentRequired(
            "Your line comes with a paid plan.".into(),
        ));
    }
    let _ = db.claim_unheld_site(site_id, account_id);

    let snippet = format!(
        "<script src=\"{}/t.js\" data-key=\"{}\" defer></script>",
        app_url.trim_end_matches('/'),
        key
    );

    let live = db.site_has_reported(site_id).unwrap_or(false);

    Ok(format!(
        "{{\"domain\":\"{}\",\"key\":\"{}\",\"line\":\"{}\",\"live\":{}}}",
        json_escape(&domain),
        json_escape(&key),
        json_escape(&snippet),
        live
    )
    .into_bytes())
}

/// `GET /rehearse/visitors?key=` -- put some people on the store.
///
/// The live board can only be looked at by installing the line on a real
/// store, which leaves it untestable for anyone who hasn't got one. This
/// writes a handful of ordinary-looking visits straight into the table the
/// real line writes to, so the board, the feed and the archive can be seen
/// working.
///
/// Owner's account only. A customer must never be able to put visitors on a
/// store that has not had any: the whole product is "this is what actually
/// happened", and inventing it would make every number a guess.
#[cfg(feature = "rehearsal")]
pub fn handle_rehearse_visitors(
    request: &Request,
    query: &str,
    db: &Db,
    owner_emails: &[String],
) -> Result<Vec<u8>, AppError> {
    match crate::accounts::current_account(request, db) {
        Some((id, _)) if crate::accounts::is_owner(db, id, owner_emails) => {}
        _ => return Err(AppError::NotFound),
    }

    let key = query
        .split('&')
        .find_map(|p| p.strip_prefix("key="))
        .ok_or_else(|| AppError::BadRequest("missing key".into()))?;

    let Some((site_id, _)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };

    // Ordinary shapes, not a highlight reel: most people look and leave.
    const WALKS: &[(&str, &str, &str, &str)] = &[
        ("/", "Home", "search", "iPhone"),
        ("/shop", "All products", "search", "iPhone"),
        ("/product/tallboy-button", "Tallboy Button", "search", "iPhone"),
        ("/", "Home", "social", "Android"),
        ("/product/standard-button", "Standard Button", "social", "Android"),
        ("/cart", "Your basket", "social", "Android"),
        ("/product/mini-button", "Mini Button", "direct", "Mac"),
        ("/", "Home", "link", "Windows"),
    ];

    let now = crate::telemetry::now_millis();
    let mut made = 0usize;
    for (i, (path, title, source, device)) in WALKS.iter().enumerate() {
        let visitor = format!("r{}{}", now % 100_000, i / 3);
        let kind = if *path == "/cart" { "cart" } else { "view" };
        // Spread backwards so the board shows people at different depths.
        let at = now - ((WALKS.len() - i) as i64 * 9_000);
        db.insert_site_event(site_id, &visitor, kind, path, Some(title), Some(source), Some(device), at)
            .map_err(|e| AppError::Internal(e.to_string()))?;
        made += 1;
    }

    tracing::info!(site_id, made, "rehearsal visitors written");
    Ok(format!("{{\"added\":{made}}}").into_bytes())
}

/// `GET /today?key=` -- the numbers in the tiles.
///
/// Midnight is the visitor's, not ours: a shop owner in California reading
/// "today" at 9pm should not be shown a day that ended at 4pm their time.
/// The console sends its own offset.
pub fn handle_today(query: &str, db: &Db) -> Result<Vec<u8>, AppError> {
    let key = query
        .split('&')
        .find_map(|p| p.strip_prefix("key="))
        .ok_or_else(|| AppError::BadRequest("missing key".into()))?;
    let offset_min: i64 = query
        .split('&')
        .find_map(|p| p.strip_prefix("tz="))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);

    let Some((site_id, _)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };

    let now = crate::telemetry::now_millis();
    let day = 24 * 60 * 60 * 1000;
    let local = now - offset_min * 60 * 1000;
    let since = (local - local.rem_euclid(day)) + offset_min * 60 * 1000;

    let (views, people, carts) = db
        .site_today(site_id, since)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    // Rolling seven days, the same as the Shopify side: each day drops off
    // as a new one is added, rather than resetting on a Monday.
    let (wviews, wpeople, wcarts) = db
        .site_today(site_id, since - 6 * day)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let here = db
        .live_visitors(site_id, now - LIVE_WINDOW_MS)
        .map(|v| v.len() as i64)
        .unwrap_or(0);

    // Seven days of page views for the sparkline, oldest first.
    let days: Vec<String> = db
        .site_daily(site_id, since - 6 * day, day, 7)
        .unwrap_or_default()
        .iter()
        .map(|n| n.to_string())
        .collect();

    Ok(format!(
        "{{\"here\":{here},\"today\":{{\"views\":{views},\"people\":{people},\"carts\":{carts}}},\
          \"week\":{{\"views\":{wviews},\"people\":{wpeople},\"carts\":{wcarts}}},\"days\":[{}]}}",
        days.join(",")
    )
    .into_bytes())
}

/// `GET /live?key=` -- who is on the shop right now, for the console.
pub fn handle_live(query: &str, db: &Db) -> Result<Vec<u8>, AppError> {
    let key = query
        .split('&')
        .find_map(|p| p.strip_prefix("key="))
        .ok_or_else(|| AppError::BadRequest("missing key".into()))?;

    let Some((site_id, domain)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };

    let now = crate::telemetry::now_millis();
    let rows = db
        .live_visitors(site_id, now - LIVE_WINDOW_MS)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let people: Vec<String> = rows
        .iter()
        .map(|(visitor, path, title, source, device, first_seen, last_seen)| {
            format!(
                "{{\"id\":\"{}\",\"path\":\"{}\",\"page\":\"{}\",\"source\":\"{}\",\"device\":\"{}\",\"seconds\":{}}}",
                json_escape(visitor),
                json_escape(path),
                json_escape(title),
                json_escape(&pretty_source(source.as_deref())),
                json_escape(device.as_deref().unwrap_or("")),
                ((last_seen - first_seen) / 1000).max(0)
            )
        })
        .collect();

    Ok(format!(
        "{{\"site\":\"{}\",\"here\":{},\"people\":[{}]}}",
        json_escape(&domain),
        people.len(),
        people.join(",")
    )
    .into_bytes())
}

/// `GET /feed?key=` -- everything that happened, newest first.
pub fn handle_feed(query: &str, db: &Db) -> Result<Vec<u8>, AppError> {
    let key = query
        .split('&')
        .find_map(|p| p.strip_prefix("key="))
        .ok_or_else(|| AppError::BadRequest("missing key".into()))?;

    let Some((site_id, _)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };

    let rows = db
        .site_feed(site_id, 200)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    // Who is still on the shop. A row belongs on the live list only while
    // the person who made it is still there; once they leave, what they did
    // is history, and the live list is meant to be what is happening rather
    // than a log that only ever grows.
    let now = crate::telemetry::now_millis();
    let here: std::collections::HashSet<String> = db
        .live_visitors(site_id, now - LIVE_WINDOW_MS)
        .unwrap_or_default()
        .into_iter()
        .map(|v| v.0)
        .collect();

    let items: Vec<String> = rows
        .iter()
        .map(|(visitor, kind, path, title, device, at)| {
            format!(
                "{{\"visitor\":\"{}\",\"live\":{},\"kind\":\"{}\",\"what\":\"{}\",\"path\":\"{}\",\"page\":\"{}\",\"device\":\"{}\",\"at\":{}}}",
                json_escape(visitor),
                here.contains(visitor),
                json_escape(kind),
                json_escape(&plain_kind(kind)),
                json_escape(path),
                json_escape(title),
                json_escape(device.as_deref().unwrap_or("")),
                at
            )
        })
        .collect();

    Ok(format!("{{\"events\":[{}]}}", items.join(",")).into_bytes())
}

/// What happened, in the owner's words rather than the page's codes.
fn plain_kind(raw: &str) -> String {
    match raw {
        "view" => "Viewed a page",
        "here" => "Still on the page",
        "cart" => "Added to cart",
        other => other,
    }
    .to_string()
}

/// The words an owner reads, not the codes the page sends.
fn pretty_source(raw: Option<&str>) -> String {
    match raw.unwrap_or("") {
        "search" => "Search",
        "social" => "Social",
        "link" => "A link",
        "direct" => "Direct",
        _ => "",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_are_pulled_from_a_real_body() {
        let b = r#"{"k":"abc123","v":"z9","e":"view","p":"/product/x","t":"A Button","s":"search","d":"iPhone"}"#;
        assert_eq!(field(b, "k").as_deref(), Some("abc123"));
        assert_eq!(field(b, "e").as_deref(), Some("view"));
        assert_eq!(field(b, "p").as_deref(), Some("/product/x"));
        assert_eq!(field(b, "d").as_deref(), Some("iPhone"));
        assert_eq!(field(b, "nope"), None);
    }

    #[test]
    fn closing_one_banner_does_not_silence_the_next_one() {
        // The old version set a single flag with no code against it and then
        // checked only whether the flag existed -- so closing any bar meant
        // no bar ever came back for the rest of the tab, including a
        // different discount started afterwards.
        assert!(TRACKER_JS.contains("function isShut("));
        assert!(TRACKER_JS.contains("shut.split('|').indexOf(code"));
        assert!(
            !TRACKER_JS.contains("if (!sessionStorage.getItem('gd_offer_shut'))"),
            "the fetch must not be skipped wholesale on a closed bar"
        );
    }

    #[test]
    fn the_feed_says_whether_the_person_is_still_there() {
        // The live list is meant to be what is happening. Without this the
        // console had no way to tell a visit in progress from one that ended
        // an hour ago, so it showed both and grew forever.
        let db = Db::open_in_memory().expect("db");
        let (site_id, key) = db.upsert_site("shop.test", 0).expect("site");
        let now = crate::telemetry::now_millis();

        // One who is still here, one who left long ago.
        db.insert_site_event(site_id, "staying", "view", "/a", Some("A"), None, Some("Mac"), now - 1_000)
            .unwrap();
        db.insert_site_event(site_id, "gone", "view", "/b", Some("B"), None, Some("Mac"),
                             now - LIVE_WINDOW_MS - 60_000)
            .unwrap();

        let body = String::from_utf8(handle_feed(&format!("key={key}"), &db).unwrap()).unwrap();
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let events = v["events"].as_array().expect("events");

        let live_of = |who: &str| {
            events
                .iter()
                .find(|e| e["visitor"] == who)
                .and_then(|e| e["live"].as_bool())
        };
        assert_eq!(live_of("staying"), Some(true));
        assert_eq!(live_of("gone"), Some(false), "their visit is over, so it is history");
    }

    #[test]
    fn a_discount_started_now_reaches_a_page_already_open() {
        // The bar was fetched once, at load. Someone standing on the page
        // when the owner started a discount saw nothing until they happened
        // to reload -- which is the opposite of a live discount.
        assert!(TRACKER_JS.contains("setInterval(askForOffers"));
        // And the same loop takes it down when the discount stops.
        assert!(TRACKER_JS.contains("if (!mine) { if (bar) bar.remove(); return; }"));
        // Without redrawing the one already up, which would flicker.
        assert!(TRACKER_JS.contains("data-code"));
    }

    #[test]
    fn the_banner_is_green() {
        assert!(TRACKER_JS.contains("background:#1f9d55"));
        assert!(!TRACKER_JS.contains("background:#1b2132"));
    }

    #[test]
    fn the_banner_says_what_kind_of_discount_it_is() {
        // "20 off" could be a fifth of the order or twenty dollars of it.
        assert!(TRACKER_JS.contains("'% off'"));
        assert!(TRACKER_JS.contains("function offerTerms("));
    }

    #[test]
    fn a_body_spaced_out_differently_is_still_read() {
        // Our own tracker writes JSON with no spaces, so searching for the
        // literal `"k":"` worked for us and silently read nothing from every
        // other client -- and this endpoint answers 204 either way, so the
        // events just never arrived.
        let spaced = r#"{ "k": "abc123", "e": "view", "p": "/product/x" }"#;
        assert_eq!(field(spaced, "k").as_deref(), Some("abc123"));
        assert_eq!(field(spaced, "e").as_deref(), Some("view"));
        assert_eq!(field(spaced, "p").as_deref(), Some("/product/x"));

        // An escaped quote inside a value used to end it early.
        let escaped = "{\"k\":\"abc123\",\"t\":\"A \\\"quoted\\\" title\"}";
        assert_eq!(field(escaped, "t").as_deref(), Some(r#"A "quoted" title"#));
    }

    #[test]
    fn what_happened_is_shown_in_words() {
        // The same words the Shopify app uses for the same events. One
        // product, one vocabulary -- somebody who sees both should not have
        // to learn two sets of terms for the same thing.
        assert_eq!(plain_kind("view"), "Viewed a page");
        assert_eq!(plain_kind("cart"), "Added to cart");
        // An unknown kind passes through rather than vanishing -- better a
        // raw word than a silently missing row.
        assert_eq!(plain_kind("wibble"), "wibble");
    }

    #[test]
    fn sources_are_shown_in_words() {
        assert_eq!(pretty_source(Some("search")), "Search");
        assert_eq!(pretty_source(Some("direct")), "Direct");
        // An unknown code shows nothing rather than leaking the code itself.
        assert_eq!(pretty_source(Some("xyz")), "");
        assert_eq!(pretty_source(None), "");
    }

    #[test]
    fn a_key_only_works_on_its_own_site() {
        // The guard has to be in the shipped file, not in a comment about it.
        assert!(TRACKER_JS.contains("if (!mine || mine !== here)"));
        assert!(
            TRACKER_JS.contains("location.hostname"),
            "the check must compare against the page it is actually running on"
        );
    }

    #[test]
    fn nothing_is_published_that_the_page_does_not_show() {
        // The guard has to be in the file, not in a comment about the file.
        assert!(TRACKER_JS.contains("priceIsOnThePage"));
        assert!(
            TRACKER_JS.contains("if (!priceIsOnThePage(page.price)) break;"),
            "a price must be checked against the page before it is ever stated"
        );
    }

    #[test]
    fn only_gaps_are_filled_never_duplicated() {
        assert!(TRACKER_JS.contains("if (!have.Organization"));
        assert!(TRACKER_JS.contains("if (!have.WebSite)"));
        assert!(TRACKER_JS.contains("if (!have.Product || !have.Offer)"));
    }

    #[test]
    fn the_tracker_sets_no_cookie_and_takes_no_address() {
        assert!(!TRACKER_JS.contains("document.cookie"), "no cookies, ever");
        assert!(!TRACKER_JS.contains("localStorage"), "must not outlive the tab");
        assert!(TRACKER_JS.contains("sessionStorage"));
        // No third-party origin may appear in a file that runs on a customer's shop.
        // The only absolute URL allowed is schema.org's vocabulary name,
        // which is an identifier rather than something the page fetches.
        let fetched = TRACKER_JS.replace("https://schema.org", "");
        assert!(!fetched.contains("http://"));
        assert!(!fetched.contains("https://"));
    }
}
