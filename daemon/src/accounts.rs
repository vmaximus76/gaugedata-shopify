//! Signing up, signing in, and owning sites.
//!
//! Small on purpose. The rules that matter here are the boring ones, and
//! getting them wrong is the kind of mistake that ends a small software
//! business:
//!
//! - Passwords are hashed with Argon2id and never stored, logged or compared
//!   as text.
//! - A wrong email and a wrong password give the identical answer, so nobody
//!   can use the sign-in form to find out who has an account.
//! - The session cookie is HttpOnly, so a script on any page can never read
//!   it, and SameSite=Lax so it doesn't ride along on someone else's form.
//! - Signing out deletes the session server-side rather than just dropping
//!   the cookie.

use std::io::Read;

use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use tiny_http::{Header, Request, Response};

use crate::config::Config;
use crate::db::Db;
use crate::errors::AppError;

/// Thirty days. Long enough that a shop owner isn't signing in every visit,
/// short enough that an abandoned laptop stops working.
const SESSION_MS: i64 = 30 * 24 * 60 * 60 * 1000;

pub fn hash_password(plain: &str) -> Result<String, AppError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(plain.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| AppError::Internal("could not secure that password".into()))
}

pub fn verify_password(plain: &str, stored: &str) -> bool {
    PasswordHash::new(stored)
        .map(|parsed| Argon2::default().verify_password(plain.as_bytes(), &parsed).is_ok())
        .unwrap_or(false)
}

/// A tiny JSON string reader for the two fixed-shape bodies this file takes.
/// Read one string field out of a JSON body.
///
/// Parsed properly rather than searched for. The hand-rolled version split
/// the body on the quoted key and took what followed, which broke the moment
/// a *value* contained the key -- a password of "password" parsed as empty
/// and the person was told their password was too short. The same shape of
/// bug once made every Stripe webhook look unrecognised.
fn field(body: &str, key: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    v.get(key)?.as_str().map(str::to_string)
}

fn read_body(request: &mut Request) -> String {
    let mut body = String::new();
    let _ = request.as_reader().take(4096).read_to_string(&mut body);
    body
}

/// Good enough to catch a typo, loose enough not to argue with a valid
/// address. Real verification is sending mail to it, which we don't do here.
fn looks_like_email(v: &str) -> bool {
    let v = v.trim();
    v.len() >= 5
        && v.len() <= 254
        && !v.contains(' ')
        && v.matches('@').count() == 1
        && v.split('@').nth(1).is_some_and(|d| d.contains('.') && !d.starts_with('.') && !d.ends_with('.'))
}

fn new_token() -> String {
    use rand::RngCore;
    let mut raw = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw);
    hex::encode(raw)
}

pub fn session_cookie_for(token: &str, secure: bool) -> Header { session_cookie(token, secure) }

fn session_cookie(token: &str, secure: bool) -> Header {
    // HttpOnly: no script on any page can read it, which is the whole point.
    // SameSite=Lax: it does not ride along on a cross-site form post.
    let mut v = format!(
        "gd_session={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}",
        SESSION_MS / 1000
    );
    if secure {
        v.push_str("; Secure");
    }
    Header::from_bytes(&b"Set-Cookie"[..], v.as_bytes()).expect("valid cookie header")
}

fn clearing_cookie() -> Header {
    Header::from_bytes(
        &b"Set-Cookie"[..],
        &b"gd_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0"[..],
    )
    .expect("valid cookie header")
}

pub fn session_token(request: &Request) -> Option<String> {
    request
        .headers()
        .iter()
        .find(|h| h.field.equiv("Cookie"))
        .and_then(|h| {
            h.value
                .as_str()
                .split(';')
                .map(str::trim)
                .find_map(|c| c.strip_prefix("gd_session=").map(str::to_string))
        })
        .filter(|t| !t.is_empty())
}

