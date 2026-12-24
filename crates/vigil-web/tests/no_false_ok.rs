//! A request that could not be checked or read must not come back looking fine.

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use std::sync::Arc;
use tokio::sync::{broadcast, Mutex, RwLock};
use tower::ServiceExt;
use vigil_core::{init_sqlite_pool, ForgeStore};
use vigil_web::{create_router, AppState};

async fn state() -> anyhow::Result<(tempfile::TempDir, Arc<AppState>)> {
    let dir = tempfile::tempdir()?;
    let state = Arc::new(AppState {
        store: Arc::new(Mutex::new(ForgeStore::new(dir.path().join("sled"))?)),
        db: init_sqlite_pool(dir.path().join("vigil.db")).await?,
        node_id: "test".into(),
        tx: broadcast::channel(8).0,
        require_auth: false,
        enforce_tenant_scope: false,
        gossip: Arc::new(vigil_p2p::GossipEngine::new("test".into())),
        mesh_token: None,
        slack_webhook: Arc::new(RwLock::new(None)),
    });
    Ok((dir, state))
}

async fn call(
    state: &Arc<AppState>,
    request: Request<Body>,
) -> anyhow::Result<(StatusCode, serde_json::Value)> {
    let response = create_router(state.clone()).oneshot(request).await?;
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await?;
    Ok((status, serde_json::from_slice(&bytes).unwrap_or_default()))
}

async fn get(state: &Arc<AppState>, path: &str) -> anyhow::Result<(StatusCode, serde_json::Value)> {
    call(state, Request::get(path).body(Body::empty())?).await
}

async fn post(
    state: &Arc<AppState>,
    path: &str,
    body: &'static str,
) -> anyhow::Result<(StatusCode, serde_json::Value)> {
    call(state, Request::post(path).body(Body::from(body))?).await
}

#[tokio::test]
async fn a_body_that_is_not_a_reading_is_rejected() -> anyhow::Result<()> {
    let (_dir, state) = state().await?;
    for body in ["", "hot", "NaN", "inf"] {
        let (status, _) = post(&state, "/api/sensor/press/write", body).await?;
        assert_eq!(status, StatusCode::BAD_REQUEST, "body {body:?}");
    }
    assert_eq!(state.store.lock().await.get_latest_hash("press")?, None);
    let (status, body) = post(&state, "/api/sensor/press/write", " 71.5\n").await?;
    assert_eq!(
        (status, &body["status"]),
        (StatusCode::OK, &"committed".into())
    );
    Ok(())
}

#[tokio::test]
async fn an_empty_store_lists_no_sensors_and_exports_nothing() -> anyhow::Result<()> {
    let (_dir, state) = state().await?;
    assert_eq!(get(&state, "/api/sensors").await?.1, serde_json::json!([]));
    let (status, _) = post(&state, "/api/export/press", "").await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn edited_telemetry_is_an_error_not_an_empty_or_verified_answer() -> anyhow::Result<()> {
    let (_dir, state) = state().await?;
    {
        let store = state.store.lock().await;
        let key = store.put("press", 70.0, 1)?;
        store.put("press", 71.0, 2)?;
        let mut node = store.get(&key)?.expect("stored");
        node.value = 40.0;
        store
            .get_db()
            .insert(format!("data:{key}").as_bytes(), node.to_bytes()?)?;
    }
    for path in [
        "/api/sensor/press/history",
        "/api/sensor/press/analytics",
        "/api/status",
    ] {
        let (status, body) = get(&state, path).await?;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{path}: {body}");
    }
    let (status, body) = post(&state, "/api/export/press", "").await?;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
    Ok(())
}

#[tokio::test]
async fn data_quality_is_not_claimed_without_events_or_without_a_database() -> anyhow::Result<()> {
    let (_dir, state) = state().await?;
    let (_, health) = get(&state, "/api/health").await?;
    assert_eq!(health["data_quality"], "no events yet");

    sqlx::query("DROP TABLE raw_events")
        .execute(&state.db)
        .await?;
    let (status, body) = get(&state, "/api/dashboard/summary").await?;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
    Ok(())
}

#[tokio::test]
async fn fixed_oee_figures_are_marked_as_an_example() -> anyhow::Result<()> {
    let (_dir, state) = state().await?;
    let (_, body) = get(&state, "/api/line/any-line/oee").await?;
    assert_eq!(body["example"], true);
    Ok(())
}
