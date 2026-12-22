//! Pure logic of the homework assignment wizard: state, text-input stepping
//! and human date parsing. Host wires it to the database and Telegram.

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

/// Wizard session persisted in the host's settings storage as JSON.
/// `text == None` — awaiting the assignment text; `Some` — awaiting the due date.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WizardSession {
    pub lesson_key: String,
    pub student_id: String,
    pub text: Option<String>,
}

/// Mirrors `MAX_TEXT_LEN` in the host's homework commands — the wizard
/// rejects overlong input up front instead of failing the final insert.
pub const MAX_TEXT_LEN: usize = 2000;

pub enum TextStep {
    /// blank input in the text step — ask again
    NeedText,
    /// input exceeds MAX_TEXT_LEN — ask again, the session stays in the text step
    TooLong,
    /// got the text — move to the due-date step
    ToDue { text: String },
    /// typed a valid date in the due step — finish with this due date
    DueDate { text: String, due: String },
    /// garbage in the due step — re-ask
    BadDate,
}

/// Step the wizard on free-text input. Button choices (next/week/none) are
/// callbacks and do not pass through here.
pub fn wizard_text_input(session: &WizardSession, input: &str, today: NaiveDate) -> TextStep {
    let body = input.trim();
    match &session.text {
        None => {
            if body.is_empty() {
                TextStep::NeedText
            } else if body.chars().count() > MAX_TEXT_LEN {
                TextStep::TooLong
            } else {
                TextStep::ToDue { text: body.to_string() }
            }
        }
        Some(text) => match parse_human_date(body, today) {
            Some(date) => TextStep::DueDate {
                text: text.clone(),
                due: date.format("%Y-%m-%d").to_string(),
            },
            None => TextStep::BadDate,
        },
    }
}

/// ДД.ММ or ДД.ММ.ГГГГ (also `/` as separator). Without a year — the nearest
/// future occurrence of that day: this year if not yet past, otherwise next.
pub fn parse_human_date(input: &str, today: NaiveDate) -> Option<NaiveDate> {
    let body = input.trim().replace('/', ".");
    let parts: Vec<&str> = body.split('.').filter(|p| !p.is_empty()).collect();
    if parts.len() != 2 && parts.len() != 3 {
        return None;
    }
    let day: u32 = parts[0].parse().ok()?;
    let month: u32 = parts[1].parse().ok()?;
    if parts.len() == 3 {
        let year: i32 = parts[2].parse().ok()?;
        return NaiveDate::from_ymd_opt(year, month, day);
    }
    for year in [today.year(), today.year() + 1] {
        if let Some(d) = NaiveDate::from_ymd_opt(year, month, day) {
            if d >= today {
                return Some(d);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(text: Option<&str>) -> WizardSession {
        WizardSession {
            lesson_key: "l1".into(),
            student_id: "s1".into(),
            text: text.map(String::from),
        }
    }

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 22).unwrap()
    }

    #[test]
    fn text_step_accepts_text() {
        match wizard_text_input(&session(None), "  стр. 5 упр. 1–10  ", today()) {
            TextStep::ToDue { text } => assert_eq!(text, "стр. 5 упр. 1–10"),
            _ => panic!("expected ToDue"),
        }
    }

    #[test]
    fn text_step_rejects_overlong() {
        let long = "а".repeat(MAX_TEXT_LEN + 1);
        assert!(matches!(wizard_text_input(&session(None), &long, today()), TextStep::TooLong));
        let exactly = "а".repeat(MAX_TEXT_LEN);
        assert!(matches!(wizard_text_input(&session(None), &exactly, today()), TextStep::ToDue { .. }));
    }

    #[test]
    fn text_step_rejects_blank() {
        assert!(matches!(wizard_text_input(&session(None), "   ", today()), TextStep::NeedText));
    }

    #[test]
    fn due_step_parses_typed_date() {
        match wizard_text_input(&session(Some("задание")), "25.12", today()) {
            TextStep::DueDate { due, .. } => assert_eq!(due, "2026-12-25"),
            _ => panic!("expected DueDate"),
        }
    }

    #[test]
    fn due_step_garbage_is_bad_date() {
        assert!(matches!(
            wizard_text_input(&session(Some("задание")), "хаха", today()),
            TextStep::BadDate
        ));
    }

    #[test]
    fn short_date_rolls_to_next_year_when_past() {
        // 01.01 typed on 2026-12-22 refers to 2027-01-01 (nearest future)
        let d = parse_human_date("01.01", today()).unwrap();
        assert_eq!(d, NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());
    }

    #[test]
    fn explicit_year_is_used() {
        let d = parse_human_date("25.12.2028", today()).unwrap();
        assert_eq!(d, NaiveDate::from_ymd_opt(2028, 12, 25).unwrap());
    }

    #[test]
    fn slashes_and_invalid_dates() {
        assert_eq!(
            parse_human_date("25/12/2026", today()).unwrap(),
            NaiveDate::from_ymd_opt(2026, 12, 25).unwrap()
        );
        assert!(parse_human_date("32.13", today()).is_none());
        assert!(parse_human_date("вчера", today()).is_none());
        assert!(parse_human_date("", today()).is_none());
    }
}