/// Make sure the owner's own login exists, and matches the password set.
///
/// Run once at boot. Does nothing at all unless both variables are set, so a
/// normal deployment has no such account and no way to make one.
pub fn ensure_owner(db: &Db, emails: &[String], password: &str) {
    if emails.is_empty() || password.chars().count() < 8 {
        return;
    }
    let Ok(hash) = hash_password(password) else { return };
    let now = crate::telemetry::now_millis();
    for email in emails {
        match db.account_by_email(email) {
            Ok(Some((id, _))) => {
                let _ = db.set_password(id, &hash);
                tracing::info!(account_id = id, "comped login refreshed");
            }
            Ok(None) => match db.create_account(email, &hash, now) {
                Ok(id) => tracing::info!(account_id = id, "comped login created"),
                Err(e) => tracing::warn!(error = %e, "comped login could not be created"),
            },
            Err(e) => tracing::warn!(error = %e, "comped login lookup failed"),
        }
    }
}

/// Whether an account may use the console at all.
///
/// Deliberately generous about *which* statuses count: someone whose card
/// failed this morning keeps working while Stripe retries, because locking a
/// paying customer out over a temporary decline loses the customer. Only a
/// cancelled or absent subscription closes the door.
pub fn may_use_console(db: &Db, account_id: i64) -> bool {
    match db.subscription(account_id).ok().flatten() {
        Some((status, _, _)) => matches!(status.as_str(), "active" | "trialing" | "past_due"),
        None => false,
    }
}

/// The owner's own account, which is never asked to pay.
pub fn is_owner(db: &Db, account_id: i64, owner_emails: &[String]) -> bool {
    if owner_emails.is_empty() {
        return false;
    }
    db.email_for_account(account_id)
        .ok()
        .flatten()
        .map(|e| owner_emails.iter().any(|o| o.eq_ignore_ascii_case(&e)))
        .unwrap_or(false)
}

/// Paying, or the owner. The one question every gate actually asks.
pub fn has_access(db: &Db, account_id: i64, owner_emails: &[String]) -> bool {
    may_use_console(db, account_id) || is_owner(db, account_id, owner_emails)
}

/// Who is asking, if anyone. Absence is a normal answer, not an error.
pub fn current_account(request: &Request, db: &Db) -> Option<(i64, String)> {
    let token = session_token(request)?;
    db.account_for_session(&token, crate::telemetry::now_millis())
        .ok()
        .flatten()
}

type Reply = Response<std::io::Cursor<Vec<u8>>>;

fn json(body: &str) -> Reply {
    let mut r = Response::from_data(body.as_bytes().to_vec());
    r.add_header(
        Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap(),
    );
    r
}

/// Start a signed-in session for an account that already exists. Used by the
/// paid signup flow, which creates the account itself after checking Stripe.
pub fn new_session_for(db: &Db, account_id: i64, now: i64) -> Result<String, AppError> {
    let token = new_token();
    db.create_session(&token, account_id, now + SESSION_MS)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(token)
}

/// `POST /account/signup`
pub fn handle_signup(request: &mut Request, db: &Db, secure: bool) -> Result<Reply, AppError> {
    let body = read_body(request);
    let email = field(&body, "email").unwrap_or_default().trim().to_ascii_lowercase();
    let password = field(&body, "password").unwrap_or_default();

    if !looks_like_email(&email) {
        return Err(AppError::BadRequest("That doesn't look like an email address.".into()));
    }
    // Length is the only rule. Character-class requirements ("one capital,
    // one symbol") mostly produce worse passwords that people write down,
    // and eight is the common minimum people already expect.
    if password.chars().count() < 8 {
        return Err(AppError::BadRequest(
            "Please use at least 8 characters.".into(),
        ));
    }

    let hash = hash_password(&password)?;
    let now = crate::telemetry::now_millis();

    let account_id = db
        .create_account(&email, &hash, now)
        .map_err(|_| AppError::BadRequest("There's already an account with that email.".into()))?;

    let token = new_token();
    db.create_session(&token, account_id, now + SESSION_MS)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let mut reply = json(&format!("{{\"email\":\"{}\"}}", crate::telemetry::json_escape(&email)));
    reply.add_header(session_cookie(&token, secure));
    Ok(reply)
}

