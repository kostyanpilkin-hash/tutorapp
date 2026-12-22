//! Wall-clock zone for date rules: the device's local time where the machine
//! itself is the tutor's, a named IANA zone where it is not (the sync host
//! serves many tutors at once).
//!
//! Note for this codebase: lesson series expansion always pins a *named* zone
//! (the `timezone` setting) — a series "Mondays 19:00" must mean the same
//! instants no matter which machine expands it. `Zone` is the type for the
//! remaining wall-clock questions — "what day is it for the tutor", "when is
//! it quiet hours for them" — so the sync host can answer them per tutor.

use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Local,
    Named(chrono_tz::Tz),
}

impl Zone {
    /// "local" → Local; an IANA name ("Europe/Minsk") → Named; otherwise None.
    pub fn parse(name: &str) -> Option<Zone> {
        if name.eq_ignore_ascii_case("local") {
            return Some(Zone::Local);
        }
        name.parse::<chrono_tz::Tz>().ok().map(Zone::Named)
    }

    /// "local" or the IANA name.
    pub fn name(&self) -> String {
        match self {
            Zone::Local => "local".to_string(),
            Zone::Named(tz) => tz.name().to_string(),
        }
    }

    /// Wall-clock time in this zone for the instant `utc`.
    pub fn at(&self, utc: DateTime<Utc>) -> NaiveDateTime {
        match self {
            Zone::Local => utc.with_timezone(&chrono::Local).naive_local(),
            Zone::Named(tz) => utc.with_timezone(tz).naive_local(),
        }
    }

    pub fn now(&self) -> NaiveDateTime {
        self.at(Utc::now())
    }

    pub fn today(&self) -> NaiveDate {
        self.now().date()
    }

    /// Wall-clock time → UTC (the earlier instant when ambiguous).
    pub fn from_local(&self, ndt: &NaiveDateTime) -> Option<DateTime<Utc>> {
        match self {
            Zone::Local => chrono::Local
                .from_local_datetime(ndt)
                .earliest()
                .map(|t| t.with_timezone(&Utc)),
            Zone::Named(tz) => tz
                .from_local_datetime(ndt)
                .earliest()
                .map(|t| t.with_timezone(&Utc)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_zone_shifts_date_after_midnight() {
        let minsk = Zone::parse("Europe/Minsk").unwrap();
        let utc = Utc.with_ymd_and_hms(2026, 12, 6, 22, 30, 0).unwrap();
        assert_eq!(minsk.at(utc).to_string(), "2026-12-07 01:30:00");
    }

    #[test]
    fn from_local_converts_to_utc() {
        let warsaw = Zone::parse("Europe/Warsaw").unwrap();
        let noon = NaiveDate::from_ymd_opt(2026, 7, 1)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        assert_eq!(
            warsaw.from_local(&noon).unwrap().to_rfc3339(),
            "2026-07-01T10:00:00+00:00"
        );
    }

    #[test]
    fn parse_and_name() {
        assert_eq!(Zone::parse("local"), Some(Zone::Local));
        assert_eq!(Zone::parse("Europe/Minsk").unwrap().name(), "Europe/Minsk");
        assert!(Zone::parse("Nope/Zone").is_none());
        assert_eq!(Zone::Local.name(), "local");
    }
}
