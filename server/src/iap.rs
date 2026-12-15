//! Native mobile In-App Purchase verification for Apple App Store (StoreKit 2
//! JWS + App Store Server Notifications v2) and Google Play Billing (Android
//! Publisher Developer API v3).
//!
//! Both stores grant the exact same `entitlements` row as Stripe Web Checkout,
//! keyed by the user's email account — so buying on Web unlocks iOS/Android
//! and buying on iOS/Android unlocks Web and the other mobile platform.

use std::{
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use base64::{Engine as _, engine::general_purpose::{STANDARD as B64_STD, URL_SAFE_NO_PAD as B64_URL}};
use kings_cove_protocol::HOST_UNLOCK_PRODUCT_ID;
use ring::{rand::SystemRandom, signature};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::accounts::to_hex;

/// Official SHA-256 fingerprint of `Apple Root CA - G3` (ECDSA P-384, valid through 2039).
pub const APPLE_ROOT_CA_G3_SHA256: &str =
    "63343abfb89a6a03ebb57e9b3f5fa7be7c4f5c756f3017b3a8c488c3653e9179";

const GOOGLE_TOKEN_URI_DEFAULT: &str = "https://oauth2.googleapis.com/token";
const GOOGLE_PUBLISHER_SCOPE: &str = "https://www.googleapis.com/auth/androidpublisher";

/// Verified purchase details ready to record in [`crate::accounts::AccountStore`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedPurchase {
    pub provider: &'static str,
    pub provider_tx_id: String,
    pub amount_cents: Option<i64>,
    pub currency: Option<String>,
}

/// Server-side Apple StoreKit 2 configuration.
#[derive(Clone, Debug)]
pub struct AppleIapConfig {
    pub bundle_id: String,
    pub product_id: String,
    pub root_ca_sha256: String,
}

impl AppleIapConfig {
    pub fn from_env() -> Option<Self> {
        let enabled = env_non_empty("KC_APPLE_BUNDLE_ID")
            .or_else(|| env_truthy("KC_APPLE_IAP_ENABLED").then(|| "dev.kingscove.app".to_owned()))?;
        let product_id =
            env_non_empty("KC_IAP_PRODUCT_ID").unwrap_or_else(|| HOST_UNLOCK_PRODUCT_ID.to_owned());
        let root_ca_sha256 = env_non_empty("KC_APPLE_ROOT_CA_SHA256")
            .unwrap_or_else(|| APPLE_ROOT_CA_G3_SHA256.to_owned())
            .to_ascii_lowercase();
        Some(AppleIapConfig { bundle_id: enabled, product_id, root_ca_sha256 })
    }

    /// Verifies a StoreKit 2 `VerificationResult<Transaction>.jwsRepresentation`.
    pub fn verify_signed_transaction(&self, jws: &str) -> Result<VerifiedPurchase, String> {
        let payload_bytes = verify_apple_jws_chain(jws, &self.root_ca_sha256)?;
        let tx: AppleTransactionPayload = serde_json::from_slice(&payload_bytes)
            .map_err(|e| format!("Invalid Apple transaction payload: {e}"))?;

        if tx.bundle_id != self.bundle_id {
            return Err(format!("Apple receipt bundleId mismatch ({})", tx.bundle_id));
        }
        if tx.product_id != self.product_id {
            return Err(format!("Unexpected Apple productId ({})", tx.product_id));
        }
        if tx.revocation_date.is_some() {
            return Err("This Apple purchase has been refunded or revoked".to_owned());
        }
        let tx_id = tx
            .original_transaction_id
            .filter(|s| !s.trim().is_empty())
            .or(tx.transaction_id.filter(|s| !s.trim().is_empty()))
            .ok_or_else(|| "Apple transaction missing transactionId".to_owned())?;

        // StoreKit 2 `price` is in milliunits (e.g. 4990 = $4.99).
        let amount_cents = tx.price.map(|milli| milli / 10);
        let currency = tx.currency.map(|c| c.to_ascii_lowercase());

        Ok(VerifiedPurchase {
            provider: "apple",
            provider_tx_id: format!("apple:{tx_id}"),
            amount_cents,
            currency,
        })
    }

