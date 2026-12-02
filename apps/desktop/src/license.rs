//! License activation against a local Zedko license server.
//!
//! This is a deliberately small prototype. It speaks plain HTTP to a server on
//! the shop's own machine (`http://127.0.0.1:8787` by default); there is no TLS
//! and no cloud account. The server is the authority on seats and revocation,
//! but the till checks the Ed25519 signature itself before trusting a token,
//! using the public key the server publishes at `/v1/public-key`.
//!
//! Selling is not gated yet. Activation is visible, testable and persistent,
//! but the point of this pass is to prove the exchange, not to lock a till.
//!
//! HTTP runs on a worker thread, like the firewall probe: the frame loop must
//! never block on a socket that may time out.

use std::io::Read;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Where a local test server listens by default.
pub const DEFAULT_SERVER: &str = "http://127.0.0.1:8787";

/// The window during which a till that cannot reach the server still accepts
/// its last token. The server refreshes inside the same window on `/v1/verify`.
/// One week: long enough for a bad connection, short enough that an expired
/// license has to be renewed promptly.
pub const GRACE_SECONDS: i64 = 7 * 24 * 60 * 60;

const ISSUER: &str = "zedko-license";
const AUDIENCE: &str = "pos";

/// The server's public key is compiled into the till. A fake server cannot
/// swap in its own key: activation is accepted only if the published key
/// matches this one. During local development this is the dev key from
/// `license/keys/dev-public.pem`; a release build replaces it with the
/// production key.
pub const PINNED_PUBLIC_KEY_PEM: &str = "-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEAzcR3Sg4jSEGNqTdEjFu4TqOuylG8wulv2fRC2gwgJ6s=\n-----END PUBLIC KEY-----\n";

/// The activation state persisted in `settings.json`.
///
/// The key is kept only because re-activating a machine needs it; the server
/// stores a hash, never the key itself. The one-time deactivation secret is
/// kept because it is the only way to release a seat, and it is shown once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LicenseConfig {
    pub server_url: String,
    pub license_key: String,
    pub machine_id: String,
    pub token: String,
    pub deactivate_secret: String,
    pub public_key_pem: String,
    /// Unix time of the last successful online check-in. Informational only:
    /// validity always comes from the signed token, never this writable field.
    pub last_check_in: i64,
    /// Set when the server definitively refused this activation as revoked.
    /// Persisted so a till that learns about a revocation keeps saying so after
    /// a restart, instead of falling back to the cached token's "Active".
    pub revoked_at: i64,
}

impl Default for LicenseConfig {
    fn default() -> Self {
        Self {
            server_url: DEFAULT_SERVER.to_owned(),
            license_key: String::new(),
            machine_id: String::new(),
            token: String::new(),
            deactivate_secret: String::new(),
            public_key_pem: String::new(),
            last_check_in: 0,
            revoked_at: 0,
        }
    }
}

/// What the Settings card reads each frame.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub detail: String,
    pub busy: bool,
    pub expiring_soon: bool,
    pub error: Option<String>,
    pub revoked: bool,
}

/// The claims the server signs. `aud` is a string in this API, not an array.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Claims {
    pub mid: String,
    pub aid: String,
    pub tier: String,
    pub seats: i64,
    pub lexp: Option<i64>,
    pub iss: String,
    pub aud: String,
    pub sub: String,
    pub iat: i64,
    pub exp: i64,
}

impl Claims {
    /// One line the card can show without knowing JWT internals.
    pub fn summary(&self) -> String {
        let tier = if self.tier.is_empty() {
            "standard"
        } else {
            &self.tier
        };
        format!(
            "{tier} · {} seat{}",
            self.seats,
            if self.seats == 1 { "" } else { "s" }
        )
    }

    /// The one-line description shown on the card, including whether the token
    /// is currently usable or only inside the offline grace window.
    pub fn describe(&self) -> String {
        format!("{} · {}", self.state(now_seconds()), self.summary())
    }

