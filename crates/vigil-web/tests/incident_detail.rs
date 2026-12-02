use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use std::sync::Arc;
use tokio::sync::{broadcast, Mutex, RwLock};
use tower::ServiceExt;
use vigil_core::incidents::list_incidents;
use vigil_core::simulation::seed_demo_environment;
use vigil_core::{init_sqlite_pool, run_incident_pipeline, ForgeStore};
use vigil_web::{create_router, AppState};

#[tokio::test]
async fn detail_timeline_starts_with_detection_then_actions() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = ForgeStore::new(dir.path().join("sled"))?;
    let db = init_sqlite_pool(dir.path().join("vigil.db")).await?;
    seed_demo_environment(&db, &store, dir.path().join("data")).await?;
    run_incident_pipeline(&db, &store).await?;
    let incident = list_incidents(&db)
        .await?
        .into_iter()
        .next()
        .expect("incident");
    let (tx, _rx) = broadcast::channel(8);
    let state = Arc::new(AppState {
        store: Arc::new(Mutex::new(store)),
        db,
        node_id: "test".to_string(),
        tx,
        require_auth: false,
        enforce_tenant_scope: false,
        gossip: Arc::new(vigil_p2p::GossipEngine::new("test".to_string())),
        mesh_token: None,
        slack_webhook: Arc::new(RwLock::new(None)),
    });

    let action = serde_json::json!({ "action_type": "acknowledge", "note": "on site", "taken_by": "shift-lead" });
    let response = create_router(state.clone())
        .oneshot(
            Request::post(format!("/api/incidents/{}/actions", incident.id))
                .header("content-type", "application/json")
                .body(Body::from(action.to_string()))?,
        )
        .await?;
    assert!(
        response.status().is_success(),
        "action failed: {}",
        response.status()
    );

    let response = create_router(state)
        .oneshot(Request::get(format!("/api/incidents/{}", incident.id)).body(Body::empty())?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let detail: serde_json::Value =
        serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await?)?;
    let timeline = detail["timeline"].as_array().expect("timeline");
    assert_eq!(timeline[0]["event_type"], "detection");
    assert_eq!(timeline[1]["event_type"], "acknowledge");
    assert_eq!(timeline[1]["description"], "on site");
    Ok(())
}
