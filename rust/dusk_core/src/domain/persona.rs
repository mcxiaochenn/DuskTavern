//! User Persona entity schema (`vault/personas/<id>.json`).
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §3.2.

use serde::{Deserialize, Serialize};

use crate::domain::common::DuskError;
use crate::domain::hash::compute_entity_content_hash;
use crate::domain::{EntityMeta, Timestamp};

/// Controls where the user's persona description is injected in the assembled prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersonaInjectionPosition {
    #[default]
    InPrompt,
    AtDepth,
    TopOfPrompt,
    BottomOfPrompt,
}

/// Canonical business payload of a Persona entity.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PersonaData {
    pub name: String,
    #[serde(default)]
    pub avatar_blob: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub injection_position: PersonaInjectionPosition,
    #[serde(default)]
    pub injection_depth: u32,
    #[serde(default)]
    pub is_default: bool,
}

/// Complete Persona entity persisted at `vault/personas/<id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Persona {
    #[serde(flatten)]
    pub meta: EntityMeta,
    pub data: PersonaData,
}

/// Alias matching storage-layer naming conventions.
pub type PersonaEntity = Persona;

impl Persona {
    /// Computes the RFC 8785 canonical `content_hash` for this persona entity.
    pub fn compute_content_hash(&self) -> Result<String, DuskError> {
        compute_entity_content_hash(
            self.meta.schema_version,
            &self.meta.id,
            self.meta.deleted,
            &self.data,
        )
    }

    /// Recomputes and updates `self.meta.content_hash`, returning the new digest.
    pub fn refresh_content_hash(&mut self) -> Result<String, DuskError> {
        let hash = self.compute_content_hash()?;
        self.meta.content_hash = hash.clone();
        Ok(hash)
    }

    /// Atomically marks this persona as soft-deleted and updates revision metadata
    /// with the canonical tombstone `content_hash` (`deleted == true`).
    pub fn mark_deleted(
        &mut self,
        hlc: impl Into<String>,
        now: Timestamp,
    ) -> Result<String, DuskError> {
        let hash = compute_entity_content_hash(
            self.meta.schema_version,
            &self.meta.id,
            true,
            &self.data,
        )?;
        self.meta.mark_deleted(hlc, now, hash.clone());
        Ok(hash)
    }
}