    /// How the token reads right now, including the offline grace window.
    pub fn state(&self, now: i64) -> &'static str {
        if self.exp > now {
            "Active"
        } else if self.exp + GRACE_SECONDS > now {
            "Offline grace"
        } else {
            "Expired"
        }
    }
}

pub fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// The hashed machine id the server expects: `MCH-XXXX-XXXX-XXXX-XXXX`.
///
/// Derived from the install's stable UUID in `meta`, so re-installing the app
/// on the same database does not change it and two shops never collide. Only
/// the first eight digest bytes are used; that is 32 bits of machine identity,
/// which is what the server's format holds.
pub fn machine_id(device_id: &str) -> String {
    let digest = Sha256::digest(device_id.as_bytes());
    let hex: String = digest[..8]
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect();
    format!(
        "MCH-{}-{}-{}-{}",
        &hex[0..4],
        &hex[4..8],
        &hex[8..12],
        &hex[12..16]
    )
}

/// Normalize an `http://` (local) or `https://` (Cloudflare/live) server URL.
pub fn base_url(server: &str) -> Result<String, String> {
    let trimmed = server.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| "Use an http:// or https:// address for the license server.".to_owned())?;
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() || authority.contains(['@', '?', '#', ' ']) {
        return Err("The license server address is not a valid host.".to_owned());
    }
    if let Some((host, port)) = authority.rsplit_once(':')
        && (host.is_empty() || port.parse::<u16>().is_err())
    {
        return Err("The license server port is not a number.".to_owned());
    }
    Ok(trimmed.to_owned())
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .build()
}

/// A server answer that must change the till's mind, against a failure that may
/// resolve later. Only the former may end the offline grace window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiError {
    Revoked,
    Transient(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Revoked => formatter.write_str("This activation is no longer valid."),
            Self::Transient(message) => formatter.write_str(message),
        }
    }
}

/** Read the worker's `error.code` so a revocation is never mistaken for an outage. */
fn api_error(status: u16, body: &str) -> ApiError {
    let json = serde_json::from_str::<serde_json::Value>(body).unwrap_or_default();
    let code = json["error"]["code"].as_str().unwrap_or_default();
    let message = json["error"]["message"].as_str().unwrap_or_default();
    if code == "revoked" {
        return ApiError::Revoked;
    }
    ApiError::Transient(if message.is_empty() {
        format!("The license server answered {status}.")
    } else {
        message.to_owned()
    })
}

fn send(base: &str, path: &str, body: Vec<u8>) -> Result<serde_json::Value, ApiError> {
    let url = format!("{base}{path}");
    match agent()
        .post(&url)
        .set("Content-Type", "application/json")
        .send_bytes(&body)
    {
        Ok(response) => serde_json::from_reader(response.into_reader()).map_err(|error| {
            ApiError::Transient(format!("The license server sent unreadable JSON: {error}"))
        }),
        Err(ureq::Error::Status(status, response)) => {
            let body = response.into_string().unwrap_or_default();
            Err(api_error(status, &body))
        }
        Err(error) => Err(ApiError::Transient(format!(
            "Could not reach the license server: {error}"
        ))),
    }
}

fn get(base: &str, path: &str) -> Result<Vec<u8>, String> {
    let url = format!("{base}{path}");
    match agent().get(&url).call() {
        Ok(response) => {
            let mut buf = Vec::new();
            response
                .into_reader()
                .read_to_end(&mut buf)
                .map_err(|error| format!("Could not read response from license server: {error}"))?;
            Ok(buf)
        }
        Err(ureq::Error::Status(status, _)) => {
            Err(format!("The license server answered {status}."))
        }
        Err(error) => Err(format!("Could not reach the license server: {error}")),
    }
}

fn b64decode(value: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|error| format!("A token part is not base64: {error}"))
}

