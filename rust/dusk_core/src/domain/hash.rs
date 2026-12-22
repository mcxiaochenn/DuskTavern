//! RFC 8785 (JCS) canonical serialization and `content_hash` calculation.
//!
//! Strictly implements `docs/DATA_AND_SYNC_SPEC.md` §2.3:
//! - Object keys are stored in a `BTreeMap<Utf16Key, JcsValue>`, providing `O(log N)`
//!   insertion/deduplication and native UTF-16 code unit ordering per RFC 8785 §3.2.3.
//! - Floating-point numbers follow ES6 / RFC 8785 §3.2.2.3 formatting via `ryu-js`, while
//!   strictly rejecting non-finite IEEE 754 floats (`NaN`, `±Infinity`) and normalizing `-0.0`
//!   to `0`.
//! - Signed/unsigned 64-bit integers are emitted in exact decimal form. Note that values
//!   outside the I-JSON / IEEE 754 safe integer range `±(2^53 - 1)` remain deterministic
//!   across Rust clients, though JS `Number` consumers should avoid exceeding `2^53 - 1`.
//! - Original valid UTF-8 code points are preserved without implicit NFC/NFD normalization.
//! - Output format is `sha256:<64-lowercase-hex>`.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;

use serde::ser::{
    self, Impossible, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant,
    SerializeTuple, SerializeTupleStruct, SerializeTupleVariant,
};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::domain::common::{DuskError, DuskErrorCode};

/// Prefix for all canonical content hashes in DuskTavern.
pub const CONTENT_HASH_PREFIX: &str = "sha256:";

#[derive(Serialize)]
struct CanonicalEntityPayload<'a, T: Serialize> {
    schema_version: u32,
    id: &'a str,
    deleted: bool,
    data: &'a T,
}

#[derive(Debug)]
struct JcsSerError(String);

impl fmt::Display for JcsSerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for JcsSerError {}

impl ser::Error for JcsSerError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

/// JSON object key ordered strictly by UTF-16 code unit sequences per RFC 8785 §3.2.3.
#[derive(Debug, Clone, Eq)]
struct Utf16Key(String);

impl PartialEq for Utf16Key {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Ord for Utf16Key {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.encode_utf16().cmp(other.0.encode_utf16())
    }
}

impl PartialOrd for Utf16Key {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

enum JcsNumber {
    Signed(i64),
    Unsigned(u64),
    Float(f64),
}

enum JcsValue {
    Null,
    Bool(bool),
    Number(JcsNumber),
    String(String),
    Array(Vec<JcsValue>),
    Object(BTreeMap<Utf16Key, JcsValue>),
}

impl JcsValue {
    fn write_canonical(&self, out: &mut Vec<u8>) -> Result<(), JcsSerError> {
        match self {
            Self::Null => out.extend_from_slice(b"null"),
            Self::Bool(true) => out.extend_from_slice(b"true"),
            Self::Bool(false) => out.extend_from_slice(b"false"),
            Self::Number(num) => match num {
                JcsNumber::Signed(v) => serde_json::to_writer(out, v).map_err(|err| {
                    JcsSerError(format!("failed to format signed integer: {err}"))
                })?,
                JcsNumber::Unsigned(v) => serde_json::to_writer(out, v).map_err(|err| {
                    JcsSerError(format!("failed to format unsigned integer: {err}"))
                })?,
                JcsNumber::Float(v) => {
                    if !v.is_finite() {
                        return Err(JcsSerError(
                            "non-finite float is forbidden in RFC 8785 JCS".to_string(),
                        ));
                    }
                    // Normalize -0.0 to 0.0 per RFC 8785 §3.2.2.3
                    let normalized = if *v == 0.0 { 0.0 } else { *v };
                    let mut buf = ryu_js::Buffer::new();
                    out.extend_from_slice(buf.format_finite(normalized).as_bytes());
                }
            },
            Self::String(s) => serde_json::to_writer(out, s)
                .map_err(|err| JcsSerError(format!("failed to format string: {err}")))?,
            Self::Array(items) => {
                out.push(b'[');
                for (idx, item) in items.iter().enumerate() {
                    if idx > 0 {
                        out.push(b',');
                    }
                    item.write_canonical(out)?;
                }
                out.push(b']');
            }
            Self::Object(entries) => {
                out.push(b'{');
                for (idx, (key, val)) in entries.iter().enumerate() {
                    if idx > 0 {
                        out.push(b',');
                    }
                    serde_json::to_writer(&mut *out, &key.0)
                        .map_err(|err| JcsSerError(format!("failed to format key: {err}")))?;
                    out.push(b':');
                    val.write_canonical(out)?;
                }
                out.push(b'}');
            }
        }
        Ok(())
    }
}

struct JcsValueSerializer;

struct JcsKeySerializer;

impl ser::Serializer for JcsKeySerializer {
    type Ok = String;
    type Error = JcsSerError;
    type SerializeSeq = Impossible<String, JcsSerError>;
    type SerializeTuple = Impossible<String, JcsSerError>;
    type SerializeTupleStruct = Impossible<String, JcsSerError>;
    type SerializeTupleVariant = Impossible<String, JcsSerError>;
    type SerializeMap = Impossible<String, JcsSerError>;
    type SerializeStruct = Impossible<String, JcsSerError>;
    type SerializeStructVariant = Impossible<String, JcsSerError>;

    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        Ok(v.to_string())
    }

