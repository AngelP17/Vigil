use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use std::sync::Arc;
use tokio::sync::{broadcast, Mutex, RwLock};
use tower::ServiceExt;
use vigil_core::{init_sqlite_pool, ForgeStore};
use vigil_web::{create_router, AppState, MESH_TOKEN_HEADER};

async fn state(
    node_id: &str,
    mesh_token: Option<&str>,
    require_auth: bool,
) -> anyhow::Result<(tempfile::TempDir, Arc<AppState>)> {
    let dir = tempfile::tempdir()?;
    let store = ForgeStore::new(dir.path().join("sled"))?;
    let db = init_sqlite_pool(dir.path().join("vigil.db")).await?;
    let (tx, _rx) = broadcast::channel(8);
    let state = Arc::new(AppState {
        store: Arc::new(Mutex::new(store)),
        db,
        node_id: node_id.to_string(),
        tx,
        require_auth,
        enforce_tenant_scope: false,
        gossip: Arc::new(vigil_p2p::GossipEngine::new(node_id.to_string())),
        mesh_token: mesh_token.map(str::to_string),
        slack_webhook: Arc::new(RwLock::new(None)),
    });
    Ok((dir, state))
}

fn announcement(node_id: &str, token: Option<&str>) -> Request<Body> {
    let body = serde_json::json!({
        "RootAnnouncement": { "sensor_id": "*", "root_hash": "abc123def4567890", "node_id": node_id, "clock_bytes": [] }
    });
    let mut builder = Request::post("/api/mesh/gossip").header("content-type", "application/json");
    if let Some(token) = token {
        builder = builder.header(MESH_TOKEN_HEADER, token);
    }
    builder.body(Body::from(body.to_string())).unwrap()
}

async fn topology(state: Arc<AppState>) -> anyhow::Result<serde_json::Value> {
    let response = create_router(state)
        .oneshot(Request::get("/api/mesh/topology").body(Body::empty())?)
        .await?;
    let bytes = to_bytes(response.into_body(), usize::MAX).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

#[tokio::test]
async fn peer_announcement_appears_in_topology() -> anyhow::Result<()> {
    let (_dir, state) = state("node-a", None, false).await?;
    let response = create_router(state.clone())
        .oneshot(announcement("node-b", None))
        .await?;
    assert_eq!(response.status(), StatusCode::ACCEPTED);

    let topology = topology(state).await?;
    let ids: Vec<&str> = topology["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["id"].as_str())
        .collect();
    assert_eq!(ids, vec!["node-a", "node-b"]);
    assert_eq!(topology["links"][0]["target"], "node-b");
    Ok(())
}

#[tokio::test]
async fn wrong_mesh_token_is_rejected() -> anyhow::Result<()> {
    let (_dir, state) = state("node-a", Some("secret"), false).await?;
    let response = create_router(state.clone())
        .oneshot(announcement("node-b", Some("wrong")))
        .await?;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let response = create_router(state.clone())
        .oneshot(announcement("node-b", Some("secret")))
        .await?;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    Ok(())
}

#[tokio::test]
async fn auth_mode_without_mesh_token_fails_closed() -> anyhow::Result<()> {
    let (_dir, state) = state("node-a", None, true).await?;
    let response = create_router(state.clone())
        .oneshot(announcement("node-b", None))
        .await?;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        topology(state).await?["nodes"].as_array().map(Vec::len),
        Some(1)
    );
    Ok(())
}

#[tokio::test]
async fn announcer_reaches_a_live_peer() -> anyhow::Result<()> {
    let (_dir_a, a) = state("node-a", Some("t"), false).await?;
    let (_dir_b, b) = state("node-b", Some("t"), false).await?;
    a.store.lock().await.put("line1-temp", 70.0, 1)?;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let b_url = format!("http://{}", listener.local_addr()?);
    let b_router = create_router(b.clone());
    tokio::spawn(async move { axum::serve(listener, b_router).await.ok() });

    let handle = vigil_web::spawn_mesh_announcer(
        a.clone(),
        vec![b_url],
        std::time::Duration::from_millis(50),
    );
    let mut seen = false;
    for _ in 0..40 {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        if b.gossip.remote_peer_count().await == 1 {
            seen = true;
            break;
        }
    }
    handle.abort();
    assert!(seen, "node-b never received node-a's announcement");
    let expected_root = vigil_core::store_root(&*a.store.lock().await)?;
    let topology = topology(b).await?;
    assert_eq!(topology["nodes"][1]["id"], "node-a");
    assert_eq!(
        topology["nodes"][1]["root_hash_preview"],
        expected_root[..12]
    );
    Ok(())
}
