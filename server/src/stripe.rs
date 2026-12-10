//! Stripe Checkout session creation and signed webhook verification.

use hmac::{Hmac, KeyInit, Mac};
use serde_json::Value;
use sha2::Sha256;

use crate::accounts::{ct_eq, to_hex};

type HmacSha256 = Hmac<Sha256>;

/// Maximum age/skew tolerated on a Stripe webhook signature timestamp (5 min).
pub const WEBHOOK_TOLERANCE_SECS: u64 = 300;

#[derive(Clone, Debug)]
pub struct StripeConfig {
    pub secret_key: String,
    pub price_id: String,
    pub webhook_secret: Option<String>,
}

impl StripeConfig {
    pub fn from_env() -> Option<Self> {
        let secret_key =
            std::env::var("KC_STRIPE_SECRET_KEY").ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())?;
        let price_id =
            std::env::var("KC_STRIPE_PRICE_ID").ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())?;
        let webhook_secret =
            std::env::var("KC_STRIPE_WEBHOOK_SECRET").ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        Some(StripeConfig { secret_key, price_id, webhook_secret })
    }

    pub fn create_self_checkout(
        &self,
        buyer_user_id: &str,
        buyer_email: &str,
        return_url: &str,
    ) -> Result<String, String> {
        let success_url = append_query(return_url, "checkout", "self");
        let cancel_url = append_query(return_url, "checkout", "cancel");
        let form = vec![
            ("mode", "payment".to_owned()),
            ("line_items[0][price]", self.price_id.clone()),
            ("line_items[0][quantity]", "1".to_owned()),
            ("customer_email", buyer_email.to_owned()),
            ("success_url", success_url),
            ("cancel_url", cancel_url),
            ("metadata[kind]", "self".to_owned()),
            ("metadata[buyer_user_id]", buyer_user_id.to_owned()),
            ("payment_intent_data[metadata][kind]", "self".to_owned()),
            ("payment_intent_data[metadata][buyer_user_id]", buyer_user_id.to_owned()),
        ];
        self.post_checkout_session(form)
    }

    pub fn create_gift_checkout(
        &self,
        buyer_user_id: &str,
        buyer_email: &str,
        recipient_email: &str,
        message: Option<&str>,
        return_url: &str,
    ) -> Result<String, String> {
        let success_url = append_query(return_url, "checkout", "gift");
        let cancel_url = append_query(return_url, "checkout", "cancel");
        let mut form = vec![
            ("mode", "payment".to_owned()),
            ("line_items[0][price]", self.price_id.clone()),
            ("line_items[0][quantity]", "1".to_owned()),
            ("customer_email", buyer_email.to_owned()),
            ("success_url", success_url),
            ("cancel_url", cancel_url),
            ("metadata[kind]", "gift".to_owned()),
            ("metadata[buyer_user_id]", buyer_user_id.to_owned()),
            ("metadata[recipient_email]", recipient_email.to_owned()),
            ("payment_intent_data[metadata][kind]", "gift".to_owned()),
            ("payment_intent_data[metadata][buyer_user_id]", buyer_user_id.to_owned()),
            ("payment_intent_data[metadata][recipient_email]", recipient_email.to_owned()),
            (
                "custom_text[submit][message]",
                format!("Gifting King's Cove hosting access to {recipient_email}."),
            ),
        ];
        if let Some(msg) = message {
            form.push(("metadata[message]", msg.to_owned()));
        }
        self.post_checkout_session(form)
    }

    fn post_checkout_session(&self, form: Vec<(&str, String)>) -> Result<String, String> {
        let pairs: Vec<(&str, &str)> = form.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let mut response = ureq::post("https://api.stripe.com/v1/checkout/sessions")
            .header("Authorization", &format!("Bearer {}", self.secret_key))
            .send_form(pairs)
            .map_err(|e| format!("Stripe checkout error: {e}"))?;
        let text = response.body_mut().read_to_string().map_err(|e| format!("Read Stripe response: {e}"))?;
        let parsed: Value = serde_json::from_str(&text).map_err(|e| format!("Parse Stripe response: {e}"))?;
        parsed
            .get("url")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| "Stripe response missing checkout URL".to_owned())
    }
}

/// Sanitize a client-provided return URL (allowing only http/https) and add a
/// query parameter without duplicating existing query strings.
pub fn safe_return_url(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    let candidate = if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        trimmed
    } else {
        fallback
    };
    candidate.split(['?', '#']).next().unwrap_or(fallback).to_owned()
}

fn append_query(base: &str, key: &str, value: &str) -> String {
    let clean = base.split(['?', '#']).next().unwrap_or(base);
    format!("{clean}?{key}={value}")
}

/// Verifies a `Stripe-Signature` header (`t=<ts>,v1=<hex>`) against `payload`.
pub fn verify_webhook_signature(
    secret: &str,
    sig_header: &str,
    payload: &[u8],
    now_secs: u64,
) -> Result<(), String> {
    let mut timestamp: Option<u64> = None;
    let mut signatures: Vec<&str> = Vec::new();
    for part in sig_header.split(',') {
        let Some((k, v)) = part.trim().split_once('=') else {
            continue;
        };
        match k.trim() {
            "t" => timestamp = v.trim().parse().ok(),
            "v1" => signatures.push(v.trim()),
            _ => {}
        }
    }
    let ts = timestamp.ok_or_else(|| "Missing Stripe webhook timestamp".to_owned())?;
    if signatures.is_empty() {
        return Err("Missing Stripe webhook v1 signature".to_owned());
    }
    if now_secs.abs_diff(ts) > WEBHOOK_TOLERANCE_SECS {
        return Err("Stripe webhook timestamp outside tolerance".to_owned());
    }

    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).map_err(|_| "Invalid webhook secret".to_owned())?;
    mac.update(ts.to_string().as_bytes());
    mac.update(b".");
    mac.update(payload);
    let expected = to_hex(&mac.finalize().into_bytes());

    if signatures.iter().any(|sig| ct_eq(sig, &expected)) {
        Ok(())
    } else {
        Err("Invalid Stripe webhook signature".to_owned())
    }
}

