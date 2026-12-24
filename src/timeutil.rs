use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use serde::{Deserialize, Deserializer, Serializer};

/// Returns the current UTC timestamp without timezone offset, matching Python's `utcnow()`.
pub fn utcnow() -> NaiveDateTime {
    Utc::now().naive_utc()
}

/// Parses ISO-8601 strings with or without timezone offset (e.g., `2026-12-24T12:00:00`,
/// `2026-12-24T12:00:00Z`, `2026-12-24T12:00:00.123456+00:00`, `2026-12-24 12:00:00`,
/// or `2026-12-24`) into a timezone-naive UTC `NaiveDateTime`.
pub fn parse_datetime_flexible(raw: &str) -> Result<NaiveDateTime, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("timestamp vazio".to_string());
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Ok(dt.with_timezone(&Utc).naive_utc());
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(s, fmt) {
            return Ok(ndt);
        }
    }
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Ok(NaiveDateTime::new(d, NaiveTime::MIN));
    }
    Err(format!("data/hora inválida: '{s}'"))
}

/// Formats a naive UTC datetime as ISO-8601 (`YYYY-MM-DDTHH:MM:SS.ffffff`) matching Python.
pub fn format_iso(dt: &NaiveDateTime) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S%.f").to_string()
}

/// Formats a naive UTC datetime to second precision (`YYYY-MM-DDTHH:MM:SS`).
pub fn format_iso_secs(dt: &NaiveDateTime) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S").to_string()
}

pub mod naive_iso {
    use super::*;

    pub fn serialize<S: Serializer>(dt: &NaiveDateTime, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format_iso(dt))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<NaiveDateTime, D::Error> {
        let raw = String::deserialize(d)?;
        parse_datetime_flexible(&raw).map_err(serde::de::Error::custom)
    }
}

pub mod opt_naive_iso {
    use super::*;

    pub fn serialize<S: Serializer>(dt: &Option<NaiveDateTime>, s: S) -> Result<S::Ok, S::Error> {
        match dt {
            Some(v) => s.serialize_str(&format_iso(v)),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<NaiveDateTime>, D::Error> {
        let opt = Option::<String>::deserialize(d)?;
        match opt {
            Some(raw) if !raw.trim().is_empty() => parse_datetime_flexible(&raw)
                .map(Some)
                .map_err(serde::de::Error::custom),
            _ => Ok(None),
        }
    }
}

pub mod double_opt_naive_iso {
    use super::*;

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum RawVal {
        Str(String),
        Null(()),
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Option<NaiveDateTime>>, D::Error> {
        match Option::<RawVal>::deserialize(d)? {
            None | Some(RawVal::Null(())) => Ok(Some(None)),
            Some(RawVal::Str(raw)) => {
                if raw.trim().is_empty() {
                    Ok(Some(None))
                } else {
                    parse_datetime_flexible(&raw)
                        .map(|v| Some(Some(v)))
                        .map_err(serde::de::Error::custom)
                }
            }
        }
    }

    pub fn serialize<S: Serializer>(
        v: &Option<Option<NaiveDateTime>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match v {
            None | Some(None) => s.serialize_none(),
            Some(Some(dt)) => s.serialize_str(&format_iso(dt)),
        }
    }
}
