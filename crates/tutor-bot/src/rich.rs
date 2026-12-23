//! Rich-сообщения (Bot API 10.3): текст и кнопки живут в одном пузыре
//! (`<tg-button-row>`), кнопки цветные. Если сервер старый — автоматический
//! откат на классические text + inline keyboard. Перенесено из finance_app.

use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};

/// Однажды «Not Found» от sendRichMessage — до конца процесса шлём классику.
static UNSUPPORTED: AtomicBool = AtomicBool::new(false);

fn paragraph(s: &str) -> String {
    let s = s.trim_matches('\n');
    if s.trim().is_empty() {
        String::new()
    } else {
        format!("<p>{}</p>", s.replace('\n', "<br>"))
    }
}

/// Текст карточки (классический HTML с `\n`) в rich-HTML: переносы — `<br>`
/// внутри `<p>`, цитаты остаются блоками.
pub fn rich_text(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("<blockquote") {
        out.push_str(&paragraph(&rest[..start]));
        const END: &str = "</blockquote>";
        let end = rest[start..].find(END).map_or(rest.len(), |e| start + e + END.len());
        out.push_str(&rest[start..end].replace('\n', "<br>"));
        rest = &rest[end..];
    }
    out.push_str(&paragraph(rest));
    out
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn button(b: &Value) -> String {
    let style = b["style"].as_str().map(|s| format!(" style=\"{s}\"")).unwrap_or_default();
    let text = esc_html(b["text"].as_str().unwrap_or(""));
    match b["callback_data"].as_str() {
        Some(data) => format!(
            "<tg-button type=\"callback_data\"{style} data=\"{}\">{text}</tg-button>",
            esc_html(data).replace('"', "&quot;")
        ),
        None => format!("<tg-button type=\"disabled\"{style}>{text}</tg-button>"),
    }
}

/// inline_keyboard JSON в `<tg-button-row>` блоки. URL-кнопки и пустые ряды
/// в rich не переносятся (возвращаемся к классике, если ряд непустой, но все
/// кнопки не конвертируемы — см. convertible).
pub fn rich_buttons(keyboard: &Value) -> String {
    let mut out = String::new();
    for row in keyboard["inline_keyboard"].as_array().into_iter().flatten() {
        let buttons: String = row.as_array().into_iter().flatten().map(button).collect();
        if !buttons.is_empty() {
            out.push_str(&format!("<tg-button-row>{buttons}</tg-button-row>"));
        }
    }
    out
}

/// Разметка конвертируема в rich, только если есть хоть одна стилизованная
/// callback-кнопка и ни одной url-кнопки. Требование стиля — осознанный
/// opt-in: нестилизованные экраны (мастера, настройки) остаются классикой,
/// где edit_markup работает как раньше.
pub fn convertible(keyboard: &Value) -> bool {
    let mut has_callback = false;
    for row in keyboard["inline_keyboard"].as_array().into_iter().flatten() {
        for b in row.as_array().into_iter().flatten() {
            if b.get("url").is_some() {
                return false;
            }
            if b.get("callback_data").is_some() && b.get("style").is_some() {
                has_callback = true;
            }
        }
    }
    has_callback
}

pub fn unsupported() -> bool {
    UNSUPPORTED.load(Ordering::Relaxed)
}

pub fn mark_unsupported() {
    UNSUPPORTED.store(true, Ordering::Relaxed);
}

/// Тело rich-сообщения для sendRichMessage/editMessageText.
pub fn rich_body(text: &str, keyboard: &Value) -> Value {
    json!({"html": format!("{}{}", rich_text(text), rich_buttons(keyboard))})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newlines_become_breaks_and_quotes_stay_blocks() {
        assert_eq!(rich_text("<b>T</b>\nA\n\nB"), "<p><b>T</b><br>A<br><br>B</p>");
        assert_eq!(
            rich_text("x: <blockquote expandable>h\n1\n2</blockquote>\nafter"),
            "<p>x: </p><blockquote expandable>h<br>1<br>2</blockquote><p>after</p>"
        );
        assert_eq!(rich_text("\n\n"), "");
    }

    #[test]
    fn buttons_become_rows_with_styles() {
        let keys = json!({"inline_keyboard": [
            [
                {"text": "✅ Готово", "callback_data": "{\"a\":\"d\"}", "style": "success"},
                {"text": "❌", "callback_data": "{\"a\":\"x\"}", "style": "danger"}
            ],
            [{"text": "Навигация", "callback_data": "{\"a\":\"n\"}"}]
        ]});
        let html = rich_buttons(&keys);
        assert!(html.contains("style=\"success\""));
        assert!(html.contains("style=\"danger\""));
        assert!(html.contains("✅ Готово"));
        assert!(!html.contains("style=\"primary\""), "без явного стиля — без атрибута");
    }

    #[test]
    fn convertibility_rules() {
        assert!(convertible(&json!({"inline_keyboard": [[{"text": "a", "callback_data": "x", "style": "success"}]]})));
        assert!(!convertible(&json!({"inline_keyboard": [[{"text": "a", "callback_data": "x"}]]})), "без стиля — классика");
        assert!(!convertible(&json!({"inline_keyboard": [[{"text": "a", "url": "https://x"}]]})));
        assert!(!convertible(&json!({"inline_keyboard": []})));
        assert!(!convertible(&json!({})));
    }
}