/// The last 32 bytes of an SPKI PEM are the raw Ed25519 public key. The server
/// publishes exactly that shape; taking the tail keeps this client free of a
/// full ASN.1 parser.
fn public_key_bytes(pem: &str) -> Result<[u8; 32], String> {
    let payload: String = pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    let der = base64::engine::general_purpose::STANDARD
        .decode(payload.trim())
        .map_err(|error| format!("The published public key is not base64: {error}"))?;
    der.get(der.len().saturating_sub(32)..)
        .and_then(|tail| tail.try_into().ok())
        .ok_or_else(|| "The published public key is too short.".to_owned())
}

fn public_key(pem: &str) -> Result<VerifyingKey, String> {
    let raw = public_key_bytes(pem)?;
    VerifyingKey::from_bytes(&raw).map_err(|error| format!("Bad public key: {error}"))
}

/// A server that sends a different key is not this product's license server.
pub fn key_is_pinned(pem: &str) -> bool {
    match (
        public_key_bytes(pem),
        public_key_bytes(PINNED_PUBLIC_KEY_PEM),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Recheck the saved activation with no network at all, so an offline till
/// knows its own state from the signed token rather than a stale UI message.
pub fn status_from_config(config: &LicenseConfig) -> Status {
    if config.revoked_at > 0 {
        return Status {
            detail: "Revoked by the license server. Activate again if the shop has a new key."
                .to_owned(),
            error: None,
            expiring_soon: false,
            busy: false,
            revoked: true,
        };
    }
    if config.token.is_empty() {
        return Status {
            detail: "Not activated. Paste a license key and press Activate.".to_owned(),
            error: None,
            expiring_soon: false,
            busy: false,
            revoked: false,
        };
    }
    // The stored PEM is never trusted for verification: only the key compiled
    // into this binary can decide whether a token is genuine.
    match verify(&config.token, PINNED_PUBLIC_KEY_PEM, &config.machine_id) {
        Ok(claims) => {
            let mut detail = claims.describe();
            if config.last_check_in > 0 {
                let days = (now_seconds() - config.last_check_in) / 86_400;
                detail.push_str(&format!(
                    " · checked in {} ago",
                    if days <= 0 {
                        "today".to_owned()
                    } else {
                        format!("{days} day{}", if days == 1 { "" } else { "s" })
                    }
                ));
            }
            let now = now_seconds();
            let expiring_soon = claims
                .lexp
                .is_some_and(|expires| expires > now && expires - now <= 7 * 86_400);
            if let Some(expires) = claims.lexp {
                detail.push_str(&format!(" · license expires {}", unix_date(expires)));
            }
            Status {
                detail,
                error: None,
                expiring_soon,
                busy: false,
                revoked: false,
            }
        }
        Err(error) => Status {
            detail: "Saved activation could not be verified on this machine.".to_owned(),
            error: Some(error),
            expiring_soon: false,
            busy: false,
            revoked: false,
        },
    }
}

/// Apply a revocation the server confirmed. The token is what makes the till
/// say "Active", so it must go; the key stays so a reinstated license can be
/// activated again without retyping it.
pub fn mark_revoked(config: &mut LicenseConfig) {
    config.revoked_at = now_seconds();
    config.token.clear();
    config.deactivate_secret.clear();
    config.last_check_in = 0;
}

fn unix_date(seconds: i64) -> String {
    // A small civil-date conversion without a date crate; validity checks use
    // the numeric claim, this is only for the card.
    let days = seconds.div_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year, month, day)
}

/// Why a saved token cannot be used, with the two time-based cases kept apart
/// so the till can tell "renew" from "re-activate" without reading error text.
#[derive(Clone, Debug, PartialEq, Eq)]
enum VerifyError {
    Malformed(String),
    Expired,
    LicenseExpired,
}

impl From<String> for VerifyError {
    fn from(message: String) -> Self {
        Self::Malformed(message)
    }
}

impl std::fmt::Display for VerifyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(message) => formatter.write_str(message),
            Self::Expired => formatter.write_str("The activation token has expired."),
            Self::LicenseExpired => {
                formatter.write_str("This license has reached its expiry date.")
            }
        }
    }
}

