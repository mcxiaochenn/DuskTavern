//! Hybrid Logical Clock (HLC) representation and deterministic state machine.
//!
//! Strictly implements `docs/DATA_AND_SYNC_SPEC.md` §2.1–§2.2:
//! - Format: `<wall_ms:13-digit-decimal>-<counter:4-digit-decimal>-<device_short:8-lowercase-hex>`
//! - Drift guard: `MAX_CLOCK_DRIFT_MS = 60_000`
//! - Counter overflow carry within drift limit, or `error.hlc.clock_overflow`
//! - Deterministic collision tie-breaker: `(hlc, device_id, content_hash)`

use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};

use crate::domain::common::{DuskError, DuskErrorCode};

/// Maximum tolerated forward clock drift in milliseconds (60 seconds).
pub const MAX_CLOCK_DRIFT_MS: i64 = 60_000;

/// Maximum 4-digit decimal logical counter value (`0000..=9999`).
pub const MAX_HLC_COUNTER: u16 = 9_999;

/// Minimum supported wall-clock timestamp in milliseconds.
pub const MIN_WALL_MS: i64 = 0;

/// Maximum 13-digit decimal wall-clock timestamp in milliseconds.
pub const MAX_WALL_MS: i64 = 9_999_999_999_999;

/// Length of the derived lowercase hexadecimal device fingerprint.
pub const DEVICE_SHORT_LEN: usize = 8;

/// Length of a canonical formatted HLC string (`13 + 1 + 4 + 1 + 8`).
const CANONICAL_HLC_LEN: usize = 27;

/// Derives the 8-character lowercase hex `device_short` from a `device_id`.
///
/// Computed as `hex(SHA-256(device_id.as_bytes()))[0..8]`.
pub fn derive_device_short(device_id: &str) -> String {
    let digest = Sha256::digest(device_id.as_bytes());
    let encoded = hex::encode(digest);
    encoded[..DEVICE_SHORT_LEN].to_string()
}

fn validate_device_id(device_id: &str) -> Result<(), DuskError> {
    if device_id.trim().is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.hlc.invalid_device_id",
            "device_id must not be empty or whitespace-only",
            false,
        ));
    }
    Ok(())
}

fn validate_wall_ms(wall_ms: i64, label: &str) -> Result<(), DuskError> {
    if !(MIN_WALL_MS..=MAX_WALL_MS).contains(&wall_ms) {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.hlc.invalid_wall_time",
            format!("{label} ({wall_ms}) must be within {MIN_WALL_MS}..={MAX_WALL_MS}"),
            false,
        ));
    }
    Ok(())
}

fn validate_counter(counter: u16) -> Result<(), DuskError> {
    if counter > MAX_HLC_COUNTER {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.hlc.invalid_counter",
            format!("HLC counter ({counter}) exceeds maximum {MAX_HLC_COUNTER}"),
            false,
        ));
    }
    Ok(())
}

fn validate_device_short(device_short: &str) -> Result<(), DuskError> {
    if device_short.len() != DEVICE_SHORT_LEN
        || !device_short
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.hlc.invalid_device_short",
            format!(
                "device_short '{device_short}' must be exactly {DEVICE_SHORT_LEN} lowercase hex chars"
            ),
            false,
        ));
    }
    Ok(())
}

/// Validated Hybrid Logical Clock timestamp with total lexicographical ordering.
///
/// Serializes and deserializes strictly as the canonical 27-byte string
/// `<wall_ms:13>-<counter:4>-<device_short:8>` per `docs/DATA_AND_SYNC_SPEC.md` §2.1.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hlc {
    wall_ms: i64,
    counter: u16,
    device_short: String,
}

impl Hlc {
    /// Constructs a validated [`Hlc`] timestamp.
    pub fn new(
        wall_ms: i64,
        counter: u16,
        device_short: impl Into<String>,
    ) -> Result<Self, DuskError> {
        let device_short = device_short.into();
        validate_wall_ms(wall_ms, "wall_ms")?;
        validate_counter(counter)?;
        validate_device_short(&device_short)?;
        Ok(Self {
            wall_ms,
            counter,
            device_short,
        })
    }

    /// Returns the logical wall time in milliseconds (`0..=9_999_999_999_999`).
    pub fn wall_ms(&self) -> i64 {
        self.wall_ms
    }

    /// Returns the 4-digit logical counter (`0..=9999`).
    pub fn counter(&self) -> u16 {
        self.counter
    }

    /// Returns the 8-character lowercase hex device fingerprint.
    pub fn device_short(&self) -> &str {
        &self.device_short
    }