/// `POST /account/signin`
pub fn handle_signin(request: &mut Request, db: &Db, secure: bool) -> Result<Reply, AppError> {
    let body = read_body(request);
    let email = field(&body, "email").unwrap_or_default().trim().to_ascii_lowercase();
    let password = field(&body, "password").unwrap_or_default();

    // One message for every failure. A different answer for "no such account"
    // would turn this form into a way of finding out who has one.
    let wrong = || AppError::Unauthorized("That email and password don't match.".into());

    let (account_id, stored) = db
        .account_by_email(&email)
        .map_err(|e| AppError::Internal(e.to_string()))?
        .ok_or_else(wrong)?;

    if !verify_password(&password, &stored) {
        return Err(wrong());
    }

    let now = crate::telemetry::now_millis();
    let token = new_token();
    db.create_session(&token, account_id, now + SESSION_MS)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let mut reply = json(&format!("{{\"email\":\"{}\"}}", crate::telemetry::json_escape(&email)));
    reply.add_header(session_cookie(&token, secure));
    Ok(reply)
}


/// How long a forgot-password link works. An hour is plenty to get to mail.
const RESET_MS: i64 = 60 * 60 * 1000;

/// `POST /account/password` -- change it, while signed in.
///
/// The current password is asked for and verified, so a borrowed laptop is
/// not a hijacked account. Google-only accounts have none to offer; they use
/// the forgot-password link to set their first one.
pub fn handle_change_password(request: &mut Request, db: &Db) -> Result<Reply, AppError> {
    let Some((account_id, _)) = current_account(request, db) else {
        return Err(AppError::Unauthorized("sign in first".into()));
    };
    let body = read_body(request);
    let current = field(&body, "current").unwrap_or_default();
    let next = field(&body, "next").unwrap_or_default();

    if next.chars().count() < 8 {
        return Err(AppError::BadRequest("Please use at least 8 characters.".into()));
    }
    let stored = db
        .account_by_email(&db.email_for_account(account_id)
            .map_err(|e| AppError::Internal(e.to_string()))?
            .unwrap_or_default())
        .map_err(|e| AppError::Internal(e.to_string()))?
        .map(|(_, h)| h)
        .unwrap_or_default();
    if !verify_password(&current, &stored) {
        return Err(AppError::Unauthorized("That current password isn't right.".into()));
    }

    let hash = hash_password(&next)?;
    db.set_password(account_id, &hash)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    tracing::info!(account_id, "password changed by its owner");
    Ok(json("{\"changed\":true}"))
}

/// `POST /account/forgot` -- the link that lets them back in.
///
/// Always answers the same, whether or not the address has an account, so
/// this endpoint is no way to find out who signed up. The link works once
/// and for an hour.
pub fn handle_forgot(request: &mut Request, db: &Db, config: &Config) -> Result<Reply, AppError> {
    let body = read_body(request);
    let email = field(&body, "email").unwrap_or_default().trim().to_ascii_lowercase();
    let generic = json("{\"sent\":true}");

    let Some((account_id, _)) = db.account_by_email(&email)
        .map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Ok(generic);
    };

    let token = new_token();
    let now = crate::telemetry::now_millis();
    db.create_reset_token(&token, account_id, now + RESET_MS)
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let link = format!("{}/app?reset={}", config.app_url.trim_end_matches('/'), token);
    let html = format!(
        "<p>Someone -- hopefully you -- asked to reset the GaugeData password for this address.</p>         <p><a href=\"{}\">Choose a new password</a>. The link works once, for one hour, and asking again retires it.</p>         <p>If this wasn't you, ignore this email and your password stays as it was.</p>",
        crate::telemetry::json_escape(&link),
    );
    if crate::notify::send_account_email(config, &email, "Reset your GaugeData password", &html) {
        tracing::info!(account_id, "password reset emailed");
    } else {
        // No mail channel configured (RESEND_API_KEY unset) is the usual
        // reason. The link still exists and still works; the only honest
        // place to put it is the server log, which only the operator reads.
        tracing::warn!(account_id, %link, "password reset could not be emailed -- link in log");
    }
    Ok(generic)
}