    /// Parses and verifies an Apple App Store Server Notifications v2 payload.
    pub fn parse_server_notification(&self, body: &[u8]) -> Result<Option<AppleWebhookEvent>, String> {
        #[derive(Deserialize)]
        struct Envelope {
            #[serde(rename = "signedPayload")]
            signed_payload: String,
        }
        let env: Envelope =
            serde_json::from_slice(body).map_err(|e| format!("Invalid Apple webhook JSON: {e}"))?;
        let outer_bytes = verify_apple_jws_chain(&env.signed_payload, &self.root_ca_sha256)?;
        let outer: Value =
            serde_json::from_slice(&outer_bytes).map_err(|e| format!("Invalid Apple webhook payload: {e}"))?;
        let kind = outer.get("notificationType").and_then(Value::as_str).unwrap_or("");
        match kind {
            "REFUND" | "REVOKE" => {
                let signed_tx = outer
                    .pointer("/data/signedTransactionInfo")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "Apple refund notification missing signedTransactionInfo".to_owned())?;
                let inner_bytes = verify_apple_jws_chain(signed_tx, &self.root_ca_sha256)?;
                let tx: AppleTransactionPayload = serde_json::from_slice(&inner_bytes)
                    .map_err(|e| format!("Invalid inner Apple transaction: {e}"))?;
                if tx.bundle_id != self.bundle_id {
                    return Err("Apple webhook bundleId mismatch".to_owned());
                }
                let tx_id = tx
                    .original_transaction_id
                    .or(tx.transaction_id)
                    .ok_or_else(|| "Apple refund transaction missing id".to_owned())?;
                Ok(Some(AppleWebhookEvent::Revoke { provider_tx_id: format!("apple:{tx_id}") }))
            }
            _ => Ok(None),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppleWebhookEvent {
    Revoke { provider_tx_id: String },
}

#[derive(Deserialize)]
struct AppleJwsHeader {
    alg: String,
    #[serde(default)]
    x5c: Vec<String>,
}

#[derive(Deserialize)]
struct AppleTransactionPayload {
    #[serde(rename = "bundleId")]
    bundle_id: String,
    #[serde(rename = "productId")]
    product_id: String,
    #[serde(rename = "originalTransactionId", default)]
    original_transaction_id: Option<String>,
    #[serde(rename = "transactionId", default)]
    transaction_id: Option<String>,
    #[serde(rename = "revocationDate", default)]
    revocation_date: Option<i64>,
    #[serde(default)]
    price: Option<i64>,
    #[serde(default)]
    currency: Option<String>,
}

/// Verifies a StoreKit 2 / App Store Server Notifications v2 JWS:
/// 1. `alg == "ES256"` and `x5c` has 2..=6 DER certificates.
/// 2. Root certificate SHA-256 matches `expected_root_sha256`.
/// 3. Each certificate in `x5c` is cryptographically signed by its issuer.
/// 4. The JWS ES256 signature over `header.payload` verifies under the leaf key.
pub fn verify_apple_jws_chain(jws: &str, expected_root_sha256: &str) -> Result<Vec<u8>, String> {
    let mut parts = jws.trim().split('.');
    let header_b64 = parts.next().ok_or_else(|| "Malformed JWS: missing header".to_owned())?;
    let payload_b64 = parts.next().ok_or_else(|| "Malformed JWS: missing payload".to_owned())?;
    let sig_b64 = parts.next().ok_or_else(|| "Malformed JWS: missing signature".to_owned())?;
    if parts.next().is_some() {
        return Err("Malformed JWS: unexpected extra segment".to_owned());
    }

    let header_bytes = B64_URL.decode(header_b64).map_err(|_| "Invalid JWS header base64".to_owned())?;
    let header: AppleJwsHeader =
        serde_json::from_slice(&header_bytes).map_err(|e| format!("Invalid JWS header JSON: {e}"))?;
    if header.alg != "ES256" {
        return Err(format!("Unsupported JWS algorithm: {}", header.alg));
    }
    if header.x5c.len() < 2 || header.x5c.len() > 6 {
        return Err("JWS missing valid x5c certificate chain".to_owned());
    }

    let mut ders = Vec::with_capacity(header.x5c.len());
    for (i, b64) in header.x5c.iter().enumerate() {
        let der = B64_STD
            .decode(b64.trim())
            .map_err(|_| format!("Invalid base64 in x5c certificate {i}"))?;
        ders.push(der);
    }

    // Anchor check: last certificate in chain must be the trusted Apple Root CA - G3.
    let root_der = ders.last().unwrap();
    let root_fp = to_hex(&Sha256::digest(root_der));
    if root_fp != expected_root_sha256 {
        return Err("Apple certificate chain does not anchor to trusted Apple Root CA".to_owned());
    }

    let mut certs = Vec::with_capacity(ders.len());
    for (i, der) in ders.iter().enumerate() {
        let parsed = parse_x509_cert(der).map_err(|e| format!("Invalid x5c certificate {i}: {e}"))?;
        certs.push(parsed);
    }

    // Verify certificate chain signatures (leaf -> intermediate -> ... -> root).
    for pair in certs.windows(2) {
        verify_x509_signature(&pair[0], &pair[1])?;
    }

    // Verify the JWS ES256 signature with the leaf certificate's P-256 public key.
    let leaf = &certs[0];
    if leaf.key_curve != EcCurve::P256 {
        return Err("Apple leaf certificate must use P-256 key for ES256".to_owned());
    }
    let sig_bytes = B64_URL.decode(sig_b64).map_err(|_| "Invalid JWS signature base64".to_owned())?;
    let signing_input = format!("{header_b64}.{payload_b64}");
    let leaf_pub = signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, &leaf.public_key);
    leaf_pub
        .verify(signing_input.as_bytes(), &sig_bytes)
        .map_err(|_| "Apple JWS signature verification failed".to_owned())?;

    B64_URL.decode(payload_b64).map_err(|_| "Invalid JWS payload base64".to_owned())
}

// ----- Google Play Developer API v3 -----

struct CachedAccessToken {
    token: String,
    expires_at_secs: u64,
}

/// Server-side Google Play Billing verification configuration.
pub struct GooglePlayConfig {
    pub package_name: String,
    pub product_id: String,
    client_email: String,
    token_uri: String,
    private_key_pkcs8: Vec<u8>,
    token_cache: Mutex<Option<CachedAccessToken>>,
}

impl std::fmt::Debug for GooglePlayConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GooglePlayConfig")
            .field("package_name", &self.package_name)
            .field("product_id", &self.product_id)
            .field("client_email", &self.client_email)
            .finish()
    }
}

