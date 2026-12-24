//! The lines of the tool, as far as they are read. Unknown fields are ignored, and one of
//! another type does not cost the rest of its line.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;
use std::borrow::Cow;

/// One line of the tool. The rest is read when its kind is known.
pub struct Line<'a> {
    pub kind: String,
    bytes: &'a [u8],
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
        let Typed { kind } = serde_json::from_slice(bytes).ok()?;
        Some(Self { kind, bytes })
    }

    pub fn read<T: DeserializeOwned + Default>(&self) -> T {
        serde_json::from_slice(self.bytes).unwrap_or_default()
    }
}

/// For `deserialize_with`: a value of another type is the default, and the rest of the line is
/// still read.
pub fn odd<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    from: D,
) -> Result<T, D::Error> {
    let raw = Box::<RawValue>::deserialize(from)?;
    Ok(serde_json::from_str(&mend(raw.get())).unwrap_or_default())
}

/// Half a surrogate pair cannot be text in Rust, and a tool that cuts a text inside a pair
/// writes one. It becomes U+FFFD, so that the rest of the text is not lost. `json` is valid.
fn mend(json: &str) -> Cow<'_, str> {
    let unit = |at: usize| {
        let digits = json.get(at..at + 6)?.strip_prefix("\\u")?;
        u16::from_str_radix(digits, 16).ok()
    };
    let mut mended = String::new();
    let (mut copied, mut at) = (0, 0);
    while let Some(found) = json.get(at..).and_then(|rest| rest.find('\\')) {
        at += found;
        match unit(at) {
            Some(0xd800..=0xdbff) if matches!(unit(at + 6), Some(0xdc00..=0xdfff)) => at += 12,
            Some(0xd800..=0xdfff) => {
                mended.push_str(&json[copied..at]);
                mended.push_str("\\ufffd");
                at += 6;
                copied = at;
            }
            // Any other escape, also an escaped backslash.
            _ => at += 2,
        }
    }
    if copied == 0 {
        return Cow::Borrowed(json);
    }
    mended.push_str(&json[copied..]);
    Cow::Owned(mended)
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
    let content = mend(raw.get());
    if let Ok(text) = serde_json::from_str(&content) {
        return Ok(text);
    }
    let parts: Vec<Box<RawValue>> = serde_json::from_str(&content).unwrap_or_default();
    let texts: Vec<String> = parts
        .iter()
        .filter(|part| part.get().starts_with('{'))
        .filter_map(|part| serde_json::from_str::<Part>(part.get()).ok())
        .filter(|part| part.kind == "text")
        .map(|part| part.text)
        .collect();
    Ok(texts.join("\n"))
}
