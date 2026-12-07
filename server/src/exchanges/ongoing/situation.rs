//! The fields of a send that say a message is about a situation that
//! lasts: `ongoing`, `end`, `started`, and `until`. They belong to the
//! request rather than to the message, which the exchange stores without
//! them, and each source of a send's fields can carry them.

use super::super::fields::either;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Situation {
    /// The send starts or updates an ongoing exchange.
    pub(crate) ongoing: Option<bool>,
    /// The send ends the ongoing exchange under its key.
    pub(crate) end: Option<bool>,
    /// When the situation started, in milliseconds since the epoch.
    pub(crate) started: Option<i64>,
    /// The situation's known end, in milliseconds since the epoch.
    pub(crate) until: Option<i64>,
}

/// The names of a situation's fields in a form, a query string, or the
/// headers.
pub(crate) const NAMES: [&str; 4] = ["ongoing", "end", "started", "until"];

/// A time, as RFC 3339 writes it, such as `2026-12-04T14:02:00Z`, in
/// milliseconds since the epoch.
pub(crate) fn time(name: &str, value: &str) -> Result<i64, String> {
    value
        .trim()
        .parse::<jiff::Timestamp>()
        .map(jiff::Timestamp::as_millisecond)
        .map_err(|_| format!("{name} must be a time such as 2026-12-04T14:02:00Z, not {value:?}"))
}

/// A yes or no: `true` or `false`, or a Structured Fields boolean, `?1` or
/// `?0`, as a header writes one.
fn flag(name: &str, value: &str) -> Result<bool, String> {
    match value.trim() {
        "true" | "?1" | "1" => Ok(true),
        "false" | "?0" | "0" => Ok(false),
        _ => Err(format!("{name} must be true or false, not {value:?}")),
    }
}

impl Situation {
    pub(crate) fn merge(self, other: Self) -> Result<Self, String> {
        Ok(Self {
            ongoing: either("ongoing", self.ongoing, other.ongoing)?,
            end: either("end", self.end, other.end)?,
            started: either("started", self.started, other.started)?,
            until: either("until", self.until, other.until)?,
        })
    }

    /// Sets the field `name` to `value`, as a form, a query string, or a
    /// header gives it.
    pub(crate) fn set(&mut self, name: &str, value: &str) -> Result<(), String> {
        match name {
            "ongoing" => self.ongoing = Some(flag(name, value)?),
            "end" => self.end = Some(flag(name, value)?),
            "started" => self.started = Some(time(name, value)?),
            _ => self.until = Some(time(name, value)?),
        }
        Ok(())
    }

    /// The fields from the headers of the same names.
    pub(crate) fn from_headers(headers: &axum::http::HeaderMap) -> Result<Self, String> {
        let mut situation = Self::default();
        for name in NAMES {
            if let Some(value) = headers.get(name) {
                situation.set(name, &String::from_utf8_lossy(value.as_bytes()))?;
            }
        }
        Ok(situation)
    }

    /// Whether the send asks for an ongoing exchange.
    pub(crate) fn is_ongoing(self) -> bool {
        self.ongoing == Some(true)
    }

    /// Whether the send ends the exchange.
    pub(crate) fn is_end(self) -> bool {
        self.end == Some(true)
    }

    /// Whether the send gives a field that only an ongoing exchange takes.
    pub(crate) fn names_any(self) -> bool {
        self.is_end() || self.started.is_some() || self.until.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::Situation;

    #[test]
    fn reads_each_field_as_text() {
        let mut situation = Situation::default();
        for (name, value) in [
            ("ongoing", "?1"),
            ("end", "false"),
            ("started", "2026-12-04T14:02:00Z"),
            ("until", "2026-12-04T15:00:00+00:00"),
        ] {
            situation.set(name, value).unwrap();
        }
        assert_eq!(
            situation,
            Situation {
                ongoing: Some(true),
                end: Some(false),
                started: Some(1_796_392_920_000),
                until: Some(1_796_396_400_000),
            }
        );
    }

    #[test]
    fn refuses_what_is_not_a_flag_or_a_time() {
        let mut situation = Situation::default();
        assert_eq!(
            [
                situation.set("ongoing", "yes").is_err(),
                situation.set("until", "tomorrow").is_err(),
            ],
            [true, true]
        );
    }

    #[test]
    fn refuses_a_field_given_two_ways() {
        let ongoing = Situation {
            ongoing: Some(true),
            ..Situation::default()
        };
        let not = Situation {
            ongoing: Some(false),
            ..Situation::default()
        };
        assert!(ongoing.merge(not).is_err());
    }
}