#[derive(Deserialize)]
struct GoogleServiceAccount {
    client_email: String,
    private_key: String,
    #[serde(default)]
    token_uri: Option<String>,
}

impl GooglePlayConfig {
    pub fn from_env() -> Option<Self> {
        let json_str = env_non_empty("KC_GOOGLE_PLAY_SERVICE_ACCOUNT_JSON").or_else(|| {
            let path = env_non_empty("KC_GOOGLE_PLAY_SERVICE_ACCOUNT_FILE")?;
            std::fs::read_to_string(path).ok()
        })?;
        let package_name = env_non_empty("KC_GOOGLE_PLAY_PACKAGE_NAME")
            .unwrap_or_else(|| "dev.kingscove.app".to_owned());
        let product_id =
            env_non_empty("KC_IAP_PRODUCT_ID").unwrap_or_else(|| HOST_UNLOCK_PRODUCT_ID.to_owned());
        match Self::from_service_account_json(&json_str, package_name, product_id) {
            Ok(cfg) => Some(cfg),
            Err(e) => {
                eprintln!("warning: invalid Google Play service account config: {e}");
                None
            }
        }
    }

    pub fn from_service_account_json(
        json_str: &str,
        package_name: String,
        product_id: String,
    ) -> Result<Self, String> {
        let sa: GoogleServiceAccount =
            serde_json::from_str(json_str).map_err(|e| format!("parse service account JSON: {e}"))?;
        let pkcs8 = decode_pem_block(&sa.private_key, "PRIVATE KEY")?;
        // Validate the key parses as PKCS#8 RSA right away.
        let _ = signature::RsaKeyPair::from_pkcs8(&pkcs8)
            .map_err(|_| "Google service account private_key is not valid PKCS#8 RSA".to_owned())?;
        Ok(GooglePlayConfig {
            package_name,
            product_id,
            client_email: sa.client_email,
            token_uri: sa.token_uri.unwrap_or_else(|| GOOGLE_TOKEN_URI_DEFAULT.to_owned()),
            private_key_pkcs8: pkcs8,
            token_cache: Mutex::new(None),
        })
    }

