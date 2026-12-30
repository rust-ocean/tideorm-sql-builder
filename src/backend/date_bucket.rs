//! What [`SqlDialect::date_bucket`](super::SqlDialect::date_bucket) takes:
//! the calendar period, the zone it is read in and what the value holds.

/// The calendar period a date bucket covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DateUnit {
    /// A day.
    Day,
    /// A month, named by its first day.
    Month,
    /// A year, named by its January 1.
    Year,
}

/// What the value a bucket is taken of holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BucketInput {
    /// A calendar date, which no zone shifts.
    Date,
    /// A timestamp without a zone, counted as UTC.
    Utc,
    /// A timestamp with a zone.
    Zoned,
}

/// The time zone a bucket is read in.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BucketZone {
    /// Minutes east of UTC.
    Offset(i32),
    /// An `Area/Location` name, which the database looks up.
    Named(String),
}

impl BucketZone {
    /// No offset.
    pub const UTC: Self = Self::Offset(0);

    /// `zone` read as `UTC`, a `+HH:MM` or `-HH:MM` offset of at most 14
    /// hours, or an `Area/Location` name; `None` for anything else.
    ///
    /// Abbreviations are refused: one names several zones, or an offset
    /// without its daylight saving time. So is a name ending in an offset,
    /// which PostgreSQL would take for a zone of its own, but for `Etc/GMT`'s.
    pub fn parse(zone: &str) -> Option<Self> {
        if zone == "UTC" {
            return Some(Self::UTC);
        }
        if let [sign @ (b'+' | b'-'), h1, h2, b':', m1, m2] = zone.as_bytes() {
            let digit = |byte: &u8| byte.is_ascii_digit().then(|| i32::from(byte - b'0'));
            let (hours, minutes) = (digit(h1)? * 10 + digit(h2)?, digit(m1)? * 10 + digit(m2)?);
            let offset = hours * 60 + minutes;
            if minutes > 59 || offset > 14 * 60 {
                return None;
            }
            return Some(Self::Offset(if *sign == b'-' { -offset } else { offset }));
        }
        let fixed = zone
            .strip_prefix("Etc/GMT")
            .and_then(|offset| offset.strip_prefix(['+', '-']))
            .is_some_and(|hours| {
                matches!(hours.len(), 1 | 2) && hours.bytes().all(|byte| byte.is_ascii_digit())
            });
        let word = |part: &str| {
            part.starts_with(|first: char| first.is_ascii_alphabetic())
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphabetic() || matches!(byte, b'_' | b'-'))
        };
        (fixed || (zone.contains('/') && zone.split('/').all(word)))
            .then(|| Self::Named(zone.to_string()))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/date_bucket_tests.rs"]
mod tests;