/// The subset of Stripe webhook events King's Cove acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StripeEvent {
    SelfCheckoutCompleted {
        tx_id: String,
        buyer_user_id: String,
        amount_cents: Option<i64>,
        currency: Option<String>,
    },
    GiftCheckoutCompleted {
        tx_id: String,
        buyer_user_id: String,
        recipient_email: String,
        message: Option<String>,
        amount_cents: Option<i64>,
        currency: Option<String>,
    },
    ChargeRefunded {
        tx_id: String,
    },
    Ignored,
}

pub fn parse_webhook_event(payload: &[u8]) -> Result<StripeEvent, String> {
    let event: Value = serde_json::from_slice(payload).map_err(|e| format!("Invalid webhook JSON: {e}"))?;
    let event_type = event.get("type").and_then(Value::as_str).unwrap_or("");
    let obj = &event["data"]["object"];

    match event_type {
        "checkout.session.completed" => {
            if obj.get("payment_status").and_then(Value::as_str) != Some("paid") {
                return Ok(StripeEvent::Ignored);
            }
            let tx_id = obj
                .get("payment_intent")
                .and_then(Value::as_str)
                .or_else(|| obj.get("id").and_then(Value::as_str))
                .ok_or_else(|| "Webhook missing transaction ID".to_owned())?
                .to_owned();
            let amount_cents = obj.get("amount_total").and_then(Value::as_i64);
            let currency = obj.get("currency").and_then(Value::as_str).map(str::to_owned);
            let meta = &obj["metadata"];
            let kind = meta.get("kind").and_then(Value::as_str).unwrap_or("");
            let buyer_user_id = meta
                .get("buyer_user_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Webhook missing buyer_user_id metadata".to_owned())?
                .to_owned();
            match kind {
                "self" => Ok(StripeEvent::SelfCheckoutCompleted { tx_id, buyer_user_id, amount_cents, currency }),
                "gift" => {
                    let recipient_email = meta
                        .get("recipient_email")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "Webhook missing recipient_email metadata".to_owned())?
                        .to_owned();
                    let message = meta.get("message").and_then(Value::as_str).map(str::to_owned);
                    Ok(StripeEvent::GiftCheckoutCompleted {
                        tx_id,
                        buyer_user_id,
                        recipient_email,
                        message,
                        amount_cents,
                        currency,
                    })
                }
                _ => Ok(StripeEvent::Ignored),
            }
        }
        "charge.refunded" => {
            let Some(tx_id) = obj.get("payment_intent").and_then(Value::as_str) else {
                return Ok(StripeEvent::Ignored);
            };
            Ok(StripeEvent::ChargeRefunded { tx_id: tx_id.to_owned() })
        }
        _ => Ok(StripeEvent::Ignored),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(secret: &str, ts: u64, payload: &[u8]) -> String {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(ts.to_string().as_bytes());
        mac.update(b".");
        mac.update(payload);
        format!("t={ts},v1={}", to_hex(&mac.finalize().into_bytes()))
    }

    #[test]
    fn webhook_signature_accepts_valid_and_rejects_tampered_or_stale() {
        let secret = "whsec_test_secret";
        let payload = br#"{"id":"evt_1","type":"checkout.session.completed"}"#;
        let header = sign(secret, 1_700_000_000, payload);

        verify_webhook_signature(secret, &header, payload, 1_700_000_010).expect("valid");
        assert!(verify_webhook_signature(secret, &header, b"tampered", 1_700_000_010).is_err());
        assert!(verify_webhook_signature("wrong_secret", &header, payload, 1_700_000_010).is_err());
        assert!(verify_webhook_signature(secret, &header, payload, 1_700_000_400).is_err());
    }

    #[test]
    fn webhook_event_parses_self_gift_and_refund() {
        let gift_json = br#"{
            "type": "checkout.session.completed",
            "data": {
                "object": {
                    "id": "cs_1",
                    "payment_intent": "pi_99",
                    "payment_status": "paid",
                    "amount_total": 500,
                    "currency": "usd",
                    "metadata": {
                        "kind": "gift",
                        "buyer_user_id": "usr_abc",
                        "recipient_email": "friend@example.com",
                        "message": "Have fun!"
                    }
                }
            }
        }"#;
        assert_eq!(
            parse_webhook_event(gift_json).unwrap(),
            StripeEvent::GiftCheckoutCompleted {
                tx_id: "pi_99".to_owned(),
                buyer_user_id: "usr_abc".to_owned(),
                recipient_email: "friend@example.com".to_owned(),
                message: Some("Have fun!".to_owned()),
                amount_cents: Some(500),
                currency: Some("usd".to_owned()),
            }
        );

        let refund_json = br#"{
            "type": "charge.refunded",
            "data": { "object": { "payment_intent": "pi_99" } }
        }"#;
        assert_eq!(
            parse_webhook_event(refund_json).unwrap(),
            StripeEvent::ChargeRefunded { tx_id: "pi_99".to_owned() }
        );
    }
}