    /// Mints a short-lived RS256 JWT assertion for Google OAuth2 service-account auth.
    pub fn build_oauth_jwt(&self, now_secs: u64) -> Result<String, String> {
        let header_b64 = B64_URL.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let claims = serde_json::json!({
            "iss": self.client_email,
            "scope": GOOGLE_PUBLISHER_SCOPE,
            "aud": self.token_uri,
            "iat": now_secs,
            "exp": now_secs + 3600,
        });
        let claims_b64 = B64_URL.encode(claims.to_string().as_bytes());
        let signing_input = format!("{header_b64}.{claims_b64}");

        let key_pair = signature::RsaKeyPair::from_pkcs8(&self.private_key_pkcs8)
            .map_err(|_| "Invalid Google RSA private key".to_owned())?;
        let rng = SystemRandom::new();
        let mut sig = vec![0u8; key_pair.public().modulus_len()];
        key_pair
            .sign(&signature::RSA_PKCS1_SHA256, &rng, signing_input.as_bytes(), &mut sig)
            .map_err(|_| "Failed to sign Google OAuth JWT".to_owned())?;
        Ok(format!("{signing_input}.{}", B64_URL.encode(&sig)))
    }

    fn access_token(&self) -> Result<String, String> {
        let now_secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        if let Ok(guard) = self.token_cache.lock()
            && let Some(cached) = guard.as_ref()
            && now_secs + 60 < cached.expires_at_secs
        {
            return Ok(cached.token.clone());
        }
        let assertion = self.build_oauth_jwt(now_secs)?;
        let mut resp = ureq::post(&self.token_uri)
            .send_form([
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", assertion.as_str()),
            ])
            .map_err(|e| format!("Google OAuth token request failed: {e}"))?;
        let text = resp.body_mut().read_to_string().map_err(|e| format!("Read Google OAuth response: {e}"))?;
        let parsed: Value = serde_json::from_str(&text).map_err(|e| format!("Parse Google OAuth response: {e}"))?;
        let token = parsed
            .get("access_token")
            .and_then(Value::as_str)
            .ok_or_else(|| "Google OAuth response missing access_token".to_owned())?
            .to_owned();
        let expires_in = parsed.get("expires_in").and_then(Value::as_u64).unwrap_or(3600);
        if let Ok(mut guard) = self.token_cache.lock() {
            *guard = Some(CachedAccessToken { token: token.clone(), expires_at_secs: now_secs + expires_in });
        }
        Ok(token)
    }

    /// Verifies a Google Play non-consumable product purchase and acknowledges
    /// it if not yet acknowledged (preventing Google's 3-day auto-refund).
    pub fn verify_and_acknowledge(
        &self,
        purchase_token: &str,
        product_id: &str,
    ) -> Result<VerifiedPurchase, String> {
        let token_trimmed = purchase_token.trim();
        if token_trimmed.is_empty() {
            return Err("Missing Google Play purchase token".to_owned());
        }
        if product_id != self.product_id {
            return Err(format!("Unexpected Google Play productId ({product_id})"));
        }
        let bearer = self.access_token()?;
        let base_url = format!(
            "https://androidpublisher.googleapis.com/androidpublisher/v3/applications/{}/purchases/products/{}/tokens/{}",
            percent_encode(&self.package_name),
            percent_encode(product_id),
            percent_encode(token_trimmed),
        );
        let mut resp = ureq::get(&base_url)
            .header("Authorization", &format!("Bearer {bearer}"))
            .call()
            .map_err(|e| format!("Google Play verification request failed: {e}"))?;
        let body = resp.body_mut().read_to_string().map_err(|e| format!("Read Google Play response: {e}"))?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| format!("Parse Google Play response: {e}"))?;

