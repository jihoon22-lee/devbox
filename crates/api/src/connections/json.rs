//! JSON arriving from a peer is untrusted. The protocol envelope and action
//! inputs must have one interpretation, including when keys use escapes.
use super::ExternalFault;
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;

// The general inspector accepts the original byte-bounded MCP response.
// A2A/AG-UI and the nested application payload still use smaller item limits.
struct Strict<const MCP: bool>(Value);
struct One<const MCP: bool>;

impl<'de, const MCP: bool> Deserialize<'de> for Strict<MCP> {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        de.deserialize_any(One::<MCP>).map(Strict)
    }
}

impl<'de, const MCP: bool> Visitor<'de> for One<MCP> {
    type Value = Value;
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON value")
    }
    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Value, E> {
        serde_json::Number::from_f64(v)
            .map(Value::Number)
            .ok_or_else(|| E::custom("invalid number"))
    }
    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut list = Vec::new();
        while let Some(Strict(item)) = seq.next_element::<Strict<MCP>>()? {
            if !MCP && list.len() >= 16_384 {
                return Err(de::Error::custom("large array"));
            }
            list.push(item);
        }
        Ok(Value::Array(list))
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Value, M::Error> {
        let mut obj = serde_json::Map::new();
        while let Some((key, Strict(value))) = map.next_entry::<String, Strict<MCP>>()? {
            if (!MCP && obj.len() >= 4096) || obj.insert(key, value).is_some() {
                return Err(de::Error::custom("large or ambiguous object"));
            }
        }
        Ok(Value::Object(obj))
    }
}

pub(crate) fn parse_json(bytes: &[u8]) -> Result<Value, ExternalFault> {
    bounded_json::<false>(bytes, 1024 * 1024)
}
pub(crate) fn parse_mcp_json(bytes: &[u8]) -> Result<Value, ExternalFault> {
    bounded_json::<true>(bytes, crate::mcp::MAX_MESSAGE_BYTES)
}

fn bounded_json<const MCP: bool>(bytes: &[u8], maximum: usize) -> Result<Value, ExternalFault> {
    if bytes.len() > maximum {
        return Err(ExternalFault::TooLarge);
    }
    serde_json::from_slice::<Strict<MCP>>(bytes)
        .map(|s| s.0)
        .map_err(|_| ExternalFault::Protocol)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decoded_keys_must_be_unique_and_one_complete_document_is_required() {
        for bytes in [
            r#"{"data":{"id":1,"\u0069d":2}}"#,
            r#"{"complete":true}{}"#,
            r#"[1,2"#,
        ] {
            assert_eq!(parse_json(bytes.as_bytes()), Err(ExternalFault::Protocol));
        }
        assert!(parse_json(br#"{"id":null,"ok":[true,1,-8,1.5,"x"]}"#).is_ok());
    }
}