fn verify_inner(token: &str, pem: &str, machine_id: &str) -> Result<Claims, VerifyError> {
    let mut parts = token.split('.');
    let (header, payload, signature) =
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(header), Some(payload), Some(signature), None) => (header, payload, signature),
            _ => return Err("The activation token is not a JWT.".to_owned().into()),
        };

    let header_json: serde_json::Value = serde_json::from_slice(&b64decode(header)?)
        .map_err(|error| format!("The token header is unreadable: {error}"))?;
    if header_json["alg"] != "EdDSA" {
        return Err("The activation token uses an unsupported signature."
            .to_owned()
            .into());
    }

    let signature = b64decode(signature)?;
    let signature = Signature::from_slice(&signature)
        .map_err(|error| format!("The token signature is malformed: {error}"))?;
    let signed = format!("{header}.{payload}");
    public_key(pem)?
        .verify(signed.as_bytes(), &signature)
        .map_err(|_| {
            VerifyError::Malformed("The activation token has a bad signature.".to_owned())
        })?;

    let claims: Claims = serde_json::from_slice(&b64decode(payload)?)
        .map_err(|error| format!("The token claims are unreadable: {error}"))?;
    let now = now_seconds();
    if claims.iss != ISSUER || claims.aud != AUDIENCE {
        return Err("The activation token is for another app.".to_owned().into());
    }
    if !machine_id.is_empty() && claims.mid != machine_id {
        return Err("The activation token belongs to another machine."
            .to_owned()
            .into());
    }
    if claims.iat > now + 60 || claims.exp + GRACE_SECONDS <= now {
        return Err(VerifyError::Expired);
    }
    if claims.lexp.is_some_and(|expires| expires <= now) {
        return Err(VerifyError::LicenseExpired);
    }
    Ok(claims)
}

/// Check the signature and the claims a local token carries.
///
/// This is offline: it neither asks the server nor writes anything. Revocation
/// still needs `/v1/verify`; the grace window is what bridges an offline shop.
pub fn verify(token: &str, pem: &str, machine_id: &str) -> Result<Claims, String> {
    verify_inner(token, pem, machine_id).map_err(|error| error.to_string())
}

/// Whether this till must stop working: a confirmed revocation, a license whose
/// paid period ended, or a token too old for the offline grace window. A shop
/// that has never been told about a revocation keeps its grace, by design.
pub fn license_locked(config: &LicenseConfig) -> bool {
    lock_reason(config).is_some()
}

/// The one-line reason for the lock screen.
pub fn lock_reason(config: &LicenseConfig) -> Option<&'static str> {
    if config.revoked_at > 0 {
        return Some("This license was revoked by the license server.");
    }
    if config.token.is_empty() {
        return None;
    }
    match verify_inner(&config.token, PINNED_PUBLIC_KEY_PEM, &config.machine_id) {
        Err(VerifyError::Expired) => Some(
            "The offline grace window has ended. Connect to the license server and check status.",
        ),
        Err(VerifyError::LicenseExpired) => {
            Some("This license has expired. Renew it and activate a new key.")
        }
        _ => None,
    }
}

/// Exchange a key for a token, checking the signature before accepting it.
pub fn activate(
    server: &str,
    key: &str,
    machine_id: &str,
) -> Result<(String, Option<String>, String, String), String> {
    let base = base_url(server)?;
    let pem = String::from_utf8(get(&base, "/v1/public-key")?)
        .map_err(|_| "The published public key is not UTF-8.".to_owned())?;
    if !key_is_pinned(&pem) {
        return Err(
            "This server's public key does not match the one built into the till.".to_owned(),
        );
    }
    let label = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Zedko POS".to_owned());
    let body = serde_json::json!({
        "license_key": key,
        "product": AUDIENCE,
        "machine_id": machine_id,
        "device_label": label,
    });
    let json = send(&base, "/v1/activate", body.to_string().into_bytes())
        .map_err(|error| error.to_string())?;
    let token = json["token"]
        .as_str()
        .ok_or_else(|| "The server did not return a token.".to_owned())?
        .to_owned();
    let claims = verify(&token, &pem, machine_id)?;
    let secret = json["deactivate_secret"].as_str().map(str::to_owned);
    Ok((token, secret, claims.describe(), pem))
}