        let purchase_state = parsed.get("purchaseState").and_then(Value::as_i64).unwrap_or(-1);
        if purchase_state != 0 {
            return Err(match purchase_state {
                1 => "This Google Play purchase was canceled".to_owned(),
                2 => "This Google Play purchase is still pending".to_owned(),
                _ => "Google Play purchase is not completed".to_owned(),
            });
        }

        // Acknowledge on Google Play if not already acknowledged (state 0 = yet to be acknowledged).
        let ack_state = parsed.get("acknowledgementState").and_then(Value::as_i64).unwrap_or(0);
        if ack_state == 0 {
            let ack_url = format!("{base_url}:acknowledge");
            ureq::post(&ack_url)
                .header("Authorization", &format!("Bearer {bearer}"))
                .header("Content-Type", "application/json")
                .send("{}")
                .map_err(|e| format!("Failed to acknowledge Google Play purchase: {e}"))?;
        }

        let order_id = parsed
            .get("orderId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let tx_key = order_id.unwrap_or_else(|| to_hex(&Sha256::digest(token_trimmed.as_bytes())));

        Ok(VerifiedPurchase {
            provider: "google",
            provider_tx_id: format!("google:{tx_key}"),
            amount_cents: None,
            currency: None,
        })
    }
}

// ----- Minimal X.509 DER Parser for Apple StoreKit 2 ECDSA Chains -----

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum EcCurve {
    P256,
    P384,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum EcSigAlg {
    EcdsaSha256,
    EcdsaSha384,
}

struct ParsedX509<'a> {
    tbs_der: &'a [u8],
    sig_alg: EcSigAlg,
    sig_der: &'a [u8],
    key_curve: EcCurve,
    public_key: &'a [u8],
}

// OIDs in DER content bytes (without tag/length):
// 1.2.840.10045.4.3.2 (ecdsa-with-SHA256)
const OID_ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
// 1.2.840.10045.4.3.3 (ecdsa-with-SHA384)
const OID_ECDSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x03];
// 1.2.840.10045.2.1 (id-ecPublicKey)
const OID_EC_PUBLIC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
// 1.2.840.10045.3.1.7 (prime256v1 / P-256)
const OID_PRIME256V1: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
// 1.3.132.0.34 (secp384r1 / P-384)
const OID_SECP384R1: &[u8] = &[0x2b, 0x81, 0x04, 0x00, 0x22];

fn verify_x509_signature(child: &ParsedX509<'_>, issuer: &ParsedX509<'_>) -> Result<(), String> {
    let alg: &'static dyn signature::VerificationAlgorithm = match (issuer.key_curve, child.sig_alg) {
        (EcCurve::P256, EcSigAlg::EcdsaSha256) => &signature::ECDSA_P256_SHA256_ASN1,
        (EcCurve::P384, EcSigAlg::EcdsaSha384) => &signature::ECDSA_P384_SHA384_ASN1,
        (EcCurve::P256, EcSigAlg::EcdsaSha384) => &signature::ECDSA_P256_SHA384_ASN1,
        (EcCurve::P384, EcSigAlg::EcdsaSha256) => &signature::ECDSA_P384_SHA256_ASN1,
    };
    let pub_key = signature::UnparsedPublicKey::new(alg, issuer.public_key);
    pub_key
        .verify(child.tbs_der, child.sig_der)
        .map_err(|_| "Apple x5c certificate chain signature check failed".to_owned())
}

