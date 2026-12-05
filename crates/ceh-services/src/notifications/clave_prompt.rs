//! A short-lived Cl@ve Móvil prompt for the profile owner.
use super::{HttpDelivery, PreparedNotifications, Telegram, text, tr};
use base64::Engine;
use serde_json::{Value, json};
use std::io::Cursor;
use std::sync::mpsc::{self, SyncSender};
use std::time::Instant;

pub struct ClaveChannel {
    telegram: std::sync::Arc<Telegram>,
    recipient: i64,
}

pub struct ClavePrompt(SyncSender<bool>);

impl ClavePrompt {
    pub fn finish(self, authorized: bool) {
        let _ = self.0.try_send(authorized);
    }
}

fn authorization_link(uri: &str) -> Option<reqwest::Url> {
    let source = uri.strip_prefix("data:image/png;base64,")?;
    if source.len() > 128 * 1024 {
        return None;
    }
    let png = base64::engine::general_purpose::STANDARD.decode(source).ok()?;
    let gray = decode_qr_image(png)?;
    let mut decoder = quircs::Quirc::default();
    let mut codes = decoder.identify(gray.width() as usize, gray.height() as usize, gray.as_raw());
    let payload = codes.next()?.ok()?.decode().ok()?.payload;
    if codes.next().is_some() || !(16..=4096).contains(&payload.len()) {
        return None;
    }
    let value = std::str::from_utf8(&payload).ok()?;
    if !valid_qrcode(value) {
        return None;
    }
    let mut url = reqwest::Url::parse("https://sede.agenciatributaria.gob.es/appclave/qrscan").ok()?;
    url.query_pairs_mut().append_pair("qrcode", value);
    Some(url)
}

// The provider payload is opaque. Validate its URL parameter alphabet without decoding it.
fn valid_qrcode(value: &str) -> bool {
    let payload = value.trim_end_matches('=');
    (16..=4096).contains(&value.len()) && value.len() - payload.len() <= 4
        && !payload.is_empty()
        && payload.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'))
}

fn decode_qr_image(png: Vec<u8>) -> Option<image::GrayImage> {
    let mut reader = image::ImageReader::with_format(Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    Some(reader.decode().ok()?.into_luma8())
}

impl ClaveChannel {
    pub fn from_prepared(prepared: &PreparedNotifications, config: &Value) -> Option<Self> {
        let channel = &config["telegram"];
        if channel["enabled"] != true || !channel["events"].as_array()?.iter().any(|e| e == "auth") {
            return None;
        }
        let mut recipients = channel["recipients"].as_array()?.iter()
            .filter(|recipient| recipient["type"] == "private")
            .filter_map(|recipient| recipient["id"].as_str()?.parse::<i64>().ok())
            .filter(|id| *id > 0);
        let recipient = recipients.next()?;
        if recipients.next().is_some() {
            return None;
        }
        let secret = prepared.secrets.get(text(channel, "secret_ref", ""))?;
        let telegram = std::sync::Arc::new(Telegram::new(text(secret.value(), "token", "")).ok()?);
        Some(Self { telegram, recipient })
    }

    pub fn offer(&self, image: String, code: String, expires: Instant, language: String) -> Option<ClavePrompt> {
        if code.len() != 3 || !code.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return None;
        }
        let telegram = self.telegram.clone();
        let chat = self.recipient;
        let (sender, receiver) = mpsc::sync_channel(1);
        std::thread::Builder::new().name("ceh-clave-prompt".into()).spawn(move || {
            let Ok(http) = HttpDelivery::new() else { return };
            let Some(url) = authorization_link(&image) else { return };
            if !matches!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                return;
            }
            let prompt = format!(
                "🔐 Cl@ve Móvil\n{}: <b>{code}</b>\n<i>{}</i>",
                tr("Проверочный код", &language),
                // The app drops the request when the link starts it from closed; a second tap reaches it.
                tr("Если Cl@ve открылось без запроса, нажмите кнопку ещё раз.", &language)
            );
            let Ok(sent) = telegram.call(&http, "sendMessage", json!({
                "chat_id":chat, "text":prompt, "parse_mode":"HTML", "protect_content":true,
                "link_preview_options":{"is_disabled":true},
                "reply_markup":{"inline_keyboard":[[{"text":tr("Авторизоваться в Cl@ve", &language),"url":url.as_str()}]]}
            }), || Instant::now() < expires) else { return };
            let Some(message) = sent["message_id"].as_i64() else { return };
            let authorized = receiver.recv_timeout(expires.saturating_duration_since(Instant::now())) == Ok(true);
            let status = if authorized { "✅ Вход через Cl@ve подтверждён." } else { "⌛ Вход через Cl@ve не подтверждён." };
            let _ = telegram.call(&http, "editMessageText", json!({
                "chat_id":chat,"message_id":message,"text":tr(status, &language),
                "reply_markup":{"inline_keyboard":[]}
            }), || true);
        }).ok()?;
        Some(ClavePrompt(sender))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clave_payload_is_opaque_and_may_have_nonstandard_padding() {
        assert!(valid_qrcode("ABCDEFGHIJKLMNOPQR==="));
        assert!(!valid_qrcode("ABC=DEFGHIJKLMNOPQR="));
        assert!(!valid_qrcode("ABCDEFGHIJKLMNOPQR&extra="));
    }

    #[test]
    fn accepts_the_full_width_clave_image_but_caps_large_images() {
        let png = |width| {
            let mut out = Cursor::new(Vec::new());
            image::GrayImage::new(width, 480).write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        assert_eq!(decode_qr_image(png(960)).unwrap().dimensions(), (960, 480));
        assert!(decode_qr_image(png(1025)).is_none());
    }
}