/// `POST /account/reset` -- spend a reset link: new password, signed in.
pub fn handle_reset(request: &mut Request, db: &Db, secure: bool) -> Result<Reply, AppError> {
    let body = read_body(request);
    let token = field(&body, "token").unwrap_or_default();
    let password = field(&body, "password").unwrap_or_default();
    if password.chars().count() < 8 {
        return Err(AppError::BadRequest("Please use at least 8 characters.".into()));
    }

    let now = crate::telemetry::now_millis();
    let account_id = db
        .account_for_reset(&token, now)
        .map_err(|e| AppError::Internal(e.to_string()))?
        .ok_or_else(|| AppError::BadRequest("That reset link has expired or was already used. Ask for a fresh one.".into()))?;

    let hash = hash_password(&password)?;
    db.set_password(account_id, &hash)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let _ = db.delete_reset_token(&token);

    let session = new_session_for(db, account_id, now)?;
    let mut reply = json("{\"reset\":true}");
    reply.add_header(session_cookie(&session, secure));
    tracing::info!(account_id, "password reset link spent");
    Ok(reply)
}

/// `GET /account/providers` -- which sign-in buttons the console should show.
pub fn handle_providers(config: &Config) -> Reply {
    json(&format!("{{\"google\":{}}}", !config.google_client_id.is_empty()))
}

/// `GET /account/google/start` -- over the wall to Google.
///
/// A one-time state rides out in a cookie and comes back as a query
/// parameter; the two must agree at the callback or the walk is refused.
pub fn handle_google_start(config: &Config, secure: bool) -> Result<Reply, AppError> {
    if config.google_client_id.is_empty() {
        return Err(AppError::BadRequest(
            "Google sign-in isn't set up on this deployment yet.".into(),
        ));
    }
    let state = new_token();
    let redirect_uri = format!("{}/account/google/callback", config.app_url.trim_end_matches('/'));
    let url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope=openid%20email&state={}&prompt=select_account",
        urlencoding::encode(&config.google_client_id),
        urlencoding::encode(&redirect_uri),
        urlencoding::encode(&state),
    );
    let mut cookie = format!("gd_oauth={state}; Path=/account/google; HttpOnly; SameSite=Lax; Max-Age=600");
    if secure {
        cookie.push_str("; Secure");
    }
    let mut reply = Response::from_string("redirecting").with_status_code(302);
    if let Ok(h) = Header::from_bytes(&b"Location"[..], url.as_bytes()) {
        reply.add_header(h);
    }
    if let Ok(h) = Header::from_bytes(&b"Set-Cookie"[..], cookie.as_bytes()) {
        reply.add_header(h);
    }
    Ok(reply)
}

