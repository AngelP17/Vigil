use tempfile::tempdir;
use vigil_core::audit::get_replay;
use vigil_core::incidents::list_incidents;
use vigil_core::merkle::compute_merkle_root;
use vigil_core::simulation::seed_demo_environment;
use vigil_core::{init_sqlite_pool, run_incident_pipeline, ForgeStore};

#[tokio::test]
async fn assembles_replay_payload() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let pool = init_sqlite_pool(dir.path().join("vigil.db")).await?;
    let store = ForgeStore::new(dir.path().join("sled"))?;

    seed_demo_environment(&pool, &store, dir.path().join("data")).await?;
    let summary = run_incident_pipeline(&pool, &store).await?;
    assert!(!summary.created_incident_ids.is_empty());

    let incident = list_incidents(&pool)
        .await?
        .into_iter()
        .next()
        .expect("incident exists");
    let replay = get_replay(&pool, &incident.id).await?;

    assert_eq!(replay["incident_id"], incident.id);
    assert!(replay["timeline"].is_array());
    assert!(replay["verification"]
        .as_str()
        .unwrap_or_default()
        .contains("Merkle"));
    Ok(())
}

async fn replay_fixture() -> anyhow::Result<(tempfile::TempDir, sqlx::SqlitePool, String)> {
    let dir = tempdir()?;
    let pool = init_sqlite_pool(dir.path().join("vigil.db")).await?;
    let store = ForgeStore::new(dir.path().join("sled"))?;
    seed_demo_environment(&pool, &store, dir.path().join("data")).await?;
    run_incident_pipeline(&pool, &store).await?;
    let incident = list_incidents(&pool)
        .await?
        .into_iter()
        .next()
        .expect("incident exists");
    Ok((dir, pool, incident.id))
}

#[tokio::test]
async fn untouched_replay_verifies_every_audit_entry() -> anyhow::Result<()> {
    let (_dir, pool, incident_id) = replay_fixture().await?;
    let replay = get_replay(&pool, &incident_id).await?;

    assert_eq!(
        replay["verification"],
        "Valid Merkle path - data untampered"
    );
    assert!(replay["verified_entries"].as_u64().unwrap_or_default() >= 1);
    assert_eq!(replay["failed_entries"].as_array().map(Vec::len), Some(0));
    assert_proof_reaches_the_root(&replay);
    Ok(())
}

#[tokio::test]
async fn edited_timeline_fails_replay_verification() -> anyhow::Result<()> {
    let (_dir, pool, incident_id) = replay_fixture().await?;
    let (audit_id, snapshot): (String, String) = sqlx::query_as(
        "SELECT id, inputs_snapshot_json FROM decision_audit_log WHERE incident_id = ?1 AND stage = 'detect' LIMIT 1",
    )
    .bind(&incident_id)
    .fetch_one(&pool)
    .await?;

    let mut value: serde_json::Value = serde_json::from_str(&snapshot)?;
    let timeline = value["timeline"].as_array_mut().expect("timeline array");
    assert!(!timeline.is_empty(), "fixture needs timeline evidence");
    timeline[0]["tampered"] = serde_json::json!(true);

    sqlx::query("UPDATE decision_audit_log SET inputs_snapshot_json = ?1 WHERE id = ?2")
        .bind(value.to_string())
        .bind(&audit_id)
        .execute(&pool)
        .await?;

    let replay = get_replay(&pool, &incident_id).await?;
    assert_eq!(replay["verification"], "Merkle verification failed");
    assert_eq!(replay["failed_entries"][0], audit_id);
    Ok(())
}

#[tokio::test]
async fn removed_timeline_entry_fails_replay_verification() -> anyhow::Result<()> {
    let (_dir, pool, incident_id) = replay_fixture().await?;
    let (audit_id, snapshot): (String, String) = sqlx::query_as(
        "SELECT id, inputs_snapshot_json FROM decision_audit_log WHERE incident_id = ?1 AND stage = 'detect' LIMIT 1",
    )
    .bind(&incident_id)
    .fetch_one(&pool)
    .await?;

    let mut value: serde_json::Value = serde_json::from_str(&snapshot)?;
    let timeline = value["timeline"].as_array_mut().expect("timeline array");
    assert!(!timeline.is_empty(), "fixture needs timeline evidence");
    timeline.pop();

    sqlx::query("UPDATE decision_audit_log SET inputs_snapshot_json = ?1 WHERE id = ?2")
        .bind(value.to_string())
        .bind(&audit_id)
        .execute(&pool)
        .await?;

    let replay = get_replay(&pool, &incident_id).await?;
    assert_eq!(replay["verification"], "Merkle verification failed");
    Ok(())
}

