//! Minimal Telegram Bot API client (only what the bot needs).

use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Clone)]
pub struct Bot {
    token: String,
    http: reqwest::Client,
}

#[derive(Deserialize, Debug, Clone)]
pub struct User {
    pub username: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Chat {
    pub id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Message {
    pub message_id: i64,
    pub chat: Chat,
    pub from: Option<User>,
    pub text: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct CallbackQuery {
    pub id: String,
    pub message: Option<Message>,
    pub data: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Update {
    pub update_id: i64,
    pub message: Option<Message>,
    pub callback_query: Option<CallbackQuery>,
}

#[derive(Deserialize)]
struct Resp<T> {
    ok: bool,
    result: Option<T>,
    description: Option<String>,
}

/// Compact callback encoding: JSON `{"a":"c","r":2,"k":"d"}` becomes
/// `a:c|r:2|k:d`. Rich messages measure callback data against the 64-byte
/// limit by the HTML-escaped attribute length, where each `&quot;` costs 6
/// bytes — quoteless pipe format fits with headroom. Decoding is symmetric
/// in the host (`parse_callback`), which also accepts legacy JSON.
fn compact_cb(data: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(data) else {
        return data.to_string();
    };
    let mut parts = Vec::new();
    if let Some(a) = v["a"].as_str() {
        parts.push(format!("a:{a}"));
    }
    if let Some(r) = v["r"].as_i64() {
        parts.push(format!("r:{r}"));
    }
    if let Some(k) = v["k"].as_str() {
        parts.push(format!("k:{k}"));
    }
    let vv = v["v"]
        .as_str()
        .map(String::from)
        .or_else(|| v["v"].as_i64().map(|n| n.to_string()));
    if let Some(vv) = vv {
        parts.push(format!("v:{vv}"));
    }
    if parts.is_empty() {
        data.to_string()
    } else {
        parts.join("|")
    }
}

/// Re-encodes every callback_data in an inline keyboard in place.
/// ВАЖНО: `m["inline_keyboard"]` через IndexMut вставил бы Null при
/// отсутствии ключа (serde_json), и Telegram отвечал бы 400 «inline_keyboard
/// must be of type Array» — так умирала reply-клавиатура. Только `get_mut`.
pub fn rewrite_keyboard(m: &mut Value) {
    let Some(rows) = m
        .get_mut("inline_keyboard")
        .and_then(|v| v.as_array_mut())
    else {
        return;
    };
    for row in rows.iter_mut() {
        let Some(btns) = row.as_array_mut() else {
            continue;
        };
        for b in btns.iter_mut() {
            if let Some(data) = b["callback_data"].as_str() {
                let new = compact_cb(data);
                if new != data {
                    b["callback_data"] = serde_json::json!(new);
                }
            }
        }
    }
}

impl Bot {
    pub fn new(token: &str) -> Self {
        Self {
            token: token.to_string(),
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(40))
                .build()
                .expect("reqwest client"),
        }
    }

    async fn call<T: for<'de> Deserialize<'de>>(
        &self,
        method: &str,
        body: Value,
    ) -> Result<T, String> {
        if method != "getUpdates" {
            crate::harness_capture(method, &body);
        }
        let url = format!("https://api.telegram.org/bot{}/{}", self.token, method);
        let resp = self
            .http
            .post(url)
            .json(&body)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let parsed: Resp<T> = resp.json().await.map_err(|e| e.to_string())?;
        if parsed.ok {
            parsed.result.ok_or_else(|| "empty result".to_string())
        } else {
            Err(parsed
                .description
                .unwrap_or_else(|| "telegram error".into()))
        }
    }

    pub async fn get_me(&self) -> Result<User, String> {
        self.call("getMe", json!({})).await
    }

    pub async fn get_updates(&self, offset: i64, timeout_s: u64) -> Result<Vec<Update>, String> {
        self.call(
            "getUpdates",
            json!({ "offset": offset, "timeout": timeout_s, "allowed_updates": ["message", "callback_query"] }),
        )
        .await
    }

    /// Sends HTML-formatted text. `reply_markup` may be a reply keyboard or inline keyboard.
    pub async fn send(
        &self,
        chat_id: i64,
        text: &str,
        reply_markup: Option<Value>,
        silent: bool,
    ) -> Result<Message, String> {
        let mut reply_markup = reply_markup;
        if let Some(m) = reply_markup.as_mut() {
            rewrite_keyboard(m);
        }
        // Rich-попытка: кнопки внутри пузыря, цветные. Откат на классику
        // при любой ошибке (старый сервер запоминается флагом).
        if let Some(m) = reply_markup.as_ref() {
            if crate::rich::convertible(m) && !crate::rich::unsupported() {
                let body = json!({
                    "chat_id": chat_id,
                    "rich_message": crate::rich::rich_body(text, m),
                    "disable_notification": silent,
                });
                match self.call::<Value>("sendRichMessage", body).await {
                    Ok(msg) => {
                        if let Ok(m) = serde_json::from_value::<Message>(msg) {
                            return Ok(m);
                        }
                    }
                    Err(e) => {
                        if e.contains("Not Found") {
                            crate::rich::mark_unsupported();
                        }
                    }
                }
            }
        }
        let mut body = json!({
            "chat_id": chat_id,
            "text": text,
            "parse_mode": "HTML",
            "disable_web_page_preview": true,
            "disable_notification": silent,
        });
        if let Some(m) = reply_markup {
            body["reply_markup"] = m;
        }
        self.call("sendMessage", body).await
    }

    pub async fn edit_text(
        &self,
        chat_id: i64,
        message_id: i64,
        text: &str,
        reply_markup: Option<Value>,
    ) -> Result<Value, String> {
        let mut reply_markup = reply_markup;
        if let Some(m) = reply_markup.as_mut() {
            rewrite_keyboard(m);
        }
        let mut body = json!({
            "chat_id": chat_id,
            "message_id": message_id,
            "text": text,
            "parse_mode": "HTML",
            "disable_web_page_preview": true,
        });
        if let Some(m) = reply_markup.as_ref() {
            if crate::rich::convertible(m) && !crate::rich::unsupported() {
                let rich = json!({
                    "chat_id": chat_id,
                    "message_id": message_id,
                    "rich_message": crate::rich::rich_body(text, m),
                });
                match self.call::<Value>("editMessageText", rich).await {
                    Ok(v) => return Ok(v),
                    Err(e) => {
                        if e.contains("message is not modified") {
                            return Ok(Value::Null);
                        }
                        if e.contains("Not Found") {
                            crate::rich::mark_unsupported();
                        }
                    }
                }
            }
        }
        if let Some(m) = reply_markup {
            body["reply_markup"] = m;
        }
        self.call("editMessageText", body).await
    }

    pub async fn edit_markup(
        &self,
        chat_id: i64,
        message_id: i64,
        reply_markup: Option<Value>,
    ) -> Result<Value, String> {
        let mut reply_markup = reply_markup;
        if let Some(m) = reply_markup.as_mut() {
            rewrite_keyboard(m);
        }
        let mut body = json!({ "chat_id": chat_id, "message_id": message_id });
        body["reply_markup"] = reply_markup.unwrap_or_else(|| json!({ "inline_keyboard": [] }));
        self.call("editMessageReplyMarkup", body).await
    }

    pub async fn answer_callback(&self, id: &str, text: Option<&str>) -> Result<bool, String> {
        let mut body = json!({ "callback_query_id": id });
        if let Some(t) = text {
            body["text"] = json!(t);
        }
        self.call("answerCallbackQuery", body).await
    }

    pub async fn set_commands(&self, commands: &[(&str, &str)]) -> Result<bool, String> {
        let list: Vec<Value> = commands
            .iter()
            .map(|(c, d)| json!({ "command": c, "description": d }))
            .collect();
        self.call("setMyCommands", json!({ "commands": list }))
            .await
    }
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