/// `GET /account/google/callback` -- Google's answer, and the handoff.
///
/// The code is traded for an id token, the id token names an email, and that
/// email is the whole identity: an account by that address is signed into,
/// and one without an account yet gets one. Passwords are never seen here.
pub fn handle_google_callback(
    request: &Request,
    query: &str,
    db: &Db,
    config: &Config,
    secure: bool,
) -> Reply {
    let fail = |msg: &str| redirect_to(format!("/app?gmsg={}", urlencoding::encode(msg)));
    if config.google_client_id.is_empty() || config.google_client_secret.is_empty() {
        return fail("Google sign-in isn't set up on this deployment yet.");
    }

    let mut code = String::new();
    let mut state = String::new();
    for pair in query.split('&') {
        if let Some(v) = pair.strip_prefix("code=") {
            code = urlencoding::decode(v).map(|c| c.into_owned()).unwrap_or_default();
        }
        if let Some(v) = pair.strip_prefix("state=") {
            state = urlencoding::decode(v).map(|c| c.into_owned()).unwrap_or_default();
        }
    }
    let cookie_state = request
        .headers()
        .iter()
        .find(|h| h.field.equiv("Cookie"))
        .and_then(|h| {
            h.value
                .as_str()
                .split(';')
                .map(str::trim)
                .find_map(|c| c.strip_prefix("gd_oauth=").map(str::to_string))
        })
        .unwrap_or_default();
    if code.is_empty() || state.is_empty() || cookie_state != state {
        return fail("That sign-in attempt didn't match up. Try again.");
    }

    let redirect_uri = format!("{}/account/google/callback", config.app_url.trim_end_matches('/'));
    let http = match reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
    {
        Ok(c) => c,
        Err(_) => return fail("Couldn't reach Google. Try again."),
    };
    let answer = http
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("code", code.as_str()),
            ("client_id", config.google_client_id.as_str()),
            ("client_secret", config.google_client_secret.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("grant_type", "authorization_code"),
        ])
        .send();
    let answer = match answer {
        Ok(a) => a,
        Err(_) => return fail("Couldn't reach Google. Try again."),
    };
    if !answer.status().is_success() {
        tracing::warn!(status = %answer.status(), "google token exchange refused");
        return fail("Google wouldn't finish that sign-in. Try again.");
    }
    let body: serde_json::Value = match answer.json() {
        Ok(v) => v,
        Err(_) => return fail("Google's answer didn't parse. Try again."),
    };
    let id_token = body.get("id_token").and_then(|v| v.as_str()).unwrap_or_default();
    let email = match email_from_id_token(id_token) {
        Some(e) if looks_like_email(&e) => e.to_ascii_lowercase(),
        _ => return fail("Google didn't tell us your email. Try again."),
    };

    let now = crate::telemetry::now_millis();
    // A Google-made account has a password no one knows -- 43 random hex
    // characters, hashed. Nobody can sign into it with a guessed string;
    // the owner sets a real one through "forgot password" if they ever
    // want the email route too.
    let account_id = match db.account_by_email(&email) {
        Ok(Some((id, _))) => id,
        Ok(None) => match db.create_account(&email, &hash_password(&new_token()).unwrap_or_default(), now) {
            Ok(id) => {
                tracing::info!(account_id = id, %email, "account created by Google sign-in");
                id
            }
            Err(_) => return fail("We couldn't open that account. Try again."),
        },
        Err(_) => return fail("Something went wrong on our side. Try again."),
    };

    let token = match new_session_for(db, account_id, now) {
        Ok(t) => t,
        Err(_) => return fail("Signed in on paper, not in the browser. Try again."),
    };
    let mut reply = redirect_to("/app".into());
    if let Ok(h) = Header::from_bytes(&b"Set-Cookie"[..], session_cookie(&token, secure).value.as_bytes()) {
        reply.add_header(h);
    }
    reply
}

/// The email claim of a Google id token. Not verified cryptographically here
/// -- it arrives over the token-exchange TLS channel straight from Google's
/// token endpoint, not from the browser, which is the verification that
/// matters for a confidential client.
fn email_from_id_token(id_token: &str) -> Option<String> {
    use base64::Engine;
    let payload = id_token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    v.get("email")?.as_str().map(str::to_string)
}

fn redirect_to(location: String) -> Reply {
    let mut reply = Response::from_string("redirecting").with_status_code(302);
    if let Ok(h) = Header::from_bytes(&b"Location"[..], location.as_bytes()) {
        reply.add_header(h);
    }
    reply
}

/// `POST /account/signout` — ends it here, not just in the browser.
/// `POST /site/forget?key=` -- take one store off the account.
///
/// Everything we hold about it goes: its visits, its findings, its discount
/// history, and the keys it gave us. Their store is untouched -- the API key
/// they made stays in their own admin until they delete it there, which is
/// said in the console so nobody thinks we can reach in and do it for them.
pub fn handle_forget_site(request: &Request, query: &str, db: &Db) -> Result<Vec<u8>, AppError> {
    let key = query
        .split('&')
        .find_map(|p| p.strip_prefix("key="))
        .ok_or_else(|| AppError::BadRequest("missing key".into()))?;

    let Some((account_id, _)) = current_account(request, db) else {
        return Err(AppError::Unauthorized("sign in first".into()));
    };
    let Some((site_id, domain)) = db.site_by_key(key).map_err(|e| AppError::Internal(e.to_string()))?
    else {
        return Err(AppError::NotFound);
    };
    if db.site_account(site_id).ok().flatten() != Some(account_id) {
        return Err(AppError::Unauthorized("That store is on another account.".into()));
    }

    db.delete_site_everything(site_id)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    tracing::info!(account_id, %domain, "store removed by its owner");
    Ok(b"{\"removed\":true}".to_vec())
}