    /// Parses a canonical HLC string `<wall_ms:13>-<counter:4>-<device_short:8>`.
    pub fn parse(raw: &str) -> Result<Self, DuskError> {
        if raw.len() != CANONICAL_HLC_LEN || !raw.is_ascii() {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.hlc.invalid_format",
                format!("HLC '{raw}' must be {CANONICAL_HLC_LEN} ASCII characters long"),
                false,
            ));
        }

        let bytes = raw.as_bytes();
        if bytes[13] != b'-' || bytes[18] != b'-' {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.hlc.invalid_format",
                format!("HLC '{raw}' must use '-' separators at positions 13 and 18"),
                false,
            ));
        }

        let wall_part = &raw[0..13];
        let counter_part = &raw[14..18];
        let device_part = &raw[19..27];

        if !wall_part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.hlc.invalid_format",
                format!("HLC wall_ms segment '{wall_part}' must be 13 ASCII digits"),
                false,
            ));
        }
        if !counter_part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.hlc.invalid_format",
                format!("HLC counter segment '{counter_part}' must be 4 ASCII digits"),
                false,
            ));
        }

        let wall_ms = wall_part.parse::<i64>().map_err(|err| {
            DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.hlc.invalid_format",
                format!("failed to parse HLC wall_ms '{wall_part}': {err}"),
                false,
            )
        })?;
        let counter = counter_part.parse::<u16>().map_err(|err| {
            DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.hlc.invalid_format",
                format!("failed to parse HLC counter '{counter_part}': {err}"),
                false,
            )
        })?;

        Self::new(wall_ms, counter, device_part)
    }

    /// Formats the HLC into its canonical lexicographically sortable string.
    pub fn to_canonical_string(&self) -> String {
        format!(
            "{:013}-{:04}-{}",
            self.wall_ms, self.counter, self.device_short
        )
    }
}

impl fmt::Display for Hlc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:013}-{:04}-{}",
            self.wall_ms, self.counter, self.device_short
        )
    }
}

impl FromStr for Hlc {
    type Err = DuskError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for Hlc {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_canonical_string())
    }
}

impl<'de> Deserialize<'de> for Hlc {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct HlcVisitor;

        impl de::Visitor<'_> for HlcVisitor {
            type Value = Hlc;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(
                    "a canonical 27-character HLC string '<wall_ms:13>-<counter:4>-<device_short:8>'",
                )
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Hlc::parse(value).map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_str(HlcVisitor)
    }
}

/// Deterministic comparison with full tie-breaking per `DATA_AND_SYNC_SPEC.md` §2.2:
/// 1. Parsed HLC `(wall_ms, counter, device_short)`
/// 2. Full `device_id` lexicographical order
/// 3. `content_hash` lexicographical order
pub fn compare_hlc_with_tie_breaker(
    left_hlc: &Hlc,
    left_device_id: &str,
    left_content_hash: &str,
    right_hlc: &Hlc,
    right_device_id: &str,
    right_content_hash: &str,
) -> Ordering {
    left_hlc
        .cmp(right_hlc)
        .then_with(|| left_device_id.cmp(right_device_id))
        .then_with(|| left_content_hash.cmp(right_content_hash))
}

/// Pure, IO-free Hybrid Logical Clock state machine for a single device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HlcClock {
    l_prev: i64,
    c_prev: u16,
    initialized: bool,
    device_id: String,
    device_short: String,
}

impl HlcClock {
    /// Creates a fresh [`HlcClock`] for the given `device_id`.
    ///
    /// Prefer [`Self::try_new`] when `device_id` originates from untrusted input.
    pub fn new(device_id: String) -> Self {
        let device_short = derive_device_short(&device_id);
        Self {
            l_prev: 0,
            c_prev: 0,
            initialized: false,
            device_id,
            device_short,
        }
    }

    /// Creates a fresh [`HlcClock`], rejecting empty or whitespace-only `device_id`.
    pub fn try_new(device_id: String) -> Result<Self, DuskError> {
        validate_device_id(&device_id)?;
        Ok(Self::new(device_id))
    }

    /// Restores an [`HlcClock`] from previously persisted `(l_prev, c_prev)` state.
    pub fn from_state(device_id: String, l_prev: i64, c_prev: u16) -> Result<Self, DuskError> {
        validate_device_id(&device_id)?;
        validate_wall_ms(l_prev, "l_prev")?;
        validate_counter(c_prev)?;
        let device_short = derive_device_short(&device_id);
        Ok(Self {
            l_prev,
            c_prev,
            initialized: true,
            device_id,
            device_short,
        })
    }

    /// Returns the full `device_id` associated with this clock.
    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    /// Returns the 8-character lowercase hex `device_short`.
    pub fn device_short(&self) -> &str {
        &self.device_short
    }

    /// Returns the last logical wall time in milliseconds (`0` before first tick).
    pub fn last_wall_ms(&self) -> i64 {
        self.l_prev
    }

    /// Returns the last logical counter (`0` before first tick).
    pub fn last_counter(&self) -> u16 {
        self.c_prev
    }

