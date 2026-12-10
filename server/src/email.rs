//! Transactional email delivery via Resend (with stdout/stderr fallback when
//! `KC_RESEND_API_KEY` is unset in local development).

use serde_json::json;

use crate::accounts::GiftDelivery;

#[derive(Clone, Debug)]
pub struct EmailConfig {
    pub api_key: Option<String>,
    pub from: String,
    pub reply_to: Option<String>,
    pub web_url: String,
}

impl EmailConfig {
    pub fn from_env() -> Self {
        let api_key = std::env::var("KC_RESEND_API_KEY")
            .or_else(|_| std::env::var("RESEND_API_KEY"))
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let from = std::env::var("KC_EMAIL_FROM")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "King's Cove <noreply@kingscove.app>".to_owned());
        let reply_to = std::env::var("KC_EMAIL_REPLY_TO")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .or_else(|| Some("support@kingscove.app".to_owned()));
        let web_url = std::env::var("KC_WEB_URL")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "https://kingscove.app/".to_owned());
        EmailConfig { api_key, from, reply_to, web_url }
    }

    pub fn send_login_code(&self, to: &str, code: &str) -> Result<(), String> {
        let subject = format!("Your King's Cove sign-in code: {code}");
        let text = format!(
            "Your King's Cove sign-in code is: {code}\n\n\
             This code expires in 10 minutes. If you didn't request it, you can ignore this email.\n"
        );
        let html = format!(
            "<div style=\"font-family:system-ui,-apple-system,sans-serif;max-width:460px;margin:0 auto;padding:24px;color:#1e2926\">\
             <h2 style=\"margin:0 0 12px\">King's Cove</h2>\
             <p style=\"margin:0 0 16px;color:#4a5854\">Enter this code to sign in:</p>\
             <div style=\"font-size:32px;font-weight:700;letter-spacing:6px;padding:16px 20px;background:#f7f2e7;border-radius:12px;text-align:center\">{code}</div>\
             <p style=\"margin:16px 0 0;font-size:13px;color:#6c7a76\">This code expires in 10 minutes. If you didn't request it, you can safely ignore this email.</p>\
             </div>"
        );
        self.send(to, &subject, &text, &html)
    }

    pub fn send_gift(&self, delivery: &GiftDelivery) -> Result<(), String> {
        let link = signin_link(&self.web_url, &delivery.recipient_email);
        let subject = format!("{} gifted you King's Cove!", delivery.sender_label);
        let note_text = delivery
            .message
            .as_deref()
            .map(|m| format!("\nNote from {}:\n\"{m}\"\n", delivery.sender_label))
            .unwrap_or_default();
        let status_text = if delivery.already_claimed {
            "Your account is already unlocked — open King's Cove to start hosting matches and tournaments."
        } else {
            "Open King's Cove and sign in with this email address to automatically claim your copy and start hosting matches and tournaments."
        };
        let text = format!(
            "{} gifted you a copy of King's Cove!\n\
             {note_text}\n\
             {status_text}\n\n\
             Open King's Cove: {link}\n\n\
             Anyone you invite can join your matches for free.\n",
            delivery.sender_label
        );

        let escaped_sender = escape_html(&delivery.sender_label);
        let note_html = delivery
            .message
            .as_deref()
            .map(|m| {
                format!(
                    "<blockquote style=\"margin:16px 0;padding:12px 16px;background:#f7f2e7;border-left:4px solid #c9973b;border-radius:8px;color:#1e2926\">{}</blockquote>",
                    escape_html(m)
                )
            })
            .unwrap_or_default();
        let status_html = if delivery.already_claimed {
            "Your account is already unlocked — open King's Cove and start hosting matches right away."
        } else {
            "Open King's Cove and sign in with this email address to claim your copy automatically."
        };
        let escaped_link = escape_html(&link);
        let html = format!(
            "<div style=\"font-family:system-ui,-apple-system,sans-serif;max-width:480px;margin:0 auto;padding:24px;color:#1e2926\">\
             <h2 style=\"margin:0 0 12px\">You've been gifted King's Cove!</h2>\
             <p style=\"margin:0 0 12px;color:#4a5854\"><strong>{escaped_sender}</strong> gifted you full hosting access to King's Cove.</p>\
             {note_html}\
             <p style=\"margin:0 0 20px;color:#4a5854\">{status_html}</p>\
             <p style=\"margin:0 0 20px\"><a href=\"{escaped_link}\" style=\"display:inline-block;padding:12px 20px;background:#2f7d4d;color:#ffffff;text-decoration:none;border-radius:10px;font-weight:600\">Open King's Cove</a></p>\
             <p style=\"margin:0;font-size:13px;color:#6c7a76\">Your friends can always join your matches for free.</p>\
             </div>"
        );
        self.send(&delivery.recipient_email, &subject, &text, &html)
    }

    fn send(&self, to: &str, subject: &str, text: &str, html: &str) -> Result<(), String> {
        let Some(api_key) = self.api_key.as_deref() else {
            eprintln!("[email-dev] To: {to} | Subject: {subject}\n{text}");
            return Ok(());
        };
        let mut payload = json!({
            "from": self.from,
            "to": [to],
            "subject": subject,
            "text": text,
            "html": html,
        });
        if let Some(reply_to) = self.reply_to.as_deref() {
            payload["reply_to"] = json!(reply_to);
        }
        let body = serde_json::to_string(&payload).map_err(|e| format!("encode email json: {e}"))?;
        let response = ureq::post("https://api.resend.com/emails")
            .header("Authorization", &format!("Bearer {api_key}"))
            .header("Content-Type", "application/json")
            .send(&body);
        match response {
            Ok(_) => Ok(()),
            Err(ureq::Error::StatusCode(code)) => Err(format!("Email service returned HTTP {code}")),
            Err(e) => Err(format!("Could not send email: {e}")),
        }
    }
}

fn signin_link(web_url: &str, email: &str) -> String {
    let base = web_url.split(['?', '#']).next().unwrap_or(web_url);
    format!("{base}?signin={}", url_encode(email))
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}
