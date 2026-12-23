//! Pure logic of the lesson-review wizard: one text step, no date picking.
//! The bot does not ask for mood/phrase (those are app-side conveniences) —
//! a bot review is free text with default visibility to the student.

use serde::{Deserialize, Serialize};

/// Wizard session persisted in the host's settings storage as JSON.
/// The review key is the canonical (lesson row, local date) pair — the same
/// identity the app derives from expanded lessons.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewSession {
    pub lesson_row_id: String,
    /// local date of the lesson, YYYY-MM-DD
    pub lesson_date: String,
    pub student_id: String,
}

/// Mirrors `MAX_TEXT_LEN` in the host's review commands.
pub const MAX_TEXT_LEN: usize = 2000;

pub enum ReviewTextStep {
    /// blank input — ask again
    NeedText,
    /// input exceeds MAX_TEXT_LEN — ask again
    TooLong,
    /// got the text — finish
    Done { text: String },
}

/// Step the wizard on free-text input. There is exactly one step:
/// the review text itself.
pub fn review_text_input(input: &str) -> ReviewTextStep {
    let body = input.trim();
    if body.is_empty() {
        ReviewTextStep::NeedText
    } else if body.chars().count() > MAX_TEXT_LEN {
        ReviewTextStep::TooLong
    } else {
        ReviewTextStep::Done { text: body.to_string() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_text() {
        match review_text_input("  прошли падежи, винительный хромает  ") {
            ReviewTextStep::Done { text } => assert_eq!(text, "прошли падежи, винительный хромает"),
            _ => panic!("expected Done"),
        }
    }

    #[test]
    fn rejects_blank() {
        assert!(matches!(review_text_input("   "), ReviewTextStep::NeedText));
    }

    #[test]
    fn rejects_overlong() {
        let long = "а".repeat(MAX_TEXT_LEN + 1);
        assert!(matches!(review_text_input(&long), ReviewTextStep::TooLong));
        let exactly = "а".repeat(MAX_TEXT_LEN);
        assert!(matches!(review_text_input(&exactly), ReviewTextStep::Done { .. }));
    }

    #[test]
    fn session_roundtrips_json() {
        let session = ReviewSession {
            lesson_row_id: "row-1".into(),
            lesson_date: "2026-01-15".into(),
            student_id: "st-1".into(),
        };
        let json = serde_json::to_string(&session).unwrap();
        let back: ReviewSession = serde_json::from_str(&json).unwrap();
        assert_eq!(back, session);
    }
}
