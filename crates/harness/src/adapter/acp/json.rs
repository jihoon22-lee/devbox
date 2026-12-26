//! JSON values for which ordinary decoding loses information.

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use std::fmt::{self, Formatter};
use std::marker::PhantomData;

/// A JSON object in the order it was written.
pub(super) struct Ordered<T>(pub Vec<(String, T)>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Ordered<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Entries<T> {
            type Value = Ordered<T>;

            fn expecting(&self, formatter: &mut Formatter) -> fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Ordered<T>, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Ordered(entries))
            }
        }
        deserializer.deserialize_map(Entries(PhantomData))
    }
}

/// Keep the original JSON for responses. Compare strings after unescaping, and numbers
/// as exact decimals so neighbouring large integers cannot become the same approval.
#[derive(PartialEq)]
pub(super) enum RequestId {
    Text(String),
    Number {
        negative: bool,
        digits: String,
        exponent: i64,
    },
}

pub(super) fn request_id(raw: &str) -> Option<RequestId> {
    if raw.starts_with('"') {
        return serde_json::from_str(raw).ok().map(RequestId::Text);
    }
    let negative = raw.starts_with('-');
    let number = raw.strip_prefix('-').unwrap_or(raw);
    let (mantissa, exponent) = number.split_once(['e', 'E']).unwrap_or((number, "0"));
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if whole.is_empty() || !whole.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let digits = format!("{whole}{fraction}");
    let significant = digits.trim_start_matches('0');
    if significant.is_empty() {
        return Some(RequestId::Number {
            negative: false,
            digits: "0".into(),
            exponent: 0,
        });
    }
    let trimmed = significant.trim_end_matches('0');
    let power = exponent.parse::<i64>().ok()?.checked_add(
        i64::try_from(significant.len() - trimmed.len()).ok()?
            - i64::try_from(fraction.len()).ok()?,
    )?;
    Some(RequestId::Number {
        negative,
        digits: trimmed.to_owned(),
        exponent: power,
    })
}