    fn serialize_bool(self, _v: bool) -> Result<Self::Ok, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
        Ok(v.to_string())
    }

    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
        Ok(v.to_string())
    }

    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
        Ok(v.to_string())
    }

    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        Ok(v.to_string())
    }

    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
        Ok(v.to_string())
    }

    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
        Ok(v.to_string())
    }

    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
        Ok(v.to_string())
    }

    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        Ok(v.to_string())
    }

    fn serialize_f32(self, _v: f32) -> Result<Self::Ok, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_f64(self, _v: f64) -> Result<Self::Ok, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        Ok(v.to_string())
    }

    fn serialize_bytes(self, _v: &[u8]) -> Result<Self::Ok, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_some<T: ?Sized + Serialize>(self, _value: &T) -> Result<Self::Ok, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        Ok(variant.to_string())
    }

    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        Err(JcsSerError("JSON object keys must be strings".to_string()))
    }
}

struct JcsSeqSerializer {
    items: Vec<JcsValue>,
}

struct JcsTupleVariantSerializer {
    variant: String,
    items: Vec<JcsValue>,
}

struct JcsMapSerializer {
    entries: BTreeMap<Utf16Key, JcsValue>,
    pending_key: Option<String>,
}

struct JcsStructVariantSerializer {
    variant: String,
    entries: BTreeMap<Utf16Key, JcsValue>,
}

impl SerializeSeq for JcsSeqSerializer {
    type Ok = JcsValue;
    type Error = JcsSerError;

    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.items.push(value.serialize(JcsValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Array(self.items))
    }
}

impl SerializeTuple for JcsSeqSerializer {
    type Ok = JcsValue;
    type Error = JcsSerError;

    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.items.push(value.serialize(JcsValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Array(self.items))
    }
}

impl SerializeTupleStruct for JcsSeqSerializer {
    type Ok = JcsValue;
    type Error = JcsSerError;

    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.items.push(value.serialize(JcsValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Array(self.items))
    }
}

impl SerializeTupleVariant for JcsTupleVariantSerializer {
    type Ok = JcsValue;
    type Error = JcsSerError;

    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.items.push(value.serialize(JcsValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        let mut wrapper = BTreeMap::new();
        wrapper.insert(Utf16Key(self.variant), JcsValue::Array(self.items));
        Ok(JcsValue::Object(wrapper))
    }
}

impl SerializeMap for JcsMapSerializer {
    type Ok = JcsValue;
    type Error = JcsSerError;

    fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), Self::Error> {
        if self.pending_key.is_some() {
            return Err(JcsSerError(
                "serialize_key called consecutively without serialize_value".to_string(),
            ));
        }
        self.pending_key = Some(key.serialize(JcsKeySerializer)?);
        Ok(())
    }

    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        let key = self.pending_key.take().ok_or_else(|| {
            JcsSerError("serialize_value called before serialize_key".to_string())
        })?;
        let val = value.serialize(JcsValueSerializer)?;
        self.entries.insert(Utf16Key(key), val);
        Ok(())
    }

    fn serialize_entry<K: ?Sized + Serialize, V: ?Sized + Serialize>(
        &mut self,
        key: &K,
        value: &V,
    ) -> Result<(), Self::Error> {
        if self.pending_key.is_some() {
            return Err(JcsSerError(
                "serialize_entry called while a previous key is pending".to_string(),
            ));
        }
        let k = key.serialize(JcsKeySerializer)?;
        let v = value.serialize(JcsValueSerializer)?;
        self.entries.insert(Utf16Key(k), v);
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        if self.pending_key.is_some() {
            return Err(JcsSerError(
                "map ended with a pending key missing its value".to_string(),
            ));
        }
        Ok(JcsValue::Object(self.entries))
    }
}

impl SerializeStruct for JcsMapSerializer {
    type Ok = JcsValue;
    type Error = JcsSerError;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        let val = value.serialize(JcsValueSerializer)?;
        self.entries.insert(Utf16Key(key.to_string()), val);
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Object(self.entries))
    }
}

impl SerializeStructVariant for JcsStructVariantSerializer {
    type Ok = JcsValue;
    type Error = JcsSerError;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        let val = value.serialize(JcsValueSerializer)?;
        self.entries.insert(Utf16Key(key.to_string()), val);
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        let mut wrapper = BTreeMap::new();
        wrapper.insert(Utf16Key(self.variant), JcsValue::Object(self.entries));
        Ok(JcsValue::Object(wrapper))
    }
}

impl ser::Serializer for JcsValueSerializer {
    type Ok = JcsValue;
    type Error = JcsSerError;
    type SerializeSeq = JcsSeqSerializer;
    type SerializeTuple = JcsSeqSerializer;
    type SerializeTupleStruct = JcsSeqSerializer;
    type SerializeTupleVariant = JcsTupleVariantSerializer;
    type SerializeMap = JcsMapSerializer;
    type SerializeStruct = JcsMapSerializer;
    type SerializeStructVariant = JcsStructVariantSerializer;

