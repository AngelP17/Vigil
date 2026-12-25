use tempfile::tempdir;
use vigil_core::store::StorageError;
use vigil_core::types::DataNode;
use vigil_core::{init_sqlite_pool, merkle, run_incident_pipeline, ForgeStore};

/// Replaces the record stored under `key`, the way an edit to the files on disk would.
fn overwrite(store: &ForgeStore, key: &str, node: &DataNode) -> anyhow::Result<()> {
    store
        .get_db()
        .insert(format!("data:{key}").as_bytes(), bincode::serialize(node)?)?;
    Ok(())
}

#[test]
fn edited_value_with_a_recomputed_hash_does_not_verify() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let store = ForgeStore::new(dir.path())?;
    let first = store.put("press", 70.0, 1)?;
    store.put("press", 71.0, 2)?;

    let forged = DataNode::new("press", 40.0, 1, None);
    assert!(forged.verify_integrity());
    overwrite(&store, &first, &forged)?;

    assert!(merkle::verify_chain("press", &store).is_err());
    assert!(matches!(
        store.get(&first),
        Err(StorageError::Corruption(_))
    ));
    Ok(())
}

#[test]
fn a_record_cannot_be_inserted_under_another_hash() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let store = ForgeStore::new(dir.path())?;
    let node = DataNode::new("press", 70.0, 1, None);
    assert!(store.insert_raw("not-its-hash", &node).is_err());
    store.insert_raw(&node.data_hash, &node)?;
    Ok(())
}

#[test]
fn another_sensors_chain_does_not_verify_as_this_one() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let store = ForgeStore::new(dir.path())?;
    store.put("press", 70.0, 1)?;
    let other = store.put("oven", 200.0, 1)?;
    store.update_index("press", &other)?;
    assert!(merkle::verify_chain("press", &store).is_err());
    Ok(())
}

#[tokio::test]
async fn detection_refuses_edited_telemetry() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let store = ForgeStore::new(dir.path().join("sled"))?;
    let pool = init_sqlite_pool(dir.path().join("vigil.db")).await?;
    let key = store.put("press-temp", 70.0, 1)?;
    let mut edited = store.get(&key)?.expect("stored");
    edited.value = 400.0;
    overwrite(&store, &key, &edited)?;
    assert!(run_incident_pipeline(&pool, &store).await.is_err());
    let status: String = sqlx::query_scalar("SELECT status FROM pipeline_runs")
        .fetch_one(&pool)
        .await?;
    assert_eq!(status, "failed");
    Ok(())
}