/// Ask the server to revoke an activation. The secret is one-time: a replay
/// cannot free a seat a second time.
pub fn deactivate(server: &str, machine_id: &str, secret: &str) -> Result<(), String> {
    let base = base_url(server)?;
    let body = serde_json::json!({
        "machine_id": machine_id,
        "deactivate_secret": secret,
    });
    send(&base, "/v1/deactivate", body.to_string().into_bytes())
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Online refresh. The server accepts a token inside the grace window and
/// sends a fresh one; the till verifies that signature before storing it.
/// A confirmed revocation is distinct from an outage: only the former ends
/// the offline grace window.
pub fn refresh(
    server: &str,
    token: &str,
    _pem: &str,
    machine_id: &str,
) -> Result<(String, String), ApiError> {
    let base = base_url(server).map_err(ApiError::Transient)?;
    let body = serde_json::json!({ "token": token });
    let json = send(&base, "/v1/verify", body.to_string().into_bytes())?;
    let token = json["token"]
        .as_str()
        .ok_or_else(|| {
            ApiError::Transient("The server did not return a refreshed token.".to_owned())
        })?
        .to_owned();
    let claims = verify(&token, PINNED_PUBLIC_KEY_PEM, machine_id).map_err(ApiError::Transient)?;
    Ok((token, claims.describe()))
}

/// One blocking job handed to a worker.
pub enum Job {
    Activate {
        server: String,
        key: String,
        machine_id: String,
    },
    Refresh {
        server: String,
        token: String,
        pem: String,
        machine_id: String,
    },
    Deactivate {
        server: String,
        machine_id: String,
        secret: String,
    },
}

/// The result a worker sends back to the frame.
pub enum Done {
    Activated {
        token: String,
        secret: Option<String>,
        summary: String,
        pem: String,
    },
    Refreshed {
        token: String,
    },
    /// The server could not be reached. Not a failure: the saved token still
    /// decides validity, and the card must not cry wolf just because a till is
    /// offline by design.
    RefreshSkipped,
    /// The server confirmed the license was revoked. Unlike an outage this is
    /// final: the saved token must not keep the till looking active.
    Revoked,
    Deactivated,
    Failed {
        message: String,
    },
}

/// Runs activation calls off the UI thread and keeps their results until the
/// shell polls them. One worker per click, so a slow server cannot delay a
/// frame, and stale answers cannot overwrite a newer choice.
pub struct Service {
    tx: Sender<Done>,
    rx: Receiver<Done>,
    workers: usize,
}

impl Default for Service {
    fn default() -> Self {
        Self::new()
    }
}

impl Service {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx, rx, workers: 0 }
    }

    pub fn submit(&mut self, job: Job) {
        self.workers += 1;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let done = match job {
                Job::Activate {
                    server,
                    key,
                    machine_id,
                } => match activate(&server, &key, &machine_id) {
                    Ok((token, secret, summary, pem)) => Done::Activated {
                        token,
                        secret,
                        summary,
                        pem,
                    },
                    Err(message) => Done::Failed { message },
                },
                Job::Refresh {
                    server,
                    token,
                    pem,
                    machine_id,
                } => match refresh(&server, &token, &pem, &machine_id) {
                    Ok((token, _summary)) => Done::Refreshed { token },
                    Err(ApiError::Revoked) => Done::Revoked,
                    Err(ApiError::Transient(_)) => Done::RefreshSkipped,
                },
                Job::Deactivate {
                    server,
                    machine_id,
                    secret,
                } => match deactivate(&server, &machine_id, &secret) {
                    Ok(()) => Done::Deactivated,
                    Err(message) => Done::Failed { message },
                },
            };
            let _ = tx.send(done);
        });
    }

    pub fn poll(&mut self) -> Vec<Done> {
        let done: Vec<_> = self.rx.try_iter().collect();
        self.workers = self.workers.saturating_sub(done.len());
        done
    }

    pub fn busy(&self) -> bool {
        self.workers > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    use ed25519_dalek::{Signer, SigningKey};

    fn keypair() -> (SigningKey, String) {
        let signing = SigningKey::from_bytes(&[7u8; 32]);
        let verifying: [u8; 32] = signing.verifying_key().to_bytes();
        // The server's SPKI DER ends in the raw 32-byte key.
        let mut der = vec![
            0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
        ];
        der.extend_from_slice(&verifying);
        let pem = format!(
            "-----BEGIN PUBLIC KEY-----\n{}\n-----END PUBLIC KEY-----\n",
            STANDARD.encode(&der)
        );
        (signing, pem)
    }

    fn token(signing: &SigningKey, mid: &str, exp: i64) -> String {
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"EdDSA","typ":"JWT"}"#);
        let claims = serde_json::json!({
            "mid": mid,
            "aid": "activation-id",
            "tier": "standard",
            "seats": 2,
            "lexp": null,
            "iss": ISSUER,
            "aud": AUDIENCE,
            "sub": "license-hash",
            "iat": exp - 86400,
            "exp": exp,
        });
        let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
        let signed = format!("{header}.{payload}");
        let signature = URL_SAFE_NO_PAD.encode(signing.sign(signed.as_bytes()).to_bytes());
        format!("{signed}.{signature}")
    }

    #[test]
    fn machine_id_is_stable_and_has_the_expected_shape() {
        let id = machine_id("01998f2e-1a2b-7c3d-8e4f-5a6b7c8d9e0f");
        assert_eq!(id, machine_id("01998f2e-1a2b-7c3d-8e4f-5a6b7c8d9e0f"));
        assert!(id.starts_with("MCH-"));
        assert_eq!(id.len(), 23);
        assert_eq!(id.matches('-').count(), 4);
        assert_ne!(id, machine_id("another-install"));
    }

    #[test]
    fn a_signed_token_verifies_its_claims() {
        let (signing, pem) = keypair();
        let mid = machine_id("install-a");
        let token = token(&signing, &mid, now_seconds() + 3600);
        let claims = verify(&token, &pem, &mid).expect("signature and claims should verify");
        assert_eq!(claims.tier, "standard");
        assert_eq!(claims.state(now_seconds()), "Active");
        assert_eq!(claims.summary(), "standard · 2 seats");
    }

    #[test]
    fn a_token_for_another_machine_is_rejected() {
        let (signing, pem) = keypair();
        let token = token(&signing, &machine_id("install-b"), now_seconds() + 3600);
        assert!(verify(&token, &pem, &machine_id("install-a")).is_err());
    }

    #[test]
    fn an_expired_token_is_accepted_inside_grace_and_rejected_after() {
        let (signing, pem) = keypair();
        let mid = machine_id("install-a");
        let now = now_seconds();
        let inside = token(&signing, &mid, now - 60);
        let outside = token(&signing, &mid, now - GRACE_SECONDS - 60);
        assert_eq!(
            verify(&inside, &pem, &mid).expect("grace token").state(now),
            "Offline grace"
        );
        assert!(verify(&outside, &pem, &mid).is_err());
    }

    #[test]
    fn a_bad_signature_is_rejected() {
        let (signing, pem) = keypair();
        let other = SigningKey::from_bytes(&[9u8; 32]);
        let mid = machine_id("install-a");
        let forged = token(&other, &mid, now_seconds() + 3600);
        assert!(verify(&forged, &pem, &mid).is_err());
        // And the original still verifies, so the failure was the signature.
        assert!(verify(&token(&signing, &mid, now_seconds() + 3600), &pem, &mid).is_ok());
    }

    /// Run with a local license server seeded with the README's test key:
    ///
    /// ```sh
    /// cd ../license && bun run db:local && bun run dev -- --local
    /// # seed POS-STD-7K9A-4B2E-8911, then, back in pos/:
    /// cargo test --offline license::tests::live_server_round_trip -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "needs a local license server on 127.0.0.1:8787"]
    fn live_server_round_trip() {
        let device_id = "01998f2e-1a2b-7c3d-8e4f-5a6b7c8d9e0f";
        let mid = machine_id(device_id);
        let (token, secret, summary, pem) =
            activate(DEFAULT_SERVER, "POS-STD-7K9A-4B2E-8911", &mid)
                .expect("activation against the local server");
        assert!(verify(&token, &pem, &mid).is_ok());
        println!("activated: {summary}, machine {mid}");

        let (refreshed, _) = refresh(DEFAULT_SERVER, &token, &pem, &mid).expect("online refresh");
        assert_ne!(refreshed, token);
        assert!(verify(&refreshed, &pem, &mid).is_ok());

        deactivate(DEFAULT_SERVER, &mid, &secret.expect("one-time secret")).expect("deactivation");
        println!("seat released");
    }

    #[test]
    fn only_the_pinned_public_key_is_trusted() {
        assert!(key_is_pinned(PINNED_PUBLIC_KEY_PEM));
        let (_, other_pem) = keypair();
        assert!(!key_is_pinned(&other_pem));
        assert!(public_key(PINNED_PUBLIC_KEY_PEM).is_ok());
    }

    #[test]
    fn a_saved_activation_is_checked_offline_at_startup() {
        let empty = status_from_config(&LicenseConfig::default());
        assert!(empty.detail.contains("Not activated"));

        let (signing, pem) = keypair();
        let mid = machine_id("install-a");
        let config = LicenseConfig {
            token: token(&signing, &mid, now_seconds() + 3600),
            machine_id: mid.clone(),
            public_key_pem: pem,
            ..Default::default()
        };
        // The token is valid but signed by a different key, so startup must
        // refuse it even though the stored PEM claims it is fine.
        let status = status_from_config(&config);
        assert!(status.error.is_some());
        assert!(status.detail.contains("could not be verified"));
    }

    #[test]
    fn a_license_past_its_expiry_is_not_active() {
        let (signing, pem) = keypair();
        let mid = machine_id("install-a");
        // Re-sign a token whose license expiry is already past.
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"EdDSA","typ":"JWT"}"#);
        let claims = serde_json::json!({
            "mid": mid, "aid": "activation-id", "tier": "standard", "seats": 2,
            "lexp": now_seconds() - 10, "iss": ISSUER, "aud": AUDIENCE,
            "sub": "license-hash", "iat": now_seconds() - 60, "exp": now_seconds() + 3600,
        });
        let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
        let signed = format!("{header}.{payload}");
        let signature = URL_SAFE_NO_PAD.encode(signing.sign(signed.as_bytes()).to_bytes());
        let forged = format!("{signed}.{signature}");
        assert!(verify(&forged, &pem, &mid).is_err());
    }

    #[test]
    fn expiry_and_a_finished_grace_lock_the_till_for_different_reasons() {
        let (signing, pem) = keypair();
        let mid = machine_id("install-a");
        let now = now_seconds();

        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"EdDSA","typ":"JWT"}"#);
        let claims = serde_json::json!({
            "mid": mid, "aid": "activation-id", "tier": "standard", "seats": 2,
            "lexp": now - 10, "iss": ISSUER, "aud": AUDIENCE,
            "sub": "license-hash", "iat": now - 60, "exp": now + 3600,
        });
        let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
        let signed = format!("{header}.{payload}");
        let signature = URL_SAFE_NO_PAD.encode(signing.sign(signed.as_bytes()).to_bytes());
        let expired_license = format!("{signed}.{signature}");
        assert_eq!(
            verify_inner(&expired_license, &pem, &mid).unwrap_err(),
            VerifyError::LicenseExpired
        );

        let stale_token = token(&signing, &mid, now - GRACE_SECONDS - 60);
        assert_eq!(
            verify_inner(&stale_token, &pem, &mid).unwrap_err(),
            VerifyError::Expired
        );

        // A token inside grace is still usable: the till must not lock on an
        // ordinary offline day.
        let inside_grace = token(&signing, &mid, now - 60);
        assert!(verify_inner(&inside_grace, &pem, &mid).is_ok());
    }

    #[test]
    fn a_confirmed_revocation_locks_the_till() {
        let mut config = LicenseConfig::default();
        assert!(!license_locked(&config));
        mark_revoked(&mut config);
        assert!(license_locked(&config));
        assert_eq!(
            lock_reason(&config),
            Some("This license was revoked by the license server.")
        );
        // A token signed by another key is not proof of a revocation.
        let (signing, _) = keypair();
        let mid = machine_id("install-a");
        config.revoked_at = 0;
        config.token = token(&signing, &mid, now_seconds() + 3600);
        config.machine_id = mid;
        assert!(!license_locked(&config));
    }

    #[test]
    fn both_http_and_https_addresses_are_accepted() {
        assert_eq!(base_url(DEFAULT_SERVER).unwrap(), "http://127.0.0.1:8787");
        assert_eq!(
            base_url("http://192.168.1.5:9000/").unwrap(),
            "http://192.168.1.5:9000"
        );
        assert_eq!(
            base_url("https://license.example.com/").unwrap(),
            "https://license.example.com"
        );
        assert!(base_url("localhost:8787").is_err());
        assert!(base_url("http://").is_err());
    }

    #[test]
    fn only_a_confirmed_revocation_ends_the_grace_window() {
        let revoked = r#"{"ok":false,"error":{"code":"revoked","message":"This activation is no longer valid."}}"#;
        assert_eq!(api_error(403, revoked), ApiError::Revoked);
        // A different refusal, a broken server, and unreadable JSON are all
        // transient: an offline till keeps its saved token.
        assert!(matches!(
            api_error(401, r#"{"error":{"code":"invalid_token"}}"#),
            ApiError::Transient(_)
        ));
        assert!(matches!(api_error(500, "nope"), ApiError::Transient(_)));
        assert!(matches!(api_error(403, "not json"), ApiError::Transient(_)));
    }

    #[test]
    fn a_revoked_license_stays_revoked_after_a_restart() {
        let (signing, pem) = keypair();
        let mid = machine_id("install-a");
        let mut config = LicenseConfig {
            token: token(&signing, &mid, now_seconds() + 3600),
            machine_id: mid,
            public_key_pem: pem,
            license_key: "POS-STD-7K9A-4B2E-8911".to_owned(),
            deactivate_secret: "a-one-time-secret".to_owned(),
            last_check_in: now_seconds(),
            ..Default::default()
        };
        assert!(!status_from_config(&config).revoked);

        mark_revoked(&mut config);
        assert!(config.revoked_at > 0);
        assert!(config.token.is_empty());
        assert!(config.deactivate_secret.is_empty());
        // The key survives so a reinstated license needs no retyping.
        assert_eq!(config.license_key, "POS-STD-7K9A-4B2E-8911");

        let status = status_from_config(&config);
        assert!(status.revoked);
        assert!(status.detail.contains("Revoked"));
        // A fresh activation clears the flag; the old message cannot linger.
        config.revoked_at = 0;
        assert!(!status_from_config(&config).revoked);
    }
}
