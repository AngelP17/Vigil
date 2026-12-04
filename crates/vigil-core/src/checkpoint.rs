//! Checkpoints must be kept independently of the stores they verify.
use crate::merkle::ChainError;
use crate::models::{DecisionAuditLog, OperatorAction};
use crate::store::ForgeStore;
use serde::{Deserialize, Serialize};
use sha3::{Digest, Sha3_256};
use sqlx::SqlitePool;

#[derive(Debug, thiserror::Error)]
pub enum CheckpointError {
    #[error(transparent)]
    Chain(#[from] ChainError),
    #[error(transparent)]
    Storage(#[from] crate::store::StorageError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("no audit evidence for incident {0}")]
    EmptyIncident(String),
    #[error("checkpoint format, identity, counts or evidence do not match")]
    Mismatch,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TelemetryCheckpoint {
    version: u8,
    sensor_id: String,
    head: String,
    count: usize,
}

impl TelemetryCheckpoint {
    pub fn capture(store: &ForgeStore, sensor_id: &str) -> Result<Self, CheckpointError> {
        let head = store
            .get_latest_hash(sensor_id)?
            .ok_or_else(|| ChainError::Empty(sensor_id.to_string()))?;
        let count = Self::walk(store, sensor_id, &head, None)?;
        Ok(Self {
            version: 1,
            sensor_id: sensor_id.to_string(),
            head,
            count,
        })
    }

    /// Accepts valid extensions, but not a shorter or divergent history.
    pub fn verify(
        &self,
        store: &ForgeStore,
        expected_sensor: &str,
    ) -> Result<usize, CheckpointError> {
        if self.version != 1 || self.sensor_id != expected_sensor || self.count == 0 {
            return Err(CheckpointError::Mismatch);
        }
        let head = store
            .get_latest_hash(expected_sensor)?
            .ok_or(CheckpointError::Mismatch)?;
        Self::walk(store, expected_sensor, &head, Some(self))
    }

    fn walk(
        store: &ForgeStore,
        sensor: &str,
        head: &str,
        checkpoint: Option<&Self>,
    ) -> Result<usize, CheckpointError> {
        let mut cursor = Some(head.to_string());
        let mut seen = std::collections::HashSet::new();
        let mut count = 0;
        let mut checkpoint_offset = None;
        while let Some(hash) = cursor {
            if !seen.insert(hash.clone()) {
                return Err(CheckpointError::Mismatch);
            }
            let item = store.get(&hash)?.ok_or(CheckpointError::Mismatch)?;
            if item.sensor_id != sensor || item.data_hash != hash {
                return Err(CheckpointError::Mismatch);
            }
            if checkpoint.is_some_and(|expected| expected.head == hash) {
                checkpoint_offset = Some(count);
            }
            count += 1;
            cursor = item.parent_hash;
        }
        if checkpoint.is_some_and(|expected| {
            checkpoint_offset.is_none_or(|offset| count - offset != expected.count)
        }) {
            return Err(CheckpointError::Mismatch);
        }
        Ok(count)
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncidentCheckpoint {
    version: u8,
    incident_id: String,
    audit_count: usize,
    action_count: usize,
    digest: String,
}

// Length framing and a domain label make record and field boundaries explicit.
// None is distinct from an empty string. JSON is bound as exact stored UTF-8.
fn commit_field(hasher: &mut Sha3_256, field: Option<&str>) {
    match field {
        Some(value) => {
            hasher.update([1]);
            hasher.update((value.len() as u64).to_be_bytes());
            hasher.update(value.as_bytes());
        }
        None => hasher.update([0]),
    }
}

impl IncidentCheckpoint {
    /// Capture the exact scoped database snapshot in one SQLite transaction.
    pub async fn capture(pool: &SqlitePool, incident_id: &str) -> Result<Self, CheckpointError> {
        let mut tx = pool.begin().await?;
        let audits = sqlx::query_as::<_, DecisionAuditLog>(
            "SELECT id, incident_id, stage, rule_id, rule_version, inputs_snapshot_json, reasoning_text, merkle_root, created_at
             FROM decision_audit_log WHERE incident_id = ?1 ORDER BY id COLLATE BINARY",
        )
        .bind(incident_id)
        .fetch_all(&mut *tx)
        .await?;
        if audits.is_empty() {
            return Err(CheckpointError::EmptyIncident(incident_id.to_string()));
        }
        let actions = sqlx::query_as::<_, OperatorAction>(
            "SELECT id, incident_id, action_type, action_note, taken_by, taken_at
             FROM operator_actions WHERE incident_id = ?1 ORDER BY id COLLATE BINARY",
        )
        .bind(incident_id)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;

        let mut hasher = Sha3_256::new();
        hasher.update(b"vigil/incident-checkpoint/v1\0");
        commit_field(&mut hasher, Some(incident_id));
        hasher.update((audits.len() as u64).to_be_bytes());
        hasher.update((actions.len() as u64).to_be_bytes());
        for row in &audits {
            for field in [
                Some(row.id.as_str()),
                row.incident_id.as_deref(),
                row.stage.as_deref(),
                row.rule_id.as_deref(),
                row.rule_version.as_deref(),
                row.inputs_snapshot_json.as_deref(),
                row.reasoning_text.as_deref(),
                row.merkle_root.as_deref(),
                row.created_at.as_deref(),
            ] {
                commit_field(&mut hasher, field);
            }
        }
        for row in &actions {
            for field in [
                Some(row.id.as_str()),
                row.incident_id.as_deref(),
                row.action_type.as_deref(),
                row.action_note.as_deref(),
                row.taken_by.as_deref(),
                row.taken_at.as_deref(),
            ] {
                commit_field(&mut hasher, field);
            }
        }
        Ok(Self {
            version: 1,
            incident_id: incident_id.to_string(),
            audit_count: audits.len(),
            action_count: actions.len(),
            digest: format!("{:x}", hasher.finalize()),
        })
    }

    /// Verifies exact equality to a prior trusted snapshot; legitimate additions
    /// also produce a mismatch, so capture a new checkpoint after review.
    pub async fn verify(
        &self,
        pool: &SqlitePool,
        expected_incident: &str,
    ) -> Result<(), CheckpointError> {
        if self.version != 1 || self.incident_id != expected_incident {
            return Err(CheckpointError::Mismatch);
        }
        let current = Self::capture(pool, expected_incident).await?;
        if current != *self {
            return Err(CheckpointError::Mismatch);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{init_sqlite_pool, log_decision};
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn anchored_telemetry_accepts_appends_and_rejects_incomplete_data() -> anyhow::Result<()> {
        let original_dir = tempdir()?;
        let incomplete_dir = tempdir()?;
        let original = ForgeStore::new(original_dir.path())?;
        let incomplete = ForgeStore::new(incomplete_dir.path())?;

        original.put("press", 6.0, 1)?;
        let initial_head = original.put("press", 7.0, 2)?;
        let checkpoint = TelemetryCheckpoint::capture(&original, "press")?;
        assert_eq!(checkpoint.verify(&original, "press")?, 2);

        original.put("press", 8.0, 3)?;
        assert_eq!(checkpoint.verify(&original, "press")?, 3);
        assert!(checkpoint.verify(&original, "other").is_err());

        incomplete.put("press", 6.0, 1)?;
        assert!(crate::merkle::verify_chain("press", &incomplete).is_ok());
        assert!(checkpoint.verify(&incomplete, "press").is_err());
        let different_head = incomplete.put("press", 12.0, 2)?;
        assert_ne!(initial_head, different_head);
        assert!(checkpoint.verify(&incomplete, "press").is_err());
        Ok(())
    }

    #[tokio::test]
    async fn incident_checkpoint_detects_a_missing_row_and_binds_metadata() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let db = init_sqlite_pool(dir.path().join("proof.db")).await?;
        let store = ForgeStore::new(dir.path().join("sled"))?;
        crate::simulation::seed_demo_environment(&db, &store, dir.path().join("data")).await?;
        let summary = crate::run_incident_pipeline(&db, &store).await?;
        let id = summary.created_incident_ids[0].as_str();

        let first = IncidentCheckpoint::capture(&db, id).await?;
        log_decision(
            &db,
            id,
            json!({"timeline": ["y"]}),
            "checkpoint-test",
            "reason",
        )
        .await?;
        let second = IncidentCheckpoint::capture(&db, id).await?;
        second.verify(&db, id).await?;
        assert!(second.verify(&db, "other-incident").await.is_err());
        assert!(first.verify(&db, id).await.is_err());

        sqlx::query(
            "UPDATE decision_audit_log SET reasoning_text = 'changed' WHERE rule_id = 'checkpoint-test'",
        )
        .execute(&db)
        .await?;
        assert!(second.verify(&db, id).await.is_err());

        sqlx::query("DELETE FROM decision_audit_log WHERE rule_id = 'checkpoint-test'")
            .execute(&db)
            .await?;
        first.verify(&db, id).await?;
        assert!(second.verify(&db, id).await.is_err());
        Ok(())
    }
}