    fn serialize_bool(self, v: bool) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Bool(v))
    }

    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Number(JcsNumber::Signed(i64::from(v))))
    }

    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Number(JcsNumber::Signed(i64::from(v))))
    }

    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Number(JcsNumber::Signed(i64::from(v))))
    }

    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Number(JcsNumber::Signed(v)))
    }

    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Number(JcsNumber::Unsigned(u64::from(v))))
    }

    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Number(JcsNumber::Unsigned(u64::from(v))))
    }

    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Number(JcsNumber::Unsigned(u64::from(v))))
    }

    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Number(JcsNumber::Unsigned(v)))
    }

    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        self.serialize_f64(f64::from(v))
    }

    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
        if !v.is_finite() {
            return Err(JcsSerError(
                "non-finite float (NaN or Infinity) is not allowed in RFC 8785 JCS".to_string(),
            ));
        }
        Ok(JcsValue::Number(JcsNumber::Float(v)))
    }

    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::String(v.to_string()))
    }

    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::String(v.to_string()))
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<Self::Ok, Self::Error> {
        let items = v
            .iter()
            .map(|&b| JcsValue::Number(JcsNumber::Unsigned(u64::from(b))))
            .collect();
        Ok(JcsValue::Array(items))
    }

    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Null)
    }

    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Null)
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::Null)
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        Ok(JcsValue::String(variant.to_string()))
    }

    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        let val = value.serialize(self)?;
        let mut wrapper = BTreeMap::new();
        wrapper.insert(Utf16Key(variant.to_string()), val);
        Ok(JcsValue::Object(wrapper))
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Ok(JcsSeqSerializer {
            items: Vec::with_capacity(len.unwrap_or(0)),
        })
    }

    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        Ok(JcsSeqSerializer {
            items: Vec::with_capacity(len),
        })
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        Ok(JcsSeqSerializer {
            items: Vec::with_capacity(len),
        })
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Ok(JcsTupleVariantSerializer {
            variant: variant.to_string(),
            items: Vec::with_capacity(len),
        })
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Ok(JcsMapSerializer {
            entries: BTreeMap::new(),
            pending_key: None,
        })
    }

    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Ok(JcsMapSerializer {
            entries: BTreeMap::new(),
            pending_key: None,
        })
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        Ok(JcsStructVariantSerializer {
            variant: variant.to_string(),
            entries: BTreeMap::new(),
        })
    }
}

/// Serializes any [`Serialize`] value into RFC 8785 (JCS) canonical UTF-8 bytes.
///
/// Guarantees:
/// - Object keys sorted by UTF-16 code unit order (RFC 8785 §3.2.3).
/// - Numbers formatted per ES6 / RFC 8785 §3.2.2.3, rejecting `NaN` and `±Infinity`.
/// - Raw valid UTF-8 strings preserved without implicit NFC/NFD normalization.
pub fn canonicalize_jcs_bytes<T: Serialize>(value: &T) -> Result<Vec<u8>, DuskError> {
    let jcs_value = value.serialize(JcsValueSerializer).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.hash.jcs_serialize_failed",
            format!("failed to build canonical JCS value: {err}"),
            false,
        )
    })?;
    let mut out = Vec::new();
    jcs_value.write_canonical(&mut out).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.hash.jcs_serialize_failed",
            format!("failed to write canonical JCS payload: {err}"),
            false,
        )
    })?;
    Ok(out)
}

/// Computes `sha256:<64-lowercase-hex>` over the RFC 8785 canonical UTF-8 encoding of `value`.
pub fn compute_jcs_sha256<T: Serialize>(value: &T) -> Result<String, DuskError> {
    let bytes = canonicalize_jcs_bytes(value)?;
    Ok(hash_canonical_bytes(&bytes))
}

/// Computes `sha256:<64-lowercase-hex>` directly over already-canonicalized UTF-8 bytes.
pub fn hash_canonical_bytes(canonical_utf8: &[u8]) -> String {
    let digest = Sha256::digest(canonical_utf8);
    format!("{CONTENT_HASH_PREFIX}{}", hex::encode(digest))
}

/// Computes the canonical `content_hash` for any standard entity payload:
/// `{ "schema_version", "id", "deleted", "data": canonical_data }`.
///
/// Callers must pass a `canonical_data` view that already excludes volatile header fields
/// (`rev`, `hlc`, `updated_at`, `content_hash`), local view preferences
/// (`active_leaf_msg_id`, `active_swipe`), and derived summaries
/// (`message_count`, `last_message_preview`).
pub fn compute_entity_content_hash<T: Serialize>(
    schema_version: u32,
    id: &str,
    deleted: bool,
    canonical_data: &T,
) -> Result<String, DuskError> {
    let payload = CanonicalEntityPayload {
        schema_version,
        id,
        deleted,
        data: canonical_data,
    };
    compute_jcs_sha256(&payload)
}
