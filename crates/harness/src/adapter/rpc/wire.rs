//! The lines of the tool, as far as they are read. Unknown fields are ignored, and one of
//! another type does not cost the rest of its line.

use crate::model::text::mend_surrogates;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;
use std::borrow::Cow;

/// One line of the tool. The rest is read when its kind is known.
pub struct Line<'a> {
    pub kind: String,
    bytes: Cow<'a, [u8]>,
}

#[derive(Deserialize)]
struct Typed {
    #[serde(rename = "type")]
    kind: String,
}

impl<'a> Line<'a> {
    /// `None` for anything but one JSON object whose `type` is a string.
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        // A struct would also be read from an array, field by field.
        if bytes.trim_ascii_start().first() != Some(&b'{') {
            return None;
        }
        // A tool that cuts a text inside a surrogate pair writes half of it.
        let bytes = mend_surrogates(bytes);
        let Typed { kind } = serde_json::from_slice(&bytes).ok()?;
        Some(Self { kind, bytes })
    }

    /// A character of it was lost, so what it says is not all that the tool meant.
    pub fn mended(&self) -> bool {
        matches!(self.bytes, Cow::Owned(_))
    }

    pub fn read<T: DeserializeOwned + Default>(&self) -> T {
        serde_json::from_slice(&self.bytes).unwrap_or_default()
    }
}

/// For `deserialize_with`: a value of another type is the default, and the rest of the line is
/// still read.
pub fn odd<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    from: D,
) -> Result<T, D::Error> {
    let raw = Box::<RawValue>::deserialize(from)?;
    Ok(serde_json::from_str(raw.get()).unwrap_or_default())
}

#[derive(Deserialize)]
struct Part {
    #[serde(rename = "type")]
    kind: String,
    text: String,
}

/// For `deserialize_with`: the `content` of a message or a result, as text.
pub fn said<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    let raw = Box::<RawValue>::deserialize(from)?;
    if let Ok(text) = serde_json::from_str(raw.get()) {
        return Ok(text);
    }
    let parts: Vec<Box<RawValue>> = serde_json::from_str(raw.get()).unwrap_or_default();
    let texts: Vec<String> = parts
        .iter()
        .filter(|part| part.get().starts_with('{'))
        .filter_map(|part| serde_json::from_str::<Part>(part.get()).ok())
        .filter(|part| part.kind == "text")
        .map(|part| part.text)
        .collect();
    Ok(texts.join("\n"))
}