fn parse_x509_cert(der: &[u8]) -> Result<ParsedX509<'_>, String> {
    let (cert_body, rest) = read_tlv(der, 0x30)?;
    if !rest.is_empty() {
        return Err("trailing bytes after certificate".to_owned());
    }
    // 1. tbsCertificate (keep full TLV bytes for signature verification)
    let (tbs_tlv, after_tbs) = read_tlv_raw(cert_body, 0x30)?;
    let (tbs_body, _) = read_tlv(tbs_tlv, 0x30)?;

    // 2. signatureAlgorithm
    let (sig_alg_body, after_alg) = read_tlv(after_tbs, 0x30)?;
    let (sig_alg_oid, _) = read_tlv(sig_alg_body, 0x06)?;
    let sig_alg = match sig_alg_oid {
        OID_ECDSA_SHA256 => EcSigAlg::EcdsaSha256,
        OID_ECDSA_SHA384 => EcSigAlg::EcdsaSha384,
        _ => return Err("unsupported certificate signature algorithm".to_owned()),
    };

    // 3. signatureValue (BIT STRING, first byte is unused-bits count = 0)
    let (sig_bits, _) = read_tlv(after_alg, 0x03)?;
    if sig_bits.is_empty() || sig_bits[0] != 0 {
        return Err("invalid certificate signature bit string".to_owned());
    }
    let sig_der = &sig_bits[1..];

    // Inside tbsCertificate:
    // [0] EXPLICIT version (optional), serialNumber, signature, issuer, validity, subject, subjectPublicKeyInfo
    let mut cursor = tbs_body;
    if cursor.first() == Some(&0xa0) {
        let (_, next) = read_tlv(cursor, 0xa0)?;
        cursor = next;
    }
    let (_, cursor) = read_tlv(cursor, 0x02)?; // serialNumber
    let (_, cursor) = read_tlv(cursor, 0x30)?; // signature
    let (_, cursor) = read_tlv(cursor, 0x30)?; // issuer
    let (_, cursor) = read_tlv(cursor, 0x30)?; // validity
    let (_, cursor) = read_tlv(cursor, 0x30)?; // subject
    let (spki_body, _) = read_tlv(cursor, 0x30)?; // subjectPublicKeyInfo

    let (alg_id_body, after_alg_id) = read_tlv(spki_body, 0x30)?;
    let (key_oid, curve_rest) = read_tlv(alg_id_body, 0x06)?;
    if key_oid != OID_EC_PUBLIC_KEY {
        return Err("certificate public key is not EC".to_owned());
    }
    let (curve_oid, _) = read_tlv(curve_rest, 0x06)?;
    let key_curve = match curve_oid {
        OID_PRIME256V1 => EcCurve::P256,
        OID_SECP384R1 => EcCurve::P384,
        _ => return Err("unsupported EC curve in certificate".to_owned()),
    };
    let (pk_bits, _) = read_tlv(after_alg_id, 0x03)?;
    if pk_bits.is_empty() || pk_bits[0] != 0 {
        return Err("invalid public key bit string".to_owned());
    }

    Ok(ParsedX509 { tbs_der: tbs_tlv, sig_alg, sig_der, key_curve, public_key: &pk_bits[1..] })
}

fn read_tlv_raw(input: &[u8], expected_tag: u8) -> Result<(&[u8], &[u8]), String> {
    let (&tag, rest) = input.split_first().ok_or_else(|| "unexpected EOF in DER".to_owned())?;
    if tag != expected_tag {
        return Err(format!("expected DER tag 0x{expected_tag:02x}, got 0x{tag:02x}"));
    }
    let (len, header_len) = read_der_len(rest)?;
    let total = 1 + header_len + len;
    if input.len() < total {
        return Err("truncated DER element".to_owned());
    }
    Ok((&input[..total], &input[total..]))
}

fn read_tlv(input: &[u8], expected_tag: u8) -> Result<(&[u8], &[u8]), String> {
    let (&tag, rest) = input.split_first().ok_or_else(|| "unexpected EOF in DER".to_owned())?;
    if tag != expected_tag {
        return Err(format!("expected DER tag 0x{expected_tag:02x}, got 0x{tag:02x}"));
    }
    let (len, header_len) = read_der_len(rest)?;
    let value_start = header_len;
    let value_end = value_start + len;
    if rest.len() < value_end {
        return Err("truncated DER element".to_owned());
    }
    Ok((&rest[value_start..value_end], &rest[value_end..]))
}

fn read_der_len(input: &[u8]) -> Result<(usize, usize), String> {
    let (&first, rest) = input.split_first().ok_or_else(|| "unexpected EOF reading DER length".to_owned())?;
    if first < 0x80 {
        return Ok((first as usize, 1));
    }
    let num_bytes = (first & 0x7f) as usize;
    if num_bytes == 0 || num_bytes > 4 || rest.len() < num_bytes {
        return Err("invalid DER length encoding".to_owned());
    }
    let mut len = 0usize;
    for &b in &rest[..num_bytes] {
        len = (len << 8) | (b as usize);
    }
    Ok((len, 1 + num_bytes))
}