#[tokio::test]
async fn incident_without_audit_records_is_not_reported_as_verified() -> anyhow::Result<()> {
    let (_dir, pool, incident_id) = replay_fixture().await?;
    sqlx::query("DELETE FROM decision_audit_log WHERE incident_id = ?1")
        .bind(&incident_id)
        .execute(&pool)
        .await?;

    let replay = get_replay(&pool, &incident_id).await?;
    assert_eq!(replay["verification"], "No audit records to verify");
    Ok(())
}

#[tokio::test]
async fn malformed_snapshot_fails_replay_verification() -> anyhow::Result<()> {
    let (_dir, pool, incident_id) = replay_fixture().await?;
    let (audit_id,): (String,) = sqlx::query_as(
        "SELECT id FROM decision_audit_log WHERE incident_id = ?1 AND stage = 'detect' LIMIT 1",
    )
    .bind(&incident_id)
    .fetch_one(&pool)
    .await?;
    sqlx::query("UPDATE decision_audit_log SET inputs_snapshot_json = ?1 WHERE id = ?2")
        .bind("{malformed")
        .bind(&audit_id)
        .execute(&pool)
        .await?;
    let replay = get_replay(&pool, &incident_id).await?;
    assert_eq!(replay["verification"], "Merkle verification failed");
    assert!(replay["failed_entries"]
        .as_array()
        .expect("failed entries")
        .contains(&serde_json::json!(audit_id)));
    Ok(())
}

#[tokio::test]
async fn missing_root_fails_replay_verification() -> anyhow::Result<()> {
    let (_dir, pool, incident_id) = replay_fixture().await?;
    sqlx::query("UPDATE decision_audit_log SET merkle_root = '' WHERE incident_id = ?1")
        .bind(&incident_id)
        .execute(&pool)
        .await?;
    let replay = get_replay(&pool, &incident_id).await?;
    assert_eq!(replay["verification"], "Merkle verification failed");
    assert_eq!(replay["verified_entries"], 0);
    Ok(())
}

#[tokio::test]
async fn edits_outside_the_timeline_fail_replay_verification() -> anyhow::Result<()> {
    for edit in [
        "UPDATE decision_audit_log SET reasoning_text = 'Nothing happened' WHERE incident_id = ?1",
        "UPDATE decision_audit_log SET rule_id = 'another_rule' WHERE incident_id = ?1",
        "UPDATE decision_audit_log SET inputs_snapshot_json = json_set(inputs_snapshot_json, '$.added', 1) WHERE incident_id = ?1",
    ] {
        let (_dir, pool, incident_id) = replay_fixture().await?;
        sqlx::query(edit).bind(&incident_id).execute(&pool).await?;
        let replay = get_replay(&pool, &incident_id).await?;
        assert_eq!(replay["verification"], "Merkle verification failed", "{edit}");
    }
    Ok(())
}

/// The hashes shown under a verified result have to lead to the root shown with them.
fn assert_proof_reaches_the_root(replay: &serde_json::Value) {
    let proof = replay["proof"].as_array().expect("proof");
    assert_eq!(proof.last(), Some(&replay["merkle_root"]));
}

/// Entries written by earlier versions hashed the timeline alone.
#[tokio::test]
async fn entries_from_earlier_versions_still_verify() -> anyhow::Result<()> {
    let (_dir, pool, incident_id) = replay_fixture().await?;
    let snapshot: String = sqlx::query_scalar(
        "SELECT inputs_snapshot_json FROM decision_audit_log WHERE incident_id = ?1",
    )
    .bind(&incident_id)
    .fetch_one(&pool)
    .await?;
    let snapshot: serde_json::Value = serde_json::from_str(&snapshot)?;
    let leaves: Vec<String> = snapshot["timeline"]
        .as_array()
        .expect("timeline")
        .iter()
        .map(|item| compute_merkle_root(&[item.to_string()]))
        .collect();
    sqlx::query("UPDATE decision_audit_log SET merkle_root = ?1 WHERE incident_id = ?2")
        .bind(compute_merkle_root(&leaves))
        .bind(&incident_id)
        .execute(&pool)
        .await?;
    let replay = get_replay(&pool, &incident_id).await?;
    assert_eq!(
        replay["verification"],
        "Valid Merkle path - data untampered"
    );
    assert_proof_reaches_the_root(&replay);
    Ok(())
}