/// `POST /account/forget` -- delete everything, and sign out.
///
/// The session goes with it, because the account it belonged to no longer
/// exists. Anything else would leave a cookie pointing at nothing.
pub fn handle_forget_account(
    request: &mut Request,
    db: &Db,
    secure: bool,
) -> Result<Reply, AppError> {
    let Some((account_id, email)) = current_account(request, db) else {
        return Err(AppError::Unauthorized("sign in first".into()));
    };

    // Typed back, so this cannot happen on a stray click or a replayed
    // request. The word is the address they signed in with.
    let mut body = String::new();
    request.as_reader().take(4 * 1024).read_to_string(&mut body).ok();
    let confirm = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v.get("confirm").and_then(|x| x.as_str()).map(str::to_string))
        .unwrap_or_default();
    if confirm.trim().to_ascii_lowercase() != email.to_ascii_lowercase() {
        return Err(AppError::BadRequest(
            "Type your email address to confirm.".into(),
        ));
    }

    db.delete_account_everything(account_id)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    tracing::info!(account_id, "account deleted by its owner");

    let _ = secure;
    if let Some(token) = session_token(request) {
        let _ = db.delete_session(&token);
    }
    let mut reply = json("{\"deleted\":true}");
    reply.add_header(clearing_cookie());
    Ok(reply)
}

pub fn handle_signout(request: &mut Request, db: &Db) -> Result<Reply, AppError> {
    if let Some(token) = session_token(request) {
        let _ = db.delete_session(&token);
    }
    let mut reply = json("{\"ok\":true}");
    reply.add_header(clearing_cookie());
    Ok(reply)
}