    /// Generates a new strictly monotonic HLC for a local write event (`Send` rule).
    pub fn send_local(&mut self, now_ms: i64) -> Result<Hlc, DuskError> {
        validate_wall_ms(now_ms, "now_ms")?;
        let max_allowed = now_ms.saturating_add(MAX_CLOCK_DRIFT_MS).min(MAX_WALL_MS);

        let (l_new, c_new) = if !self.initialized {
            (now_ms, 0)
        } else {
            let candidate_l = self.l_prev.max(now_ms);
            if candidate_l == self.l_prev {
                Self::increment_counter(candidate_l, self.c_prev, max_allowed)?
            } else {
                (candidate_l, 0)
            }
        };

        self.l_prev = l_new;
        self.c_prev = c_new;
        self.initialized = true;

        Ok(Hlc {
            wall_ms: l_new,
            counter: c_new,
            device_short: self.device_short.clone(),
        })
    }

    /// Convenience wrapper around [`Self::send_local`] returning the canonical HLC string.
    pub fn tick_local(&mut self, now_ms: i64) -> Result<String, DuskError> {
        self.send_local(now_ms).map(|hlc| hlc.to_canonical_string())
    }

    /// Merges a remote HLC timestamp into this clock (`Receive` rule).
    ///
    /// Rejects any remote HLC whose `wall_ms > now_ms + MAX_CLOCK_DRIFT_MS` without
    /// mutating the local clock state.
    pub fn receive_remote(&mut self, remote_hlc: &str, now_ms: i64) -> Result<Hlc, DuskError> {
        validate_wall_ms(now_ms, "now_ms")?;
        let remote = Hlc::parse(remote_hlc)?;
        let max_allowed = now_ms.saturating_add(MAX_CLOCK_DRIFT_MS).min(MAX_WALL_MS);

        if remote.wall_ms > max_allowed {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.hlc.clock_drift_exceeded",
                format!(
                    "remote HLC wall_ms {} exceeds local now_ms {} + {}ms drift limit",
                    remote.wall_ms, now_ms, MAX_CLOCK_DRIFT_MS
                ),
                false,
            ));
        }

        let (l_new, c_new) = if !self.initialized {
            let candidate_l = remote.wall_ms.max(now_ms);
            if candidate_l == remote.wall_ms {
                Self::increment_counter(candidate_l, remote.counter, max_allowed)?
            } else {
                (candidate_l, 0)
            }
        } else {
            let candidate_l = self.l_prev.max(remote.wall_ms).max(now_ms);
            if candidate_l == self.l_prev && candidate_l == remote.wall_ms {
                Self::increment_counter(
                    candidate_l,
                    self.c_prev.max(remote.counter),
                    max_allowed,
                )?
            } else if candidate_l == self.l_prev {
                Self::increment_counter(candidate_l, self.c_prev, max_allowed)?
            } else if candidate_l == remote.wall_ms {
                Self::increment_counter(candidate_l, remote.counter, max_allowed)?
            } else {
                (candidate_l, 0)
            }
        };

        self.l_prev = l_new;
        self.c_prev = c_new;
        self.initialized = true;

        Ok(Hlc {
            wall_ms: l_new,
            counter: c_new,
            device_short: self.device_short.clone(),
        })
    }

    /// Convenience wrapper around [`Self::receive_remote`] returning the canonical HLC string.
    pub fn merge_remote(&mut self, remote_hlc: &str, now_ms: i64) -> Result<String, DuskError> {
        self.receive_remote(remote_hlc, now_ms)
            .map(|hlc| hlc.to_canonical_string())
    }

    fn increment_counter(
        wall_ms: i64,
        base_counter: u16,
        max_allowed_wall_ms: i64,
    ) -> Result<(i64, u16), DuskError> {
        if base_counter < MAX_HLC_COUNTER {
            return Ok((wall_ms, base_counter + 1));
        }

        let next_wall = wall_ms.checked_add(1).ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.hlc.clock_overflow",
                "HLC wall_ms overflowed i64 during counter carry",
                false,
            )
        })?;

        if next_wall > MAX_WALL_MS {
            return Err(DuskError::new(
                DuskErrorCode::InternalError,
                "error.hlc.clock_overflow",
                format!(
                    "HLC counter reached {MAX_HLC_COUNTER} at MAX_WALL_MS ({MAX_WALL_MS}); cannot carry past 13-digit limit"
                ),
                false,
            ));
        }

        if next_wall <= max_allowed_wall_ms {
            Ok((next_wall, 0))
        } else {
            Err(DuskError::new(
                DuskErrorCode::InternalError,
                "error.hlc.clock_overflow",
                format!(
                    "HLC counter reached {MAX_HLC_COUNTER} at wall_ms {wall_ms} and carrying to {next_wall} would exceed allowed drift limit {max_allowed_wall_ms}"
                ),
                true,
            ))
        }
    }
}
