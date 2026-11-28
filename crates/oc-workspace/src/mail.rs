// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Outgoing e-mail (WS-08, docs/40 §4.9) over SMTP with the admin's settings: invites, password
//! resets, share notices and a test message. `lettre` with rustls (ring, the WebPKI roots); no
//! connection pool, one connection per message. E-mail is optional: with SMTP off nothing is
//! sent and every invite and reset stays a link to copy.

use std::time::Duration;

use lettre::message::Mailbox;
use lettre::message::header::ContentType;
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::extension::ClientId;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::Ws;
use crate::settings::{Settings, Smtp};

/// One plain-text message.
#[derive(Clone, Debug)]
pub struct Mail {
    pub to: String,
    pub subject: String,
    pub body: String,
}

/// The name we greet the server with: the public address's host, else `localhost`.
fn hello_name(public_base: &str) -> String {
    let host = public_base
        .split("://")
        .nth(1)
        .and_then(|r| r.split(['/', ':']).next())
        .unwrap_or("");
    if host.is_empty() {
        "localhost".into()
    } else {
        host.to_string()
    }
}

/// Sends one message with these settings; the error says what went wrong, for the admin.
pub async fn send_with(m: &Smtp, public_base: &str, mail: &Mail) -> anyhow::Result<()> {
    let from: Mailbox = m
        .from
        .parse()
        .map_err(|e| anyhow::anyhow!("the From address is not valid: {e}"))?;
    let to: Mailbox = mail
        .to
        .parse()
        .map_err(|e| anyhow::anyhow!("the address {:?} is not valid: {e}", mail.to))?;
    let msg = Message::builder()
        .from(from)
        .to(to)
        .subject(mail.subject.clone())
        .header(ContentType::TEXT_PLAIN)
        .body(mail.body.clone())?;
    let host = m.host.trim();
    let builder = match m.security.as_str() {
        "tls" => AsyncSmtpTransport::<Tokio1Executor>::relay(host)?,
        "starttls" => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host)?,
        _ => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host),
    };
    let mut builder = builder
        .port(u16::try_from(m.port).unwrap_or(587))
        .timeout(Some(Duration::from_secs(15)))
        .hello_name(ClientId::Domain(hello_name(public_base)));
    if !m.username.is_empty() {
        builder = builder.credentials(Credentials::new(m.username.clone(), m.password.clone()));
    }
    builder.build().send(msg).await?;
    Ok(())
}

/// The associated data the stored SMTP password is sealed with.
pub const PASSWORD_AAD: &str = "settings.smtp.password";

/// The settings with the stored (sealed) password opened, ready to send with.
pub fn opened(ws: &Ws, m: &Smtp) -> anyhow::Result<Smtp> {
    let mut m = m.clone();
    m.password = ws.secrets.open(&m.password, PASSWORD_AAD)?;
    Ok(m)
}

/// Sends `mail` when SMTP is on. `Ok(false)`: e-mail is off, nothing was sent.
pub async fn send(ws: &Ws, mail: &Mail) -> anyhow::Result<bool> {
    let (s, _) = Settings::load(&ws.db, &ws.cfg).await?;
    if !s.smtp.enabled {
        return Ok(false);
    }
    let base = ws.public_base().await;
    let sent = match opened(ws, &s.smtp) {
        Ok(m) => send_with(&m, &base, mail).await,
        Err(e) => Err(e),
    };
    match sent {
        Ok(()) => {
            tracing::info!(subject = %mail.subject, "e-mail sent");
            Ok(true)
        }
        Err(e) => {
            tracing::warn!(error = %e, subject = %mail.subject, "e-mail not sent");
            Err(e)
        }
    }
}

/// Sends in the background (share notices): the request does not wait, a failure is logged.
pub fn spawn(ws: Ws, mail: Mail) {
    tokio::spawn(async move {
        let _ = send(&ws, &mail).await;
    });
}

/// The organisation's name for subjects and greetings.
pub async fn org(ws: &Ws) -> String {
    Settings::load(&ws.db, &ws.cfg)
        .await
        .map(|(s, _)| s.org_name)
        .unwrap_or_else(|_| "OpenCanvas".into())
}

pub fn invite(org: &str, by: &str, what: &str, to: &str, url: &str, days: i64) -> Mail {
    Mail {
        to: to.to_string(),
        subject: format!("{by} invited you to {what} on {org}"),
        body: format!(
            "{by} invited you to {what} on {org}'s OpenCanvas.\n\nAccept the invite:\n{url}\n\nThe link works once and is valid for {days} days. If you did not expect it, ignore this message.\n"
        ),
    }
}

pub fn reset(org: &str, to: &str, url: &str) -> Mail {
    Mail {
        to: to.to_string(),
        subject: format!("Reset your {org} password"),
        body: format!(
            "Someone asked to reset the password for {to} on {org}'s OpenCanvas.\n\nChoose a new password:\n{url}\n\nThe link works once and is valid for 24 hours. If it was not you, ignore this message: your password stays as it is.\n"
        ),
    }
}

pub fn shared(org: &str, by: &str, name: &str, role: &str, to: &str, url: &str) -> Mail {
    Mail {
        to: to.to_string(),
        subject: format!("{by} shared \u{201c}{name}\u{201d} with you"),
        body: format!(
            "{by} shared \u{201c}{name}\u{201d} with you on {org}'s OpenCanvas ({role} access).\n\nOpen it:\n{url}\n"
        ),
    }
}

pub fn test(org: &str, to: &str) -> Mail {
    Mail {
        to: to.to_string(),
        subject: format!("Test message from {org}'s OpenCanvas"),
        body: "E-mail works: invites, password resets and share notices will be sent from this address.\n".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_name_is_the_public_host() {
        assert_eq!(
            hello_name("https://canvas.acme.example:8443/x"),
            "canvas.acme.example"
        );
        assert_eq!(hello_name(""), "localhost");
    }
}
