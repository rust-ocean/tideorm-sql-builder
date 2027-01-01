use super::*;

type_to_value!(Date, Date, Date);
type_to_value!(Time, Time, Time);
type_to_value!(DateTime, DateTime, DateTime);
type_to_value!(Timestamp, Timestamp, TimestampWithTimeZone);
type_ref_clone_to_value!(Date, Time, DateTime, Timestamp);

impl Value {
    pub fn is_date(&self) -> bool {
        matches!(self, Self::Date(_))
    }

    pub fn is_time(&self) -> bool {
        matches!(self, Self::Time(_))
    }

    pub fn is_date_time(&self) -> bool {
        matches!(self, Self::DateTime(_))
    }

    pub fn is_timestamp(&self) -> bool {
        matches!(self, Self::Timestamp(_))
    }

    pub fn as_ref_date(&self) -> Option<&Date> {
        match self {
            Self::Date(v) => v.as_ref(),
            _ => panic!("not Value::Date"),
        }
    }

    pub fn as_ref_time(&self) -> Option<&Time> {
        match self {
            Self::Time(v) => v.as_ref(),
            _ => panic!("not Value::Time"),
        }
    }

    pub fn as_ref_date_time(&self) -> Option<&DateTime> {
        match self {
            Self::DateTime(v) => v.as_ref(),
            _ => panic!("not Value::DateTime"),
        }
    }

    pub fn as_ref_timestamp(&self) -> Option<&Timestamp> {
        match self {
            Self::Timestamp(v) => v.as_ref(),
            _ => panic!("not Value::Timestamp"),
        }
    }
}