/// `GET /account` — who am I, and what do I own.
pub fn handle_me(request: &Request, db: &Db, owner_emails: &[String]) -> Result<Reply, AppError> {
    let Some((account_id, email)) = current_account(request, db) else {
        return Ok(json("{\"signedIn\":false}"));
    };

    let sites = db
        .sites_for_account(account_id)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let list: Vec<String> = sites
        .iter()
        .map(|(domain, key)| {
            format!(
                "{{\"domain\":\"{}\",\"key\":\"{}\"}}",
                crate::telemetry::json_escape(domain),
                crate::telemetry::json_escape(key)
            )
        })
        .collect();

    // What they're paying, as Stripe last told us. "none" is an honest
    // answer -- it means no verified webhook has ever said otherwise.
    let (status, renews, allowed) = db
        .subscription(account_id)
        .ok()
        .flatten()
        .unwrap_or_else(|| ("none".to_string(), None, 0));

    // The owner sees everything, including the multi-store switch, without
    // buying the product from themselves. Said plainly so it can never be
    // mistaken for a customer's view.
    let owner = is_owner(db, account_id, owner_emails);
    let status = if owner { "owner".to_string() } else { status };
    let allowed = if owner { crate::billing_stripe::MANY_SITES } else { allowed };

    // `allowed` is how many stores the plan covers. The console offers the
    // multi-store switch only when it is more than one -- there is no point
    // showing someone a switch their plan will refuse.
    Ok(json(&format!(
        "{{\"signedIn\":true,\"email\":\"{}\",\"plan\":\"{}\",\"renewsAt\":{},\"allowed\":{},\"active\":{},\"sites\":[{}]}}",
        crate::telemetry::json_escape(&email),
        crate::telemetry::json_escape(&status),
        renews.map(|r| r.to_string()).unwrap_or_else(|| "null".into()),
        allowed,
        has_access(db, account_id, owner_emails),
        list.join(",")
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_never_recoverable_from_what_we_store() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(!hash.contains("correct"), "the password itself must not appear");
        assert!(hash.starts_with("$argon2id$"), "argon2id, not something weaker");
        assert!(verify_password("correct horse battery staple", &hash));
        assert!(!verify_password("Correct horse battery staple", &hash));
        assert!(!verify_password("", &hash));
    }

    #[test]
    fn the_same_password_stores_differently_every_time() {
        // Without a per-password salt, identical passwords share a hash and
        // one leak tells an attacker who else used it.
        let a = hash_password("the same password").unwrap();
        let b = hash_password("the same password").unwrap();
        assert_ne!(a, b);
        assert!(verify_password("the same password", &a));
        assert!(verify_password("the same password", &b));
    }

    #[test]
    fn rubbish_in_the_stored_field_fails_shut() {
        assert!(!verify_password("anything", ""));
        assert!(!verify_password("anything", "not-a-hash"));
        assert!(!verify_password("anything", "$argon2id$broken"));
    }

    #[test]
    fn a_value_that_looks_like_its_own_key_is_still_read() {
        // "password": "password" split the body in two on the hand-rolled
        // parser and read back as empty, so the person was told their
        // password was too short. Anything that contains the key name is the
        // same hazard.
        let body = r#"{"email":"a@b.com","password":"password"}"#;
        assert_eq!(field(body, "password").as_deref(), Some("password"));
        assert_eq!(field(body, "email").as_deref(), Some("a@b.com"));

        let awkward = r#"{"email":"e@x.com","password":"my \"email\" is secret"}"#;
        assert_eq!(field(awkward, "password").as_deref(), Some("my \"email\" is secret"));
    }

    #[test]
    fn a_body_that_is_not_json_is_simply_absent() {
        assert!(field("email=a@b.com&password=hunter22", "password").is_none());
        assert!(field("", "password").is_none());
    }

    #[test]
    fn emails_are_checked_loosely_but_not_carelessly() {
        assert!(looks_like_email("vito@barefootbuttons.com"));
        assert!(looks_like_email("a+b@sub.domain.co.uk"));
        assert!(!looks_like_email("no-at-sign.com"));
        assert!(!looks_like_email("two@@signs.com"));
        assert!(!looks_like_email("space in@email.com"));
        assert!(!looks_like_email("trailing@dot."));
        assert!(!looks_like_email(""));
    }

    #[test]
    fn the_cookie_cannot_be_read_by_a_script() {
        let c = session_cookie("abc", true);
        let v = c.value.as_str().to_string();
        assert!(v.contains("HttpOnly"), "a script must never be able to read it");
        assert!(v.contains("SameSite=Lax"));
        assert!(v.contains("Secure"), "over https it must not travel in the clear");
        // Locally there is no https, so Secure would stop it working at all.
        assert!(!session_cookie("abc", false).value.as_str().contains("Secure"));
    }

    #[test]
    fn the_console_opens_only_for_a_live_subscription() {
        let db = Db::open_in_memory().expect("db");
        let id = db.create_account("a@b.com", "x", 0).expect("account");

        // No subscription at all is the common case, and it is a closed door.
        assert!(!may_use_console(&db, id));

        // A card that failed this morning keeps working while Stripe retries.
        // Locking a paying customer out over a temporary decline loses them.
        for open in ["active", "trialing", "past_due"] {
            db.set_subscription(id, None, open, None, Some(1), 0).unwrap();
            assert!(may_use_console(&db, id), "{open} should keep the console open");
        }

        for shut in ["cancelled", "canceled", "incomplete_expired", "unpaid"] {
            db.set_subscription(id, None, shut, None, Some(1), 0).unwrap();
            assert!(!may_use_console(&db, id), "{shut} should close the console");
        }
    }

    #[test]
    fn an_account_nobody_has_heard_of_gets_nothing() {
        let db = Db::open_in_memory().expect("db");
        assert!(!may_use_console(&db, 9999));
    }

    #[test]
    fn tokens_do_not_repeat() {
        let a = new_token();
        assert_eq!(a.len(), 64);
        assert_ne!(a, new_token());
    }
}