fn decode_pem_block(pem: &str, label: &str) -> Result<Vec<u8>, String> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let start = pem.find(&begin).ok_or_else(|| format!("missing {begin}"))? + begin.len();
    let finish = pem[start..].find(&end).ok_or_else(|| format!("missing {end}"))? + start;
    let clean: String = pem[start..finish].chars().filter(|c| !c.is_whitespace()).collect();
    B64_STD.decode(&clean).map_err(|e| format!("decode PEM base64: {e}"))
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn env_non_empty(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn env_truthy(name: &str) -> bool {
    matches!(
        std::env::var(name).ok().as_deref().map(str::trim),
        Some("1" | "true" | "TRUE" | "yes" | "YES")
    )
}

#[cfg(test)]
mod tests {
    use ring::{
        rand::SystemRandom,
        signature::{ECDSA_P256_SHA256_ASN1_SIGNING, ECDSA_P256_SHA256_FIXED_SIGNING, ECDSA_P384_SHA384_ASN1_SIGNING, EcdsaKeyPair, KeyPair},
    };

    use super::*;

    fn der_tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        if content.len() < 0x80 {
            out.push(content.len() as u8);
        } else if content.len() < 0x100 {
            out.push(0x81);
            out.push(content.len() as u8);
        } else {
            out.push(0x82);
            out.push((content.len() >> 8) as u8);
            out.push((content.len() & 0xff) as u8);
        }
        out.extend_from_slice(content);
        out
    }

    fn der_seq(parts: &[Vec<u8>]) -> Vec<u8> {
        let mut body = Vec::new();
        for p in parts {
            body.extend_from_slice(p);
        }
        der_tlv(0x30, &body)
    }

    fn der_bit_string(bytes: &[u8]) -> Vec<u8> {
        let mut content = Vec::with_capacity(bytes.len() + 1);
        content.push(0);
        content.extend_from_slice(bytes);
        der_tlv(0x03, &content)
    }

    fn make_test_cert(
        subject_pub: &[u8],
        subject_curve_oid: &[u8],
        issuer_key: &EcdsaKeyPair,
        sig_alg_oid: &[u8],
    ) -> Vec<u8> {
        let rng = SystemRandom::new();
        let version = der_tlv(0xa0, &der_tlv(0x02, &[2]));
        let serial = der_tlv(0x02, &[1]);
        let sig_alg = der_seq(&[der_tlv(0x06, sig_alg_oid)]);
        let name = der_seq(&[]);
        let validity = der_seq(&[]);
        let spki = der_seq(&[
            der_seq(&[der_tlv(0x06, OID_EC_PUBLIC_KEY), der_tlv(0x06, subject_curve_oid)]),
            der_bit_string(subject_pub),
        ]);
        let tbs = der_seq(&[version, serial, sig_alg.clone(), name.clone(), validity, name, spki]);
        let sig = issuer_key.sign(&rng, &tbs).unwrap();
        der_seq(&[tbs, sig_alg, der_bit_string(sig.as_ref())])
    }

    fn build_signed_jws(
        payload: &Value,
        leaf_key: &EcdsaKeyPair,
        chain_der: &[Vec<u8>],
    ) -> String {
        let x5c: Vec<String> = chain_der.iter().map(|d| B64_STD.encode(d)).collect();
        let header = serde_json::json!({ "alg": "ES256", "x5c": x5c });
        let h_b64 = B64_URL.encode(header.to_string().as_bytes());
        let p_b64 = B64_URL.encode(payload.to_string().as_bytes());
        let signing_input = format!("{h_b64}.{p_b64}");
        let rng = SystemRandom::new();
        let sig = leaf_key.sign(&rng, signing_input.as_bytes()).unwrap();
        format!("{signing_input}.{}", B64_URL.encode(sig.as_ref()))
    }

    fn make_test_chain() -> (EcdsaKeyPair, Vec<Vec<u8>>, String) {
        let rng = SystemRandom::new();
        let root_pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P384_SHA384_ASN1_SIGNING, &rng).unwrap();
        let root_key =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P384_SHA384_ASN1_SIGNING, root_pkcs8.as_ref(), &rng).unwrap();

        let inter_pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
        let inter_key =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, inter_pkcs8.as_ref(), &rng).unwrap();

        let leaf_pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let leaf_key =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, leaf_pkcs8.as_ref(), &rng).unwrap();

        let root_cert = make_test_cert(root_key.public_key().as_ref(), OID_SECP384R1, &root_key, OID_ECDSA_SHA384);
        let inter_cert =
            make_test_cert(inter_key.public_key().as_ref(), OID_PRIME256V1, &root_key, OID_ECDSA_SHA384);
        let leaf_cert = make_test_cert(leaf_key.public_key().as_ref(), OID_PRIME256V1, &inter_key, OID_ECDSA_SHA256);

        let root_fp = to_hex(&Sha256::digest(&root_cert));
        (leaf_key, vec![leaf_cert, inter_cert, root_cert], root_fp)
    }

    #[test]
    fn apple_storekit2_jws_verifies_valid_chain_and_rejects_tampering_or_wrong_claims() {
        let (leaf_key, chain, root_fp) = make_test_chain();
        let cfg = AppleIapConfig {
            bundle_id: "dev.kingscove.app".to_owned(),
            product_id: HOST_UNLOCK_PRODUCT_ID.to_owned(),
            root_ca_sha256: root_fp,
        };

        let valid_payload = serde_json::json!({
            "bundleId": "dev.kingscove.app",
            "productId": HOST_UNLOCK_PRODUCT_ID,
            "originalTransactionId": "1000000999888777",
            "transactionId": "1000000999888777",
            "price": 4990,
            "currency": "USD",
            "environment": "Production"
        });
        let jws = build_signed_jws(&valid_payload, &leaf_key, &chain);
        let verified = cfg.verify_signed_transaction(&jws).expect("valid StoreKit 2 JWS should verify");
        assert_eq!(verified.provider, "apple");
        assert_eq!(verified.provider_tx_id, "apple:1000000999888777");
        assert_eq!(verified.amount_cents, Some(499));
        assert_eq!(verified.currency.as_deref(), Some("usd"));

        // Tampered payload fails signature check.
        let mut parts: Vec<&str> = jws.split('.').collect();
        let tampered_payload = B64_URL.encode(br#"{"bundleId":"dev.kingscove.app","productId":"dev.kingscove.app.host_unlock","originalTransactionId":"forged"}"#);
        parts[1] = &tampered_payload;
        assert!(cfg.verify_signed_transaction(&parts.join(".")).is_err());

        // Untrusted root fails.
        let wrong_root = AppleIapConfig { root_ca_sha256: "00".repeat(32), ..cfg.clone() };
        assert!(wrong_root.verify_signed_transaction(&jws).is_err());

        // Revoked transaction fails.
        let revoked_payload = serde_json::json!({
            "bundleId": "dev.kingscove.app",
            "productId": HOST_UNLOCK_PRODUCT_ID,
            "originalTransactionId": "1000000999888777",
            "revocationDate": 1700000000000_i64
        });
        let revoked_jws = build_signed_jws(&revoked_payload, &leaf_key, &chain);
        assert!(cfg.verify_signed_transaction(&revoked_jws).is_err());

        // Wrong bundleId fails.
        let wrong_bundle = serde_json::json!({
            "bundleId": "com.other.app",
            "productId": HOST_UNLOCK_PRODUCT_ID,
            "originalTransactionId": "1000000999888777"
        });
        let wrong_bundle_jws = build_signed_jws(&wrong_bundle, &leaf_key, &chain);
        assert!(cfg.verify_signed_transaction(&wrong_bundle_jws).is_err());

        // Refund notification v2 webhook parses and verifies inner + outer JWS.
        let outer_payload = serde_json::json!({
            "notificationType": "REFUND",
            "data": { "signedTransactionInfo": jws }
        });
        let outer_jws = build_signed_jws(&outer_payload, &leaf_key, &chain);
        let body = serde_json::json!({ "signedPayload": outer_jws }).to_string();
        let ev = cfg.parse_server_notification(body.as_bytes()).unwrap();
        assert_eq!(
            ev,
            Some(AppleWebhookEvent::Revoke { provider_tx_id: "apple:1000000999888777".to_owned() })
        );
    }
}
